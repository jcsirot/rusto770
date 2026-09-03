//! Turning the two video pages into a picture.
//!
//! There are 16 KB of video RAM and the machine sees 8 KB of it at a time
//! ([`machine`][crate::machine] says which). The screen does not: it reads
//! **both** pages, always the same two, whatever the MC6846's bit 0 is doing
//! to the CPU's window. MAME's `m_vpage` is set only by the TO8/TO9 video
//! devices and stays at zero here, so the displayed pages are the first two.
//!
//! * the *forme* page — which of a byte's eight pixels are lit;
//! * the *couleur* page — the two colours those eight pixels choose between.
//!
//! 40 bytes to a line, 200 lines: 8000 of each page's 8192 bytes are seen, and
//! the remaining 192 are not scanned out.
//!
//! # What is transcribed, and from where
//!
//! Three things are decided by the hardware and cannot be reasoned out from
//! first principles. All three are taken from MAME, which is the oracle
//! everything else in this repository is scored against, and each is named at
//! the point where it is used:
//!
//! * the **colour encoding** — `UPDATE_LOW(to770)` in
//!   `src/mame/thomson/to_video.cpp`. See [`gpl`];
//! * the **palette** — `thom_pal_init` and `thom_configure_palette` in
//!   `src/mame/thomson/thomson_m.cpp`. The palette PROM is `NO_DUMP` in the
//!   romset, so MAME's own values are the source and there is no chip to read.
//!   See [`PALETTE_12BIT`];
//! * the **border colour** — `to770_timer_port_out` in the same file. See
//!   [`border_index`].
//!
//! # No clock, and nothing to advance
//!
//! A [`Frame`] is computed from video RAM when someone asks for one. There is
//! no beam, no `tick`, and no scheduler: the monitor never arms the system
//! PIA's `CA1` during the boot, so nothing in the machine waits for the
//! screen, and the milestone that makes the machine live in time is where that
//! design gets made.
//!
//! # It stops at palette indices
//!
//! [`Frame`] holds one index per pixel, and [`palette`] says what the sixteen
//! indices look like. Encoding a PNG is the tool's job: `to7-core` will be
//! linked into a frontend and takes no image dependency.

use core::fmt;

/// The visible width, in pixels.
pub const WIDTH: usize = 320;

/// The visible height, in lines.
pub const HEIGHT: usize = 200;

/// How many bytes of a page one line takes. Each describes eight pixels.
pub const BYTES_PER_LINE: usize = WIDTH / 8;

/// One video page, of which [`SCANNED_PER_PAGE`] bytes reach the screen.
pub const PAGE_LEN: usize = 0x2000;

/// How much of a page the screen reads: 40 bytes a line, 200 lines.
pub const SCANNED_PER_PAGE: usize = BYTES_PER_LINE * HEIGHT;

/// The sixteen colours, as MAME's `thom_pal_init` has them.
///
/// Transcribed from `src/mame/thomson/thomson_m.cpp`, where the table carries
/// the comment that the TO7 and TO7/70 palette is hardcoded in ROM and assumed
/// to match what a TO8 sets up at boot. **The palette PROM is `NO_DUMP` in the
/// `to770` romset** — `a2.i23` in `thomson.cpp` — so there is no dump to
/// prefer over this, and MAME's values are what the comparison is against
/// anyway.
///
/// Each entry is twelve bits of colour, four per component, **blue high and
/// red low**: `red = e & 15`, `green = (e >> 4) & 15`, `blue = (e >> 8) & 15`.
/// Bit 12 of entry 0 is MAME's transparency flag, which nothing here uses and
/// which [`palette`] masks off; the colour it carries is black either way.
pub const PALETTE_12BIT: [u16; 16] = [
    0x1000, // 0: black
    0x000F, // 1: red
    0x00F0, // 2: green
    0x00FF, // 3: yellow
    0x0F00, // 4: blue
    0x0F0F, // 5: purple
    0x0FF0, // 6: cyan
    0x0FFF, // 7: white
    0x0777, // 8: gray
    0x033A, // 9: pink
    0x03A3, // a: light green
    0x03AA, // b: light yellow
    0x0A33, // c: light blue
    0x0A3A, // d: redish pink
    0x0EE7, // e: light cyan
    0x007B, // f: orange
];

/// What the sixteen colours are called, from the comments on the table above.
///
/// For a report to read as "border: index 8, gray" rather than "border: 8".
/// MAME's spelling is kept, typos and all, so that the two can be compared
/// without a translation step.
pub const COLOUR_NAMES: [&str; 16] = [
    "black",
    "red",
    "green",
    "yellow",
    "blue",
    "purple",
    "cyan",
    "white",
    "gray",
    "pink",
    "light green",
    "light yellow",
    "light blue",
    "redish pink",
    "light cyan",
    "orange",
];

/// The gamma MAME corrects the Thomson palette with, as an exponent.
///
/// `thom_configure_palette` is called with `1.0 / 2.8` and raises each
/// component to it: the EF9369 palette chip of the TO8 has a built-in gamma of
/// 2.8, and MAME's comment says the TO7/70 is given the same treatment because
/// it looks right — "but is not verified". That caveat is theirs and it is
/// kept here: this is a rendering choice copied from the oracle, not a
/// measurement.
const GAMMA: f64 = 1.0 / 2.8;

/// The sixteen colours as 8-bit RGB.
///
/// The formula is MAME's, not a table typed from one: `thom_configure_palette`
/// computes `255 * (v / 15) ^ gamma` per component and truncates, which is
/// what this reproduces component by component. Keeping the arithmetic means
/// the twelve-bit entries above stay the thing that was transcribed.
#[must_use]
pub fn palette() -> [[u8; 3]; 16] {
    let mut rgb = [[0u8; 3]; 16];
    for (entry, out) in PALETTE_12BIT.iter().zip(rgb.iter_mut()) {
        *out = [
            level(entry & 0xF),
            level((entry >> 4) & 0xF),
            level((entry >> 8) & 0xF),
        ];
    }
    rgb
}

/// One four-bit component, gamma-corrected the way MAME's pen table is.
fn level(component: u16) -> u8 {
    (255.0 * (f64::from(component) / 15.0).powf(GAMMA)) as u8
}

/// The eight pixels one byte of each page describes, left to right.
///
/// MAME calls the group a GPL and draws it in `UPDATE_LOW(to770)`, in
/// `src/mame/thomson/to_video.cpp`:
///
/// ```text
/// c[0] = pal[ ((ramb & 7) | ((ramb>>4) & 8)) ^ 8 ];
/// c[1] = pal[ ((ramb >> 3) & 15) ^ 8 ];
/// for ( i = 0; i < 8; i++, rama >>= 1 )
///         dst[ 7 - i ] = c[ rama & 1 ];
/// ```
///
/// where `rama` is the *forme* byte and `ramb` the *couleur* byte. Three
/// things come out of it, and all three are the kind of detail that produces a
/// picture which is merely *wrong* rather than obviously broken:
///
/// **A set bit is `c[1]`**, the foreground, and it lives in the couleur byte's
/// bits 3-6. The background is bits 0-2 plus **bit 7** as its high bit — the
/// split is odd because the TO7/70 kept the TO7's encoding and grew a fourth
/// bit into whatever was free.
///
/// **Both indices are `^ 8`.** The top bit of a colour is the "pastel" bit and
/// it arrives inverted; `UPDATE_LOW(to9)` is the same function without the
/// XOR, which is exactly the mistake this documents.
///
/// **Bit 7 of the forme byte is the leftmost pixel.** MAME writes `dst[7 - i]`
/// while shifting `rama` right, so the low bit lands on the right.
#[must_use]
pub const fn gpl(forme: u8, couleur: u8) -> [u8; 8] {
    let foreground = ((couleur >> 3) & 0x0F) ^ 8;
    let background = ((couleur & 0x07) | ((couleur >> 4) & 0x08)) ^ 8;

    let mut pixels = [0u8; 8];
    let mut i = 0;
    while i < 8 {
        pixels[i] = if forme & (0x80 >> i) == 0 {
            background
        } else {
            foreground
        };
        i += 1;
    }
    pixels
}

/// The border colour the MC6846's port is driving, as a palette index.
///
/// `to770_timer_port_out`, in `src/mame/thomson/thomson_m.cpp`:
///
/// ```text
/// m_video->set_border_color( ((data & 0x10) ? 1 : 0) |
///                         ((data & 0x20) ? 2 : 0) |
///                         ((data & 0x40) ? 4 : 0) |
///                         ((data & 0x04) ? 0 : 8) );
/// ```
///
/// Bits 4, 5 and 6 in order, and **bit 2 inverted** on top. Note what is *not*
/// here: the `^ 8` that [`gpl`] applies to a pixel colour. A port reading zero
/// therefore selects index 8, grey — which is what
/// `to770_video_device::device_reset` sets the border to on its own, so the
/// two agree at power-on rather than only looking as if they did.
#[must_use]
pub const fn border_index(port: u8) -> u8 {
    (if port & 0x10 == 0 { 0 } else { 1 })
        | (if port & 0x20 == 0 { 0 } else { 2 })
        | (if port & 0x40 == 0 { 0 } else { 4 })
        | (if port & 0x04 == 0 { 8 } else { 0 })
}

/// One screen: [`WIDTH`] × [`HEIGHT`] palette indices, and the border's.
///
/// The border is carried rather than drawn. It is not in video RAM, it says
/// nothing about what the machine computed, and giving it a size here would
/// mean deciding how many pixels of it a frame owns — MAME's own answer, 56
/// columns and 47 lines, is a property of its screen timing and not of the
/// picture. Whoever displays this may paint it.
#[derive(Clone)]
pub struct Frame {
    pixels: Box<[u8]>,
    border: u8,
}

impl fmt::Debug for Frame {
    /// 64 000 indices are not a useful thing to print.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Frame")
            .field("width", &WIDTH)
            .field("height", &HEIGHT)
            .field("border", &self.border)
            .finish_non_exhaustive()
    }
}

impl Frame {
    /// The picture two pages describe.
    ///
    /// # Panics
    ///
    /// If either page is shorter than [`SCANNED_PER_PAGE`]. Both are 8 KB on
    /// the machine; the bound is what the screen actually reads.
    #[must_use]
    pub fn from_pages(forme: &[u8], couleur: &[u8], border: u8) -> Self {
        assert!(
            forme.len() >= SCANNED_PER_PAGE && couleur.len() >= SCANNED_PER_PAGE,
            "a page is {SCANNED_PER_PAGE} bytes of screen"
        );

        let mut pixels = vec![0u8; WIDTH * HEIGHT].into_boxed_slice();
        for byte in 0..SCANNED_PER_PAGE {
            let eight = gpl(forme[byte], couleur[byte]);
            // 40 bytes to a line, so a byte's eight pixels start at eight
            // times its offset — line breaks fall where they should on their
            // own, because 40 × 8 is the width.
            pixels[byte * 8..byte * 8 + 8].copy_from_slice(&eight);
        }

        Self { pixels, border }
    }

    /// The palette index at `(x, y)`, the origin being the top left corner.
    ///
    /// # Panics
    ///
    /// If the point is off the screen.
    #[must_use]
    pub fn pixel(&self, x: usize, y: usize) -> u8 {
        assert!(
            x < WIDTH && y < HEIGHT,
            "({x}, {y}) is off a {WIDTH}x{HEIGHT} screen"
        );
        self.pixels[y * WIDTH + x]
    }

    /// Every pixel, line by line from the top.
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// The border's palette index. See [`border_index`].
    #[must_use]
    pub const fn border(&self) -> u8 {
        self.border
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of `byte`, long enough to be scanned.
    fn page(byte: u8) -> Vec<u8> {
        vec![byte; PAGE_LEN]
    }

    // ============================================== the encoding

    /// The couleur byte's two halves, assembled bit by bit from what the
    /// MAME arm names, rather than by repeating its shifts. Any exhaustive
    /// test below is only worth as much as this being an independent
    /// restatement.
    fn colours_of(couleur: u8) -> (u8, u8) {
        let bit = |n: u8| u8::from(couleur & (1 << n) != 0);
        // Foreground: bits 3, 4, 5 then bit 6 inverted, low bit first.
        let foreground = bit(3) | (bit(4) << 1) | (bit(5) << 2) | ((bit(6) ^ 1) << 3);
        // Background: bits 0, 1, 2 then bit 7 inverted.
        let background = bit(0) | (bit(1) << 1) | (bit(2) << 2) | ((bit(7) ^ 1) << 3);
        (foreground, background)
    }

    /// The test that catches an inverted nibble before anyone has to squint at
    /// a screenshot: the two colours are made different on purpose, so a
    /// renderer that swapped them cannot pass.
    #[test]
    fn a_set_bit_takes_the_foreground_colour_and_a_clear_bit_the_background() {
        // Foreground 1 (red), background 2 (green), both after the ^8. Bit 7
        // is set because the background's high bit arrives inverted: a byte
        // that "looks like" 1 and 2 in the datasheet's nibbles is not.
        let couleur = 0b1100_1010;
        assert_eq!(colours_of(couleur), (1, 2), "the byte the test is built on");

        assert_eq!(gpl(0xFF, couleur), [1; 8], "every bit set");
        assert_eq!(gpl(0x00, couleur), [2; 8], "every bit clear");
    }

    /// Bit 7 of the forme byte is the leftmost pixel. Getting this backwards
    /// mirrors the screen, which is not obvious on a symmetric character.
    #[test]
    fn the_forme_bytes_high_bit_is_the_leftmost_pixel() {
        let couleur = 0b1100_1010; // foreground 1, background 2

        assert_eq!(gpl(0x80, couleur), [1, 2, 2, 2, 2, 2, 2, 2]);
        assert_eq!(gpl(0x01, couleur), [2, 2, 2, 2, 2, 2, 2, 1]);
    }

    #[test]
    fn alternating_bits_alternate_the_two_colours() {
        let couleur = 0b1100_1010; // foreground 1, background 2

        assert_eq!(gpl(0xAA, couleur), [1, 2, 1, 2, 1, 2, 1, 2]);
        assert_eq!(gpl(0x55, couleur), [2, 1, 2, 1, 2, 1, 2, 1]);
    }

    /// Every couleur byte there is, against the bit-by-bit definition. The
    /// split is odd enough — bits 3-6 against bits 0-2 plus bit 7, both
    /// inverted at the top — that sampling it would prove very little.
    #[test]
    fn every_colour_byte_splits_the_way_mames_to770_mode_splits_it() {
        for couleur in 0..=u8::MAX {
            let (foreground, background) = colours_of(couleur);
            assert_eq!(
                gpl(0xFF, couleur),
                [foreground; 8],
                "couleur ${couleur:02X}"
            );
            assert_eq!(
                gpl(0x00, couleur),
                [background; 8],
                "couleur ${couleur:02X}"
            );
        }
    }

    /// Both indices are inverted at the top bit. `UPDATE_LOW(to9)` is the same
    /// function without it, so this is a real fork in the road and not a
    /// tautology.
    #[test]
    fn a_colour_byte_of_zero_selects_the_pastel_colours() {
        assert_eq!(gpl(0xFF, 0x00), [8; 8], "foreground: 0 ^ 8");
        assert_eq!(gpl(0x00, 0x00), [8; 8], "background: 0 ^ 8");
        assert_eq!(gpl(0xFF, 0xFF), [7; 8], "and all ones gives 15 ^ 8");
    }

    // ============================================== the geometry

    #[test]
    fn a_frame_is_320_by_200() {
        let frame = Frame::from_pages(&page(0), &page(0), 0);
        assert_eq!(frame.pixels().len(), 320 * 200);
        assert_eq!((WIDTH, HEIGHT), (320, 200));
        assert_eq!(BYTES_PER_LINE, 40);
    }

    /// The first byte of a page lands at the left edge of the top line, and
    /// line 1 starts 40 bytes after line 0. A renderer off by one line, or one
    /// that laid the bytes out column-first, fails here.
    #[test]
    fn a_line_is_forty_bytes_and_the_first_one_is_at_the_left_edge() {
        let mut forme = page(0x00);
        forme[0] = 0x80; // the top-left pixel
        forme[BYTES_PER_LINE] = 0x80; // and the first pixel of line 1
        forme[BYTES_PER_LINE - 1] = 0x01; // the last pixel of line 0

        // Foreground 1, background 2, so a lit pixel is tellable from a dark one.
        let frame = Frame::from_pages(&forme, &page(0b1100_1010), 0);

        assert_eq!(frame.pixel(0, 0), 1, "the top left corner");
        assert_eq!(frame.pixel(1, 0), 2, "and only that pixel");
        assert_eq!(frame.pixel(WIDTH - 1, 0), 1, "the right edge of line 0");
        assert_eq!(frame.pixel(0, 1), 1, "40 bytes on is the line below");
        assert_eq!(frame.pixel(0, 2), 2, "and 80 bytes on is not lit");
    }

    /// 8000 bytes of 8192 are scanned. The tail is not a line 200.
    #[test]
    fn the_last_scanned_byte_is_the_bottom_right_corner() {
        let mut forme = page(0x00);
        forme[SCANNED_PER_PAGE - 1] = 0xFF;
        forme[SCANNED_PER_PAGE] = 0xFF; // past the screen, and never seen

        let frame = Frame::from_pages(&forme, &page(0b1100_1010), 0);

        assert_eq!(frame.pixel(WIDTH - 1, HEIGHT - 1), 1);
        assert_eq!(frame.pixel(0, 0), 2, "nothing wrapped round");
        assert_eq!(SCANNED_PER_PAGE, 8000);
    }

    // ============================================== the two pages

    /// A renderer that read one page twice would look almost right on a
    /// monochrome screen and be wrong everywhere else.
    #[test]
    fn swapping_the_two_pages_changes_the_picture() {
        let forme = page(0xF0);
        let couleur = page(0b1100_1010);

        let right = Frame::from_pages(&forme, &couleur, 0);
        let swapped = Frame::from_pages(&couleur, &forme, 0);

        assert_eq!(right.pixel(0, 0), 1, "lit, from the forme page's high bits");
        assert_ne!(
            right.pixels(),
            swapped.pixels(),
            "the two pages do different jobs"
        );
    }

    /// Which page is which, stated as a fact rather than as an inequality: the
    /// forme page decides *where*, the couleur page decides *what colour*.
    #[test]
    fn the_forme_page_shapes_and_the_couleur_page_colours() {
        let mut forme = page(0x00);
        let mut couleur = page(0b1100_1010); // foreground 1, background 2
        forme[0] = 0xFF;
        couleur[1] = 0b1110_1100; // foreground 5, background 4

        let frame = Frame::from_pages(&forme, &couleur, 0);

        assert_eq!(frame.pixel(0, 0), 1, "byte 0 is lit, in its foreground");
        assert_eq!(
            frame.pixel(8, 0),
            4,
            "byte 1 is dark, in its own background"
        );
    }

    // ============================================== the palette and the border

    #[test]
    fn the_palette_has_sixteen_colours_and_the_ends_of_the_range_are_right() {
        let pal = palette();

        assert_eq!(pal.len(), 16);
        assert_eq!(pal[0], [0, 0, 0], "black, transparency bit and all");
        assert_eq!(pal[7], [255, 255, 255], "white");
        assert_eq!(pal[1], [255, 0, 0], "red is the low nibble");
        assert_eq!(pal[2], [0, 255, 0], "green the middle one");
        assert_eq!(pal[4], [0, 0, 255], "and blue the high one");
    }

    /// The gamma's direction, as a property rather than as a copy of the
    /// formula: correcting for a 2.8 gamma lifts the midtones, so half of full
    /// scale must come out well above half of 255.
    #[test]
    fn the_gamma_correction_lifts_the_midtones() {
        let pal = palette();
        let grey = pal[8];

        assert_eq!(grey[0], grey[1], "grey is grey");
        assert_eq!(grey[1], grey[2]);
        let linear = 255 * 7 / 15;
        assert!(
            u32::from(grey[0]) > linear,
            "7/15 of full scale corrected is {}, which is not above the linear {linear}",
            grey[0]
        );
        assert!(grey[0] < 255, "and still not white");
    }

    /// Bit 2 inverted is the whole trap: a port driving nothing selects grey,
    /// not black.
    #[test]
    fn a_port_of_zero_borders_the_screen_in_grey() {
        assert_eq!(border_index(0x00), 8);
        assert_eq!(border_index(0x04), 0, "bit 2 set clears the high bit");
    }

    /// Every port byte, against the bits `to770_timer_port_out` names.
    #[test]
    fn the_border_takes_bits_four_five_six_and_two_inverted() {
        for port in 0..=u8::MAX {
            let bit = |n: u8| u8::from(port & (1 << n) != 0);
            let expected = bit(4) | (bit(5) << 1) | (bit(6) << 2) | ((bit(2) ^ 1) << 3);
            assert_eq!(border_index(port), expected, "port ${port:02X}");
        }
    }

    /// The border is not a pixel colour: it skips the `^ 8` that [`gpl`]
    /// applies, and a frame carries it rather than drawing it.
    #[test]
    fn a_frame_carries_the_border_without_painting_it() {
        // Bit 4 for the low bit, bit 2 set so the inverted high bit is clear.
        let frame = Frame::from_pages(&page(0), &page(0), border_index(0x14));

        assert_eq!(frame.border(), 1);
        assert_eq!(frame.pixels().len(), WIDTH * HEIGHT, "and no border pixels");
    }
}
