//! Short messages written over the picture for a moment, to say that something
//! the user asked for has happened.
//!
//! # Why
//!
//! Saving a state, loading one and taking a screenshot used to answer with a
//! line on stderr and nothing else. From a terminal that is enough; from the
//! `.app` or the Windows installer there is no terminal, and a key press with
//! no visible effect looks like a key press that did nothing. Failures already
//! have a dialog of their own — see `Emulator::complain` in the binary — so
//! what is said here is that things went **right**, and it goes away by
//! itself after a couple of seconds.
//!
//! # Drawn over the window, never into the machine's frame
//!
//! A message is drawn into the window's buffer **after** `scale::present` has
//! put the picture there, and the machine's `Frame` is never touched. That is
//! not a detail. `to7-core` renders palette indices and stops there; a frame
//! with a message in it would be a frame the machine never produced. And a
//! screenshot reads the frame again from the machine, so a message on screen
//! can never end up in the PNG — including the message that says the
//! screenshot was taken.
//!
//! The letters are scaled by the same integer factor as the picture, so they
//! are made of the same size of pixel as what they sit on, and the text has
//! the machine's own grain rather than a host font's.
//!
//! # The font
//!
//! A bitmap font of its own, in the private `font` module, which is the only
//! code that knows how a glyph is stored. No font dependency, no host font,
//! nothing read from the ROMs: the ROM's character set is the machine's, and
//! where it lives is a fact about the machine that a frontend has no business
//! knowing.

mod font;

use crate::scale::{self, Placement};
use std::time::{Duration, Instant};
use to7_core::video::HEIGHT;
use to7_files::savestate::Slot;

/// How long a message stays on screen.
pub const DURATION: Duration = Duration::from_secs(2);

/// The message on screen, and since when.
///
/// One at a time: a new one replaces the old and starts its own
/// [`DURATION`], so saving twice in a row shows the second for as long as the
/// first. `Osd::default()` holds nothing. The time is always handed in rather
/// than read here, which is what lets the tests cross the end of a message
/// without waiting for it.
#[derive(Debug, Default)]
pub struct Osd {
    shown: Option<(String, Instant)>,
}

/// What is shown once `slot` has been written.
#[must_use]
pub fn saved(slot: Slot) -> String {
    format!("SAVED TO SLOT {}", slot.number())
}

/// What is shown once `slot` has been loaded and the machine is running it.
#[must_use]
pub fn loaded(slot: Slot) -> String {
    format!("LOADED SLOT {}", slot.number())
}

/// What is shown when `slot` is asked for and holds nothing.
///
/// Not a failure, so it has no dialog; this is the only sign of it outside
/// the terminal.
#[must_use]
pub fn empty(slot: Slot) -> String {
    format!("SLOT {} IS EMPTY", slot.number())
}

/// What is shown once a screenshot has been written. It does not name the
/// file — the font has no lower case — and stderr still does.
#[must_use]
pub fn screenshot() -> String {
    String::from("SCREENSHOT SAVED")
}

impl Osd {
    /// Puts `text` on screen from `now`, replacing whatever was there.
    pub fn show(&mut self, text: String, now: Instant) {
        self.shown = Some((text, now));
    }

    /// The message to draw at `now`, or `None` once it has been up for
    /// `DURATION` — or if there never was one.
    #[must_use]
    pub fn current(&self, now: Instant) -> Option<&str> {
        if let Some((msg, date)) = &self.shown {
            if now.saturating_duration_since(*date) < DURATION {
                Some(msg.as_str())
            } else {
                None
            }
        } else {
            None
        }
    }
}

/// Applies `paint` to every surface pixel that picture pixel `(px, py)`
/// covers, clipped to the surface.
fn block(
    out: &mut [u8],
    surface_width: u32,
    surface_height: u32,
    placement: Placement,
    (px, py): (usize, usize),
    paint: impl Fn(&mut [u8]),
) {
    let factor = placement.factor as usize;
    let (width, height) = (surface_width as usize, surface_height as usize);
    let sx = placement.x as usize + px * factor;
    let sy = placement.y as usize + py * factor;
    for dy in 0..factor {
        if sy + dy >= height {
            continue;
        }
        for dx in 0..factor {
            if sx + dx >= width {
                continue;
            }
            let i = ((sy + dy) * width + (sx + dx)) * scale::BYTES_PER_PIXEL;
            paint(&mut out[i..i + scale::BYTES_PER_PIXEL]);
        }
    }
}

/// Writes `text` over the picture already in `out`, at the bottom left, in
/// pixels as large as the picture's own.
pub fn draw(text: &str, surface_width: u32, surface_height: u32, out: &mut [u8]) {
    let placement = scale::fit(surface_width, surface_height);
    let x0 = font::WIDTH;
    let y0 = HEIGHT - 2 * font::HEIGHT;
    let char_count = text.chars().count();
    for py in y0 - 1..y0 + font::HEIGHT {
        for px in x0 - 1..x0 + char_count * font::WIDTH {
            block(
                out,
                surface_width,
                surface_height,
                placement,
                (px, py),
                |pixel| {
                    for byte in &mut pixel[..3] {
                        *byte /= 2;
                    }
                },
            );
        }
    }
    for (i, c) in text.chars().enumerate() {
        if let Some(glyph) = font::glyph(c) {
            for y in 0..font::HEIGHT {
                for x in 0..font::WIDTH {
                    if glyph.lit(x, y) {
                        let px = x0 + i * font::WIDTH + x;
                        let py = y0 + y;
                        block(
                            out,
                            surface_width,
                            surface_height,
                            placement,
                            (px, py),
                            |pixel| pixel.copy_from_slice(&[0xFF; scale::BYTES_PER_PIXEL]),
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every message the emulator can show, for every slot, is made of
    /// characters the font has. The font is a small subset on purpose, and a
    /// message with a character outside it would show a gap on screen and say
    /// nothing anywhere else: the binary that shows it has no tests.
    #[test]
    fn every_message_can_be_drawn() {
        let messages = Slot::all()
            .flat_map(|slot| [saved(slot), loaded(slot), empty(slot)])
            .chain([screenshot()]);
        for message in messages {
            for c in message.chars() {
                assert!(font::glyph(c).is_some(), "{c:?} in {message:?}");
            }
        }
    }

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn nothing_is_shown_before_the_first_message() {
        let osd = Osd::default();
        assert_eq!(osd.current(Instant::now()), None);
    }

    #[test]
    fn a_message_is_shown_from_the_moment_it_is_given() {
        let t0 = Instant::now();
        let mut osd = Osd::default();
        osd.show(screenshot(), t0);
        assert_eq!(osd.current(t0), Some("SCREENSHOT SAVED"));
    }

    /// The boundary, from both sides: still up a millisecond before
    /// `DURATION`, gone at `DURATION` exactly.
    #[test]
    fn a_message_lasts_exactly_its_duration() {
        let t0 = Instant::now();
        let mut osd = Osd::default();
        osd.show(screenshot(), t0);
        assert_eq!(osd.current(t0 + (DURATION - MS)), Some("SCREENSHOT SAVED"));
        assert_eq!(osd.current(t0 + DURATION), None);
        assert_eq!(osd.current(t0 + DURATION * 10), None);
    }

    /// Saving twice in a row shows the second message for its full duration,
    /// not for what was left of the first one's.
    #[test]
    fn a_new_message_replaces_the_old_one_and_restarts_the_clock() {
        let slot = Slot::new(3).expect("3 is a slot");
        let t0 = Instant::now();
        let t1 = t0 + DURATION * 3 / 4;
        let mut osd = Osd::default();
        osd.show(saved(slot), t0);
        osd.show(loaded(slot), t1);

        assert_eq!(osd.current(t1), Some("LOADED SLOT 3"));
        // Past the first message's end, inside the second's.
        assert_eq!(osd.current(t0 + DURATION), Some("LOADED SLOT 3"));
        assert_eq!(osd.current(t1 + (DURATION - MS)), Some("LOADED SLOT 3"));
        assert_eq!(osd.current(t1 + DURATION), None);
    }

    /// A `now` from before the message — which nothing should pass, but a
    /// clumsy caller could — shows it rather than panicking.
    #[test]
    fn a_time_before_the_message_does_not_panic() {
        let before = Instant::now();
        let t0 = before + MS;
        let mut osd = Osd::default();
        osd.show(screenshot(), t0);
        assert_eq!(osd.current(before), Some("SCREENSHOT SAVED"));
    }

    /// Which surface pixels `block` painted, as `(x, y)`, in row order. Each
    /// one is marked by writing its first byte, on a buffer that starts at
    /// zero everywhere.
    fn painted(
        width: u32,
        height: u32,
        placement: Placement,
        at: (usize, usize),
    ) -> Vec<(u32, u32)> {
        let mut out = vec![0u8; width as usize * height as usize * scale::BYTES_PER_PIXEL];
        block(&mut out, width, height, placement, at, |pixel| pixel[0] = 1);
        out.chunks_exact(scale::BYTES_PER_PIXEL)
            .enumerate()
            .filter(|(_, pixel)| pixel[0] == 1)
            .map(|(i, _)| (i as u32 % width, i as u32 / width))
            .collect()
    }

    /// The expectation is written out square by square rather than computed:
    /// at factor 3, with the picture starting at (10, 5), picture pixel
    /// (1, 1) is surface pixels 13 to 15 across and 8 to 10 down, and nothing
    /// else.
    #[test]
    fn a_picture_pixel_covers_a_factor_by_factor_square_of_the_surface() {
        let placement = Placement {
            factor: 3,
            x: 10,
            y: 5,
        };
        #[rustfmt::skip]
        let expected = vec![
            (13, 8),  (14, 8),  (15, 8),
            (13, 9),  (14, 9),  (15, 9),
            (13, 10), (14, 10), (15, 10),
        ];
        assert_eq!(painted(40, 30, placement, (1, 1)), expected);
    }

    /// A square straddling the surface's right and bottom edges keeps the
    /// part that is on it, and does not index past the buffer.
    #[test]
    fn a_square_off_the_edge_of_the_surface_is_clipped() {
        let placement = Placement {
            factor: 4,
            x: 0,
            y: 0,
        };
        // Picture pixel (2, 1) is surface pixels 8 to 11 across and 4 to 7
        // down; the surface stops at 10 across and 6 down.
        let expected = vec![(8, 4), (9, 4), (8, 5), (9, 5)];
        assert_eq!(painted(10, 6, placement, (2, 1)), expected);
        // Entirely off the surface: nothing at all.
        assert_eq!(painted(10, 6, placement, (5, 5)), vec![]);
    }

    /// What every pixel of a surface is before a message is drawn on it:
    /// mid-grey and half opaque, so that darkening (halving) and lighting
    /// (`0xFF`) are both visible, and so is an alpha byte that was touched.
    const BEFORE: [u8; scale::BYTES_PER_PIXEL] = [0x80, 0x80, 0x80, 0x80];
    const DARKENED: [u8; scale::BYTES_PER_PIXEL] = [0x40, 0x40, 0x40, 0x80];
    const LIT: [u8; scale::BYTES_PER_PIXEL] = [0xFF; scale::BYTES_PER_PIXEL];

    /// 1000 x 600 fits the picture at factor 3, 960 x 600, with a 20-pixel
    /// letterbox on either side and none above or below — so that an offset
    /// forgotten anywhere moves the message.
    const SURFACE: (u32, u32) = (1000, 600);
    const FACTOR: u32 = 3;
    const LEFT: u32 = 20;

    /// `text` drawn on a `BEFORE` surface of `SURFACE`'s size, as one entry
    /// per pixel.
    fn drawn(text: &str) -> Vec<[u8; scale::BYTES_PER_PIXEL]> {
        let (width, height) = SURFACE;
        assert_eq!(
            scale::fit(width, height),
            Placement {
                factor: FACTOR,
                x: LEFT,
                y: 0
            },
            "the surface these tests are written for"
        );
        let mut out = BEFORE.repeat(width as usize * height as usize);
        draw(text, width, height, &mut out);
        out.chunks_exact(scale::BYTES_PER_PIXEL)
            .map(|pixel| pixel.try_into().expect("four bytes"))
            .collect()
    }

    /// The surface pixel at `(x, y)` of a surface `drawn` returned.
    fn at(pixels: &[[u8; scale::BYTES_PER_PIXEL]], x: u32, y: u32) -> [u8; scale::BYTES_PER_PIXEL] {
        pixels[(y * SURFACE.0 + x) as usize]
    }

    /// The band is the text's cells plus one picture pixel above and to the
    /// left — picture columns 7 to 8 + 8n, rows 183 to 191 — and nothing
    /// outside it changes. Inside it every pixel is either darkened or lit:
    /// a message never leaves a hole in its own background.
    #[test]
    fn a_message_touches_its_band_and_nothing_else() {
        let text = "SAVED TO SLOT 3";
        let n = text.chars().count() as u32;
        let pixels = drawn(text);
        let columns = (LEFT + 7 * FACTOR)..(LEFT + (8 + 8 * n) * FACTOR);
        let rows = (183 * FACTOR)..(192 * FACTOR);
        for y in 0..SURFACE.1 {
            for x in 0..SURFACE.0 {
                let pixel = at(&pixels, x, y);
                if columns.contains(&x) && rows.contains(&y) {
                    assert!(pixel == DARKENED || pixel == LIT, "({x}, {y}) is {pixel:?}");
                } else {
                    assert_eq!(pixel, BEFORE, "({x}, {y}) is outside the band");
                }
            }
        }
    }

    /// Where the first lit pixel lands, worked out by hand. The `S`'s top row
    /// is `.####...`, so its first lit pixel is column 1 of the glyph; the
    /// text starts at picture pixel (8, 184); so it is picture pixel (9, 184),
    /// which at factor 3 behind a 20-pixel letterbox is surface pixel
    /// (20 + 27, 552). A space in front moves it one cell, 8 picture pixels,
    /// to the right.
    #[test]
    fn a_character_lands_in_its_own_cell() {
        let first_lit = |text: &str| {
            let pixels = drawn(text);
            let i = pixels
                .iter()
                .position(|&p| p == LIT)
                .expect("something is lit");
            (i as u32 % SURFACE.0, i as u32 / SURFACE.0)
        };
        assert_eq!(first_lit("S"), (47, 552));
        assert_eq!(first_lit(" S"), (47 + 8 * FACTOR, 552));
    }

    /// Every lit pixel of the glyph becomes a whole `FACTOR` x `FACTOR`
    /// square of white, and no other pixel is white.
    #[test]
    fn a_lit_glyph_pixel_is_a_factor_by_factor_square() {
        let glyph = font::glyph('1').expect("the font has a 1");
        let lit = (0..font::HEIGHT)
            .flat_map(|y| (0..font::WIDTH).map(move |x| (x, y)))
            .filter(|&(x, y)| glyph.lit(x, y))
            .count();
        let white = drawn("1").iter().filter(|&&p| p == LIT).count();
        assert_eq!(white, lit * (FACTOR * FACTOR) as usize);
    }

    /// A window smaller than the picture — factor 1, the band partly or
    /// wholly off the surface — clips the message rather than panicking.
    #[test]
    fn a_window_too_small_for_the_message_does_not_panic() {
        for (width, height) in [(100, 50), (100, 190), (1, 1), (320, 200)] {
            let mut out = BEFORE.repeat(width as usize * height as usize);
            draw("SCREENSHOT SAVED", width, height, &mut out);
        }
    }
}
