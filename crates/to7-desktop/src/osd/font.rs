//! The font the on-screen messages are written in, and the only place that
//! knows how it is stored.
//!
//! # Where it comes from
//!
//! The bitmaps are copied from `font8x8_basic.h` in
//! [dhepper/font8x8](https://github.com/dhepper/font8x8), which its README
//! puts in the **public domain**. That README traces them to an assembler
//! file by Marcel Sondaar holding IBM's public-domain VGA fonts: this is the
//! PC's text-mode lettering. Public domain asks for nothing in return, so
//! nothing here conflicts with the project's Apache-2.0; the source is named
//! anyway, because a table of bytes with no provenance is one nobody can check
//! or replace.
//!
//! Only the characters the messages use are here — capitals, digits, the
//! space and `-`, `.` and `:` — copied byte for byte, so that any of them can
//! be compared with the original line it came from. Copied rather than taken
//! as a dependency: the `font8x8` crate exists and carries the same table, and
//! forty lines of data do not justify one.
//!
//! # How a glyph is stored
//!
//! Eight bytes, one per row, top row first. Within a row **bit 0 is the
//! leftmost pixel**, as in the source — the opposite of the order binary is
//! written in, so `0b0000_1100` is `..##....` on screen. The bytes are kept in
//! the source's order rather than reversed by hand: a transformation applied
//! to forty glyphs is forty chances to get one wrong, and a copy that no
//! longer matches its original cannot be checked against it.
//!
//! Every glyph leaves its last row and its last column dark, so characters
//! set side by side every [`WIDTH`] pixels are already spaced.
//!
//! # Changing it
//!
//! Nothing outside this file sees a byte. The drawing code asks [`Glyph::lit`]
//! whether a pixel is on, and sizes things by [`WIDTH`] and [`HEIGHT`], so
//! another font — another bit order, another height — means replacing this
//! file and its test, and nothing else.

/// One character of the font, as the drawing code sees it: a grid of pixels
/// that are on or off, and nothing about how they are stored.
#[derive(Debug, Clone, Copy)]
pub(super) struct Glyph([u8; 8]);

/// Width of every glyph, in pixels of the picture.
pub(super) const WIDTH: usize = 8;
/// Height of every glyph, in pixels of the picture.
pub(super) const HEIGHT: usize = 8;

impl Glyph {
    /// Whether the pixel at column `x`, row `y` is lit. Both count from the
    /// top-left corner.
    pub(super) const fn lit(self, x: usize, y: usize) -> bool {
        (self.0[y] >> x) & 1 != 0
    }
}

/// The glyph for `c`, or `None` for a character the font does not have.
pub(super) const fn glyph(c: char) -> Option<Glyph> {
    match c {
        ' ' => Some(Glyph([0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00])),
        '-' => Some(Glyph([0x00, 0x00, 0x00, 0x3F, 0x00, 0x00, 0x00, 0x00])),
        '.' => Some(Glyph([0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C, 0x00])),
        '0' => Some(Glyph([0x3E, 0x63, 0x73, 0x7B, 0x6F, 0x67, 0x3E, 0x00])),
        '1' => Some(Glyph([0x0C, 0x0E, 0x0C, 0x0C, 0x0C, 0x0C, 0x3F, 0x00])),
        '2' => Some(Glyph([0x1E, 0x33, 0x30, 0x1C, 0x06, 0x33, 0x3F, 0x00])),
        '3' => Some(Glyph([0x1E, 0x33, 0x30, 0x1C, 0x30, 0x33, 0x1E, 0x00])),
        '4' => Some(Glyph([0x38, 0x3C, 0x36, 0x33, 0x7F, 0x30, 0x78, 0x00])),
        '5' => Some(Glyph([0x3F, 0x03, 0x1F, 0x30, 0x30, 0x33, 0x1E, 0x00])),
        '6' => Some(Glyph([0x1C, 0x06, 0x03, 0x1F, 0x33, 0x33, 0x1E, 0x00])),
        '7' => Some(Glyph([0x3F, 0x33, 0x30, 0x18, 0x0C, 0x0C, 0x0C, 0x00])),
        '8' => Some(Glyph([0x1E, 0x33, 0x33, 0x1E, 0x33, 0x33, 0x1E, 0x00])),
        '9' => Some(Glyph([0x1E, 0x33, 0x33, 0x3E, 0x30, 0x18, 0x0E, 0x00])),
        ':' => Some(Glyph([0x00, 0x0C, 0x0C, 0x00, 0x00, 0x0C, 0x0C, 0x00])),
        'A' => Some(Glyph([0x0C, 0x1E, 0x33, 0x33, 0x3F, 0x33, 0x33, 0x00])),
        'B' => Some(Glyph([0x3F, 0x66, 0x66, 0x3E, 0x66, 0x66, 0x3F, 0x00])),
        'C' => Some(Glyph([0x3C, 0x66, 0x03, 0x03, 0x03, 0x66, 0x3C, 0x00])),
        'D' => Some(Glyph([0x1F, 0x36, 0x66, 0x66, 0x66, 0x36, 0x1F, 0x00])),
        'E' => Some(Glyph([0x7F, 0x46, 0x16, 0x1E, 0x16, 0x46, 0x7F, 0x00])),
        'F' => Some(Glyph([0x7F, 0x46, 0x16, 0x1E, 0x16, 0x06, 0x0F, 0x00])),
        'G' => Some(Glyph([0x3C, 0x66, 0x03, 0x03, 0x73, 0x66, 0x7C, 0x00])),
        'H' => Some(Glyph([0x33, 0x33, 0x33, 0x3F, 0x33, 0x33, 0x33, 0x00])),
        'I' => Some(Glyph([0x1E, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x1E, 0x00])),
        'J' => Some(Glyph([0x78, 0x30, 0x30, 0x30, 0x33, 0x33, 0x1E, 0x00])),
        'K' => Some(Glyph([0x67, 0x66, 0x36, 0x1E, 0x36, 0x66, 0x67, 0x00])),
        'L' => Some(Glyph([0x0F, 0x06, 0x06, 0x06, 0x46, 0x66, 0x7F, 0x00])),
        'M' => Some(Glyph([0x63, 0x77, 0x7F, 0x7F, 0x6B, 0x63, 0x63, 0x00])),
        'N' => Some(Glyph([0x63, 0x67, 0x6F, 0x7B, 0x73, 0x63, 0x63, 0x00])),
        'O' => Some(Glyph([0x1C, 0x36, 0x63, 0x63, 0x63, 0x36, 0x1C, 0x00])),
        'P' => Some(Glyph([0x3F, 0x66, 0x66, 0x3E, 0x06, 0x06, 0x0F, 0x00])),
        'Q' => Some(Glyph([0x1E, 0x33, 0x33, 0x33, 0x3B, 0x1E, 0x38, 0x00])),
        'R' => Some(Glyph([0x3F, 0x66, 0x66, 0x3E, 0x36, 0x66, 0x67, 0x00])),
        'S' => Some(Glyph([0x1E, 0x33, 0x07, 0x0E, 0x38, 0x33, 0x1E, 0x00])),
        'T' => Some(Glyph([0x3F, 0x2D, 0x0C, 0x0C, 0x0C, 0x0C, 0x1E, 0x00])),
        'U' => Some(Glyph([0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x3F, 0x00])),
        'V' => Some(Glyph([0x33, 0x33, 0x33, 0x33, 0x33, 0x1E, 0x0C, 0x00])),
        'W' => Some(Glyph([0x63, 0x63, 0x63, 0x6B, 0x7F, 0x77, 0x63, 0x00])),
        'X' => Some(Glyph([0x63, 0x63, 0x36, 0x1C, 0x1C, 0x36, 0x63, 0x00])),
        'Y' => Some(Glyph([0x33, 0x33, 0x33, 0x1E, 0x0C, 0x0C, 0x1E, 0x00])),
        'Z' => Some(Glyph([0x7F, 0x63, 0x31, 0x18, 0x4C, 0x66, 0x7F, 0x00])),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `1` as it should look on screen, written as a picture rather than
    /// as bytes: whichever end of a byte the source calls "left", this is
    /// what the drawing code must get back. A glyph read in the wrong bit
    /// order comes out mirrored, and fails here on the first row.
    #[test]
    fn a_glyph_reads_left_to_right_and_top_to_bottom() {
        let expected = [
            "..##....", //
            ".###....", //
            "..##....", //
            "..##....", //
            "..##....", //
            "..##....", //
            "######..", //
            "........", //
        ];
        let one = glyph('1').expect("the font has a 1");
        for (y, row) in expected.iter().enumerate() {
            let drawn: String = (0..WIDTH)
                .map(|x| if one.lit(x, y) { '#' } else { '.' })
                .collect();
            assert_eq!(drawn, *row, "row {y}");
        }
    }
}
