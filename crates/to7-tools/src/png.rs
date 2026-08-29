//! A PNG, written here rather than depended on.
//!
//! The picture this crate produces is sixteen colours on a 320 × 200 grid,
//! which is the format PNG was designed around: an indexed image is a
//! `PLTE` chunk and one filter byte per line, and everything else in the
//! specification is something we do not use. That makes an image crate a
//! dependency taken for about eighty lines of code, and this repository's rule
//! is to ask before taking one.
//!
//! **No new dependency is taken here.** The one thing that would be silly to
//! write by hand — the `deflate` stream — is done by `flate2`, which
//! `to7-tools` already depends on directly to pick `zip`'s inflate backend.
//!
//! The output is a plain, non-interlaced, 8-bit indexed PNG:
//!
//! ```text
//! signature  IHDR  PLTE  IDAT  IEND
//! ```
//!
//! Whether it is a *correct* one is not taken on trust: [`tests`] reads it
//! back, inflates it, and checks the pixels that come out.

use std::io::Write as _;

/// The eight bytes that say "this is a PNG", from the specification.
const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// PNG colour type 3: every pixel is an index into `PLTE`.
const COLOUR_TYPE_INDEXED: u8 = 3;

/// One byte per pixel, which is what an index of ours is.
const BIT_DEPTH: u8 = 8;

/// An indexed PNG of `pixels`, which is `width` × `height` palette indices.
///
/// # Panics
///
/// If `pixels` is not exactly `width * height` bytes, if the palette is empty
/// or longer than 256 entries, or if a pixel indexes past it. All four would
/// produce a file that some decoders open and others reject, which is a worse
/// outcome than a panic in a tool.
#[must_use]
pub fn indexed(width: u32, height: u32, palette: &[[u8; 3]], pixels: &[u8]) -> Vec<u8> {
    let expected = width as usize * height as usize;
    assert_eq!(pixels.len(), expected, "{expected} pixels expected");
    assert!(
        !palette.is_empty() && palette.len() <= 256,
        "a PLTE holds 1 to 256 entries, not {}",
        palette.len()
    );
    assert!(
        pixels.iter().all(|&p| (p as usize) < palette.len()),
        "a pixel indexes past the palette"
    );

    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.push(BIT_DEPTH);
    header.push(COLOUR_TYPE_INDEXED);
    header.extend_from_slice(&[0, 0, 0]); // deflate, the only filter set, no interlace

    let plte: Vec<u8> = palette.iter().flatten().copied().collect();

    let mut png = Vec::from(SIGNATURE);
    chunk(&mut png, *b"IHDR", &header);
    chunk(&mut png, *b"PLTE", &plte);
    chunk(
        &mut png,
        *b"IDAT",
        &deflate(&scanlines(width, height, pixels)),
    );
    chunk(&mut png, *b"IEND", &[]);
    png
}

/// The image data as PNG wants it: every line preceded by its filter byte.
///
/// Filter 0, "None", on every line. Filtering exists to make the deflate that
/// follows compress better, and a 320-byte line of palette indices is already
/// small; choosing a filter per line would be arithmetic in exchange for
/// kilobytes nobody is counting.
fn scanlines(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let width = width as usize;
    let mut raw = Vec::with_capacity((width + 1) * height as usize);
    for line in pixels.chunks_exact(width) {
        raw.push(0);
        raw.extend_from_slice(line);
    }
    raw
}

/// The zlib stream an `IDAT` carries.
fn deflate(raw: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder
        .write_all(raw)
        .expect("a Vec accepts everything written to it");
    encoder.finish().expect("and finishes without failing")
}

/// One chunk: length, type, payload, and the CRC of the last two.
fn chunk(out: &mut Vec<u8>, kind: [u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(&kind);
    out.extend_from_slice(payload);

    let mut crc = Crc::new();
    crc.update(&kind);
    crc.update(payload);
    out.extend_from_slice(&crc.finish().to_be_bytes());
}

/// The CRC-32 a PNG chunk ends with.
///
/// The bit-at-a-time form of the same polynomial the specification's own
/// sample code tabulates. A table would be four times faster over a file this
/// size, which is to say it would save microseconds.
struct Crc(u32);

impl Crc {
    /// The polynomial, reversed, as the PNG specification gives it.
    const POLYNOMIAL: u32 = 0xEDB8_8320;

    const fn new() -> Self {
        Self(0xFFFF_FFFF)
    }

    const fn update(&mut self, bytes: &[u8]) {
        let mut i = 0;
        while i < bytes.len() {
            self.0 ^= bytes[i] as u32;
            let mut bit = 0;
            while bit < 8 {
                self.0 = if self.0 & 1 == 0 {
                    self.0 >> 1
                } else {
                    (self.0 >> 1) ^ Self::POLYNOMIAL
                };
                bit += 1;
            }
            i += 1;
        }
    }

    const fn finish(self) -> u32 {
        self.0 ^ 0xFFFF_FFFF
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;

    /// A four-pixel picture, so the bytes can be counted by hand.
    fn tiny() -> Vec<u8> {
        indexed(2, 2, &[[0, 0, 0], [255, 0, 0]], &[0, 1, 1, 0])
    }

    /// Every chunk, in order, with its length and its CRC checked. Returns the
    /// concatenated `IDAT` payload.
    ///
    /// This is a parser rather than a byte-for-byte expectation on purpose: a
    /// golden file would pass just as happily if `flate2` changed its output,
    /// and fail for a reason that has nothing to do with this module.
    fn walk(png: &[u8]) -> Vec<u8> {
        assert_eq!(&png[..8], &SIGNATURE, "the signature");

        let mut at = 8;
        let mut kinds: Vec<String> = Vec::new();
        let mut idat = Vec::new();
        while at < png.len() {
            let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
            let kind: [u8; 4] = png[at + 4..at + 8].try_into().unwrap();
            let payload = &png[at + 8..at + 8 + len];
            let stated = u32::from_be_bytes(png[at + 8 + len..at + 12 + len].try_into().unwrap());

            let mut crc = Crc::new();
            crc.update(&kind);
            crc.update(payload);
            assert_eq!(crc.finish(), stated, "the CRC of a chunk");

            if &kind == b"IDAT" {
                idat.extend_from_slice(payload);
            }
            kinds.push(String::from_utf8(kind.to_vec()).unwrap());
            at += 12 + len;
        }

        assert_eq!(kinds, ["IHDR", "PLTE", "IDAT", "IEND"]);
        assert_eq!(at, png.len(), "the chunks account for the whole file");
        idat
    }

    #[test]
    fn the_file_is_a_signature_and_four_chunks_that_check_out() {
        walk(&tiny());
    }

    #[test]
    fn the_header_says_eight_bit_indexed_at_the_size_asked_for() {
        let flat = vec![0u8; 320 * 200];
        let png = indexed(320, 200, &[[1, 2, 3]], &flat);
        let header = &png[16..16 + 13];

        assert_eq!(u32::from_be_bytes(header[0..4].try_into().unwrap()), 320);
        assert_eq!(u32::from_be_bytes(header[4..8].try_into().unwrap()), 200);
        assert_eq!(header[8], 8, "bit depth");
        assert_eq!(header[9], 3, "colour type: indexed");
        assert_eq!(
            &header[10..],
            &[0, 0, 0],
            "no interlace, standard filtering"
        );
    }

    /// The pixels survive the round trip. Written back out through `flate2`'s
    /// decoder, which is the other half of the only part of this that is not
    /// hand-written.
    #[test]
    fn the_pixels_come_back_out_line_by_line_behind_a_filter_byte() {
        let idat = walk(&tiny());

        let mut raw = Vec::new();
        flate2::read::ZlibDecoder::new(&idat[..])
            .read_to_end(&mut raw)
            .expect("the IDAT is a zlib stream");

        assert_eq!(
            raw,
            [0, 0, 1, 0, 1, 0],
            "filter byte, line, filter byte, line"
        );
    }

    /// The CRC against a value nothing here computed: the CRC-32 of "IEND"
    /// with an empty payload is a constant every PNG in the world ends with.
    #[test]
    fn an_empty_iend_carries_the_crc_every_png_ends_with() {
        let png = tiny();
        let end = &png[png.len() - 12..];

        assert_eq!(&end[..8], b"\0\0\0\0IEND");
        assert_eq!(
            u32::from_be_bytes(end[8..].try_into().unwrap()),
            0xAE42_6082
        );
    }

    #[test]
    #[should_panic(expected = "a pixel indexes past the palette")]
    fn a_pixel_outside_the_palette_is_refused_rather_than_written() {
        let _ = indexed(1, 1, &[[0, 0, 0]], &[7]);
    }
}
