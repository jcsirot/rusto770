//! A frame as a file someone can look at.
//!
//! This is the one thing here that writes rather than reads, and it is here
//! for the same reason the readers are: the tools' capture and the frontend's
//! screenshot key must produce the same file. "I saw something odd" then
//! becomes a PNG the comparison machinery can pick up, which is the whole
//! point of having a screenshot key at all.

use to7_core::video::Frame;

/// A frame as an indexed PNG, at one pixel per pixel.
///
/// No scaling and no border. A TO7/70 pixel is not square on a 4:3 screen, and
/// stretching one here would bake a rendering opinion into the file that says
/// what the machine computed.
///
/// Sixteen colours on a 320 x 200 grid is exactly what PNG's colour type 3 is
/// for, so this is a palette, a bit depth and the indices — the `png` crate
/// does the rest. That is the point of the dependency: none of the container's
/// details are this project's problem.
///
/// # Panics
///
/// If the encoder refuses what is handed to it. The size, the palette's length
/// and the pixel count are all fixed by `to7-core`, so a failure here is a
/// mistake in this function rather than anything about the machine.
#[must_use]
pub fn png(frame: &Frame) -> Vec<u8> {
    let mut out = Vec::new();
    let palette: Vec<u8> = to7_core::video::palette().into_iter().flatten().collect();

    let mut encoder = png::Encoder::new(&mut out, to7_core::WIDTH as u32, to7_core::HEIGHT as u32);
    encoder.set_color(png::ColorType::Indexed);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_palette(palette);

    let mut writer = encoder.write_header().expect("a fixed 320x200 header");
    writer
        .write_image_data(frame.pixels())
        .expect("64000 indices, which is what the header just promised");
    writer
        .finish()
        .expect("a Vec takes everything written to it");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use to7_core::video::{PAGE_LEN, SCANNED_PER_PAGE};

    fn page(byte: u8) -> Vec<u8> {
        vec![byte; PAGE_LEN]
    }

    /// The indices and the palette come back out the other side.
    ///
    /// Not a test of the `png` crate, which does not need one here: what this
    /// pins is that *our* pixels and *our* sixteen colours are what get handed
    /// to it. A frame encoded from the wrong buffer, or a palette flattened in
    /// the wrong order, would produce a perfectly valid PNG of the wrong
    /// picture.
    #[test]
    fn the_frame_and_the_palette_survive_the_round_trip() {
        let mut forme = page(0x00);
        forme[0] = 0x80; // the top-left pixel
        forme[SCANNED_PER_PAGE - 1] = 0xFF; // and the bottom-right one
        let frame = Frame::from_pages(&forme, &page(0b1100_1010), 0);

        let bytes = png(&frame);
        let mut decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
        // Without this the decoder expands the palette for us, and the indices
        // — the thing under test — never come back.
        decoder.set_transformations(png::Transformations::IDENTITY);
        let mut reader = decoder.read_info().expect("a PNG we just wrote");
        let mut out = vec![0u8; reader.output_buffer_size().expect("a bounded image")];
        let info = reader.next_frame(&mut out).expect("one frame");

        assert_eq!((info.width, info.height), (320, 200));
        assert_eq!(info.color_type, png::ColorType::Indexed);
        assert_eq!(info.bit_depth, png::BitDepth::Eight);
        assert_eq!(&out[..info.buffer_size()], frame.pixels());

        let expected: Vec<u8> = to7_core::video::palette().into_iter().flatten().collect();
        let plte = reader.info().palette.clone().expect("a PLTE chunk");
        assert_eq!(plte.as_ref(), expected.as_slice(), "sixteen colours, RGB");
    }
}
