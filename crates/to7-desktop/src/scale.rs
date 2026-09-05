//! Fitting a 320 x 200 picture into whatever size the window happens to be.
//!
//! # Why the window drives this and not a constant
//!
//! 320 x 200 is tiny on a modern display, so a fixed factor is the wrong
//! shape: the window is resizable and the picture fits itself to it.
//!
//! [`fit`] takes the largest **integer** factor that fits and centres the
//! result. Integer factors and nearest-neighbour keep the pixels crisp;
//! anything else turns a sharp 8 x 1 attribute cell — which is what the
//! TO7/70's colour encoding actually is — into mush.
//!
//! # The surface is measured in physical pixels
//!
//! On a Retina display a window sized in logical pixels has twice as many
//! physical ones, and a factor computed against the logical size is half what
//! it should be. Everything here is in **physical** pixels; the caller is
//! responsible for asking `winit` for the physical size rather than the
//! logical one, or the picture is soft on exactly the screens where sharpness
//! is the point.
//!
//! # The letterbox is the machine's border
//!
//! Best-fit integer scaling leaves bands around the picture, and the TO7/70
//! has a real border colour sitting in the MC6846's port that `to7-core`
//! already exposes. [`present`] fills the bands with it, so a program that
//! changes the border changes the surround — which is what the real machine
//! does.
//!
//! # What is *not* corrected
//!
//! The real machine's pixels are not square: 320 across a 4:3 screen makes
//! them about 1.2 times taller than wide. Correcting it would mean
//! independent horizontal and vertical factors, and it is a nicety rather
//! than a need. The default is square, and the crate's `README.md` says so.

use to7_core::video::{Frame, HEIGHT, WIDTH};

/// Where the picture goes and how big it is, all in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    /// The integer scaling factor, never below 1.
    pub factor: u32,
    /// Left edge of the picture within the surface.
    pub x: u32,
    /// Top edge of the picture within the surface.
    pub y: u32,
}

impl Placement {
    /// How wide the scaled picture is.
    #[must_use]
    pub const fn width(&self) -> u32 {
        WIDTH as u32 * self.factor
    }

    /// How tall the scaled picture is.
    #[must_use]
    pub const fn height(&self) -> u32 {
        HEIGHT as u32 * self.factor
    }
}

/// The largest integer factor that fits, and the offsets that centre it.
///
/// Never returns a factor below 1: a window smaller than 320 x 200 shows the
/// picture at one pixel per pixel and clips it, which is better than showing
/// nothing and far better than a fractional factor.
///
/// The offsets are computed from the *scaled* size, so a picture that is wider
/// than the surface — only possible at factor 1, in a window too small — gets
/// offset zero rather than an offset that wrapped round.
#[must_use]
pub const fn fit(surface_width: u32, surface_height: u32) -> Placement {
    let horizontal = surface_width / WIDTH as u32;
    let vertical = surface_height / HEIGHT as u32;
    let factor = if horizontal < vertical {
        horizontal
    } else {
        vertical
    };
    // `max(1)` is not `const` on a `u32` at this edition's MSRV, hence the
    // branch. The clamp itself is the point: never zero, never fractional.
    let factor = if factor == 0 { 1 } else { factor };

    let placement = Placement { factor, x: 0, y: 0 };
    Placement {
        factor,
        x: surface_width.saturating_sub(placement.width()) / 2,
        y: surface_height.saturating_sub(placement.height()) / 2,
    }
}

/// One palette index as the `0x00RR_GGBB` a software framebuffer wants.
///
/// The palette itself is `to7-core`'s, taken from MAME's `thomson_m.cpp` and
/// cited there. Nothing about the colours is decided here.
#[must_use]
pub fn colour(index: u8) -> u32 {
    let [r, g, b] = to7_core::video::palette()[index as usize & 0x0F];
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}

/// Draws a frame into a framebuffer: border everywhere, picture in the middle.
///
/// `out` is `surface_width * surface_height` pixels, row major, which is what
/// both `softbuffer` and any other software presenter hands over. Rows and
/// columns that fall outside the surface are clipped, so a window smaller than
/// the picture is a smaller view of it rather than a panic.
///
/// # Panics
///
/// If `out` is not exactly `surface_width * surface_height` long. That is a
/// mistake in the caller — the surface's own size is what says how big the
/// buffer is.
pub fn present(frame: &Frame, surface_width: u32, surface_height: u32, out: &mut [u32]) {
    let expected = surface_width as usize * surface_height as usize;
    assert_eq!(out.len(), expected, "the buffer is the surface's own size");

    out.fill(colour(frame.border()));

    let placement = fit(surface_width, surface_height);
    let factor = placement.factor as usize;

    // One source row is `factor` destination rows, and one source pixel is
    // `factor` destination pixels: nearest-neighbour is this and nothing more.
    for y in 0..HEIGHT {
        for sub in 0..factor {
            let row = placement.y as usize + y * factor + sub;
            if row >= surface_height as usize {
                return;
            }
            let start = row * surface_width as usize + placement.x as usize;
            for x in 0..WIDTH {
                let pixel = colour(frame.pixel(x, y));
                for run in 0..factor {
                    // A row that runs off the right edge would otherwise wrap
                    // into the next one; the bound is the row's own end, not
                    // the buffer's.
                    if placement.x as usize + x * factor + run >= surface_width as usize {
                        break;
                    }
                    out[start + x * factor + run] = pixel;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use to7_core::video::PAGE_LEN;

    #[test]
    fn an_exact_multiple_fits_exactly_and_is_not_offset() {
        let p = fit(WIDTH as u32 * 4, HEIGHT as u32 * 4);

        assert_eq!(
            p,
            Placement {
                factor: 4,
                x: 0,
                y: 0
            }
        );
        assert_eq!((p.width(), p.height()), (1280, 800));
    }

    /// One pixel short of the next factor is the previous factor, not a
    /// rounded-up one and not a fractional one.
    #[test]
    fn one_pixel_too_small_for_the_next_factor_stays_at_the_previous_one() {
        assert_eq!(fit(WIDTH as u32 * 5 - 1, HEIGHT as u32 * 5).factor, 4);
        assert_eq!(fit(WIDTH as u32 * 5, HEIGHT as u32 * 5 - 1).factor, 4);
    }

    /// The limiting dimension wins, whichever it is.
    #[test]
    fn the_tighter_of_the_two_dimensions_decides_the_factor() {
        // Room for 6 across, 2 down.
        assert_eq!(fit(WIDTH as u32 * 6, HEIGHT as u32 * 2).factor, 2);
        // And the other way round.
        assert_eq!(fit(WIDTH as u32 * 2, HEIGHT as u32 * 6).factor, 2);
    }

    #[test]
    fn a_window_smaller_than_the_picture_clamps_to_one() {
        assert_eq!(
            fit(1, 1),
            Placement {
                factor: 1,
                x: 0,
                y: 0
            }
        );
        assert_eq!(
            fit(319, 199),
            Placement {
                factor: 1,
                x: 0,
                y: 0
            }
        );
        assert_eq!(fit(0, 0).factor, 1);
    }

    /// The centring offsets are half the slack, and the slack is what is left
    /// after the *scaled* picture.
    #[test]
    fn the_picture_is_centred_in_what_is_left_over() {
        // 3x fits (960 x 600) inside 1000 x 700: 40 across, 100 down.
        let p = fit(1000, 700);

        assert_eq!(p.factor, 3);
        assert_eq!((p.x, p.y), (20, 50));
    }

    /// An odd amount of slack cannot be split evenly; the extra pixel goes on
    /// the right and the bottom, and neither offset is ever negative.
    #[test]
    fn an_odd_slack_leaves_the_extra_pixel_at_the_far_edge() {
        let p = fit(WIDTH as u32 + 3, HEIGHT as u32 + 5);

        assert_eq!(p.factor, 1);
        assert_eq!((p.x, p.y), (1, 2));
    }

    fn page(byte: u8) -> Vec<u8> {
        vec![byte; PAGE_LEN]
    }

    /// A frame whose top-left pixel is lit and whose border is a known colour.
    fn marked_frame(border: u8) -> Frame {
        let mut forme = page(0x00);
        forme[0] = 0x80; // the top-left pixel of the first byte
        // Foreground 12, background 10, in the nibble order `to7-core` decodes.
        Frame::from_pages(&forme, &page(0xCA), border)
    }

    #[test]
    fn the_letterbox_is_filled_with_the_machines_border_colour() {
        let frame = marked_frame(7);
        let (w, h) = (WIDTH as u32 + 4, HEIGHT as u32 + 4);
        let mut out = vec![0u32; (w * h) as usize];

        present(&frame, w, h, &mut out);

        // The corners are outside the centred picture, which starts at (2, 2).
        assert_eq!(out[0], colour(7));
        assert_eq!(out[(w - 1) as usize], colour(7));
        assert_eq!(out[out.len() - 1], colour(7));
    }

    /// The scaler is nearest-neighbour: one source pixel becomes a factor by
    /// factor block, and the block's corners all carry the same colour.
    #[test]
    fn one_source_pixel_becomes_a_square_block() {
        let frame = marked_frame(0);
        let (w, h) = (WIDTH as u32 * 3, HEIGHT as u32 * 3);
        let mut out = vec![0u32; (w * h) as usize];

        present(&frame, w, h, &mut out);

        let lit = colour(frame.pixel(0, 0));
        let unlit = colour(frame.pixel(1, 0));
        assert_ne!(lit, unlit, "the test frame must have two colours in it");

        for row in 0..3 {
            for column in 0..3 {
                assert_eq!(out[row * w as usize + column], lit, "({column}, {row})");
            }
        }
        // And the pixel next door is the next source pixel, not the same one.
        assert_eq!(out[3], unlit);
    }

    /// Every destination pixel inside the picture is the source pixel the
    /// arithmetic names — checked against an independent expression of the
    /// mapping rather than against a second copy of the loop.
    #[test]
    fn every_pixel_lands_where_the_arithmetic_says() {
        let frame = marked_frame(3);
        let (width, height) = (1000usize, 700usize); // factor 3, offset (20, 50)
        let mut out = vec![0u32; width * height];

        present(&frame, width as u32, height as u32, &mut out);

        let placed = fit(width as u32, height as u32);
        let (left, top) = (placed.x as usize, placed.y as usize);
        let factor = placed.factor as usize;
        for (index, &pixel) in out.iter().enumerate() {
            let (x, y) = (index % width, index / width);
            let inside = x >= left
                && y >= top
                && x < left + placed.width() as usize
                && y < top + placed.height() as usize;

            let expected = if inside {
                colour(frame.pixel((x - left) / factor, (y - top) / factor))
            } else {
                colour(frame.border())
            };
            assert_eq!(pixel, expected, "at ({x}, {y})");
        }
    }

    /// A window narrower and shorter than the picture shows a corner of it and
    /// does not wrap rows into one another.
    #[test]
    fn a_window_too_small_clips_instead_of_wrapping() {
        let frame = marked_frame(0);
        let (w, h) = (100u32, 50u32);
        let mut out = vec![0u32; (w * h) as usize];

        present(&frame, w, h, &mut out);

        for y in 0..h as usize {
            for x in 0..w as usize {
                assert_eq!(
                    out[y * w as usize + x],
                    colour(frame.pixel(x, y)),
                    "at ({x}, {y})"
                );
            }
        }
    }
}
