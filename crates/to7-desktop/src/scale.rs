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
//! # The light pen comes back through here
//!
//! [`fit`] takes a picture to a window; the light pen needs the journey the
//! other way — a cursor somewhere in the window, back to the pixel of the
//! picture it is over. [`Placement::frame_pixel`] undoes exactly what [`fit`]
//! did: subtract the letterbox offsets, divide by the factor.
//!
//! **Only that.** The pen's behaviour is `to7-core`'s and none of it is here:
//! this crate does not know what a pulse is, when one fires, or what the
//! counter reads. It knows about window pixels, which is the one thing
//! `to7-core` must never learn about.
//!
//! A cursor over the letterbox is over the *border*, and a cursor outside the
//! window is nowhere at all. Neither is a pixel of the picture, so both come
//! back `None` — not a clamped coordinate at the edge, which is what MAME
//! does and what would make a pen aimed at nothing pulse as though it were
//! aimed at the corner.
//!
//! # What is *not* corrected
//!
//! The real machine's pixels are not square: 320 across a 4:3 screen makes
//! them about 1.2 times taller than wide. Correcting it would mean
//! independent horizontal and vertical factors, and it is a nicety rather
//! than a need. The default is square, and the crate's `README.md` says so.

use to7_core::Point;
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
    /// Which pixel of the picture a point of the surface is over, if it is
    /// over one.
    ///
    /// The inverse of [`fit`], in the same physical pixels: subtract the
    /// letterbox, divide by the factor. `None` for a point on the border
    /// bands, outside the surface, or past the picture's right or bottom edge
    /// — all three being places a light pen sees no picture.
    ///
    /// Integer division is the whole of the mapping. At factor 4 a four-pixel
    /// square of the window is one pixel of the machine, and every point in it
    /// gives the same answer, which is what "this is where the pen is
    /// pointing" means at that magnification.
    #[must_use]
    pub const fn frame_pixel(&self, x: i32, y: i32) -> Option<Point> {
        let (dx, dy) = (x - self.x as i32, y - self.y as i32);
        if dx < 0 || dy < 0 {
            return None;
        }
        let column = dx as u32 / self.factor;
        let row = dy as u32 / self.factor;
        if column >= WIDTH as u32 || row >= HEIGHT as u32 {
            return None;
        }
        Point::new(column as u16, row as u16)
    }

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

/// How many bytes one pixel takes in the buffer this draws into.
pub const BYTES_PER_PIXEL: usize = 4;

/// The sixteen colours as the RGBA bytes a texture wants.
///
/// The colours themselves are `to7-core`'s, taken from MAME's `thomson_m.cpp`
/// and cited there. Nothing about them is decided here — this is a change of
/// units and nothing else. Alpha is opaque throughout: the TO7/70 has no
/// notion of one.
///
/// **Call it once and keep the result.** `to7_core::video::palette()`
/// *computes* the sixteen colours, a `powf` per component, rather than reading
/// a table. That is right there — keeping the arithmetic is what keeps the
/// twelve-bit entries the thing that was transcribed from MAME — and it makes
/// the function far too expensive to call per pixel. Calling it per pixel is
/// exactly what this module did at first: 24 million `powf` calls a frame, and
/// 850 ms to draw one. Hence a table built once and indexed.
#[must_use]
pub fn palette() -> [[u8; BYTES_PER_PIXEL]; 16] {
    let mut out = [[0u8; BYTES_PER_PIXEL]; 16];
    for ([r, g, b], entry) in to7_core::video::palette().into_iter().zip(out.iter_mut()) {
        *entry = [r, g, b, 0xFF];
    }
    out
}

/// One palette index as a framebuffer pixel.
///
/// A convenience for a caller that wants a single colour. Anything drawing a
/// picture wants [`palette`] instead — see the warning there.
#[must_use]
pub fn colour(index: u8) -> [u8; BYTES_PER_PIXEL] {
    palette()[index as usize & 0x0F]
}

/// Draws a frame into an RGBA framebuffer: border everywhere, picture in the
/// middle.
///
/// `out` is `surface_width * surface_height` pixels of four bytes each, row
/// major — which is what `pixels` hands over and what a texture upload wants.
/// Rows and columns that fall outside the surface are clipped, so a window
/// smaller than the picture is a smaller view of it rather than a panic.
///
/// # Panics
///
/// If `out` is not exactly `surface_width * surface_height * 4` long. That is
/// a mistake in the caller — the surface's own size is what says how big the
/// buffer is.
pub fn present(frame: &Frame, surface_width: u32, surface_height: u32, out: &mut [u8]) {
    let expected = surface_width as usize * surface_height as usize * BYTES_PER_PIXEL;
    assert_eq!(out.len(), expected, "the buffer is the surface's own size");

    let palette = palette();
    let border = palette[frame.border() as usize & 0x0F];
    for pixel in out.chunks_exact_mut(BYTES_PER_PIXEL) {
        pixel.copy_from_slice(&border);
    }

    let placement = fit(surface_width, surface_height);
    let factor = placement.factor as usize;
    let (width, height) = (surface_width as usize, surface_height as usize);
    let (left, top) = (placement.x as usize, placement.y as usize);

    // How much of a scaled row actually fits. Only ever short of the whole
    // thing in a window narrower than 320, where the factor is already 1.
    let columns = (WIDTH * factor).min(width.saturating_sub(left)) * BYTES_PER_PIXEL;
    if columns == 0 {
        return;
    }

    // One source row scaled across, built once and then copied down `factor`
    // times: nearest-neighbour vertically is repetition, and repetition of a
    // contiguous run is a memcpy. Doing it a pixel at a time instead is the
    // same picture several times slower.
    let mut row = vec![0u8; WIDTH * factor * BYTES_PER_PIXEL];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let pixel = palette[frame.pixel(x, y) as usize & 0x0F];
            let run = &mut row[x * factor * BYTES_PER_PIXEL..(x + 1) * factor * BYTES_PER_PIXEL];
            for cell in run.chunks_exact_mut(BYTES_PER_PIXEL) {
                cell.copy_from_slice(&pixel);
            }
        }
        for sub in 0..factor {
            let line = top + y * factor + sub;
            if line >= height {
                return;
            }
            let start = (line * width + left) * BYTES_PER_PIXEL;
            out[start..start + columns].copy_from_slice(&row[..columns]);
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

    /// The buffer, as pixels rather than as bytes.
    fn buffer(width: u32, height: u32) -> Vec<u8> {
        vec![0u8; width as usize * height as usize * BYTES_PER_PIXEL]
    }

    /// One pixel out of a drawn buffer.
    fn at(out: &[u8], width: u32, x: usize, y: usize) -> [u8; BYTES_PER_PIXEL] {
        let start = (y * width as usize + x) * BYTES_PER_PIXEL;
        out[start..start + BYTES_PER_PIXEL]
            .try_into()
            .expect("four bytes")
    }

    #[test]
    fn the_letterbox_is_filled_with_the_machines_border_colour() {
        let frame = marked_frame(7);
        let (w, h) = (WIDTH as u32 + 4, HEIGHT as u32 + 4);
        let mut out = buffer(w, h);

        present(&frame, w, h, &mut out);

        // The corners are outside the centred picture, which starts at (2, 2).
        assert_eq!(at(&out, w, 0, 0), colour(7));
        assert_eq!(at(&out, w, w as usize - 1, 0), colour(7));
        assert_eq!(at(&out, w, w as usize - 1, h as usize - 1), colour(7));
    }

    /// The scaler is nearest-neighbour: one source pixel becomes a factor by
    /// factor block, and every cell of the block carries the same colour.
    #[test]
    fn one_source_pixel_becomes_a_square_block() {
        let frame = marked_frame(0);
        let (w, h) = (WIDTH as u32 * 3, HEIGHT as u32 * 3);
        let mut out = buffer(w, h);

        present(&frame, w, h, &mut out);

        let lit = colour(frame.pixel(0, 0));
        let unlit = colour(frame.pixel(1, 0));
        assert_ne!(lit, unlit, "the test frame must have two colours in it");

        for row in 0..3 {
            for column in 0..3 {
                assert_eq!(at(&out, w, column, row), lit, "({column}, {row})");
            }
        }
        // And the pixel next door is the next source pixel, not the same one.
        assert_eq!(at(&out, w, 3, 0), unlit);
    }

    /// Every destination pixel is the source pixel the arithmetic names —
    /// checked against an independent expression of the mapping rather than
    /// against a second copy of the loop.
    #[test]
    fn every_pixel_lands_where_the_arithmetic_says() {
        let frame = marked_frame(3);
        let (width, height) = (1000u32, 700u32); // factor 3, offset (20, 50)
        let mut out = buffer(width, height);

        present(&frame, width, height, &mut out);

        let colours = palette();
        let placed = fit(width, height);
        let (left, top) = (placed.x as usize, placed.y as usize);
        let factor = placed.factor as usize;
        for y in 0..height as usize {
            for x in 0..width as usize {
                let inside = x >= left
                    && y >= top
                    && x < left + placed.width() as usize
                    && y < top + placed.height() as usize;

                let expected = if inside {
                    colours[frame.pixel((x - left) / factor, (y - top) / factor) as usize]
                } else {
                    colours[frame.border() as usize]
                };
                assert_eq!(at(&out, width, x, y), expected, "at ({x}, {y})");
            }
        }
    }

    /// A window narrower and shorter than the picture shows a corner of it and
    /// does not wrap rows into one another.
    #[test]
    fn a_window_too_small_clips_instead_of_wrapping() {
        let frame = marked_frame(0);
        let (w, h) = (100u32, 50u32);
        let mut out = buffer(w, h);

        present(&frame, w, h, &mut out);

        for y in 0..h as usize {
            for x in 0..w as usize {
                assert_eq!(
                    at(&out, w, x, y),
                    colour(frame.pixel(x, y)),
                    "at ({x}, {y})"
                );
            }
        }
    }

    /// Alpha is opaque on every colour: a texture sampled with a zero alpha is
    /// an invisible picture, and nothing about the TO7/70 is transparent.
    #[test]
    fn every_colour_is_opaque() {
        for colour in palette() {
            assert_eq!(colour[3], 0xFF);
        }
    }
}

#[cfg(test)]
mod pen_tests {
    use super::*;

    /// Every point of the surface, at a factor and a letterbox that exercise
    /// both: the picture's pixels come back exactly once each, in a square of
    /// `factor` by `factor` window pixels, and everything else is `None`.
    ///
    /// A sweep rather than a handful of samples, because what would be wrong
    /// here is an edge — one pixel of overhang at the right of the picture, or
    /// a letterbox band counted as picture.
    #[test]
    fn the_surface_maps_back_onto_the_picture_and_onto_nothing_else() {
        // 3x the picture in a surface with room for 3 across and 4 down, so
        // the factor is 3 and there is a vertical letterbox.
        let (surface_width, surface_height) = (WIDTH as u32 * 3, HEIGHT as u32 * 4);
        let placement = fit(surface_width, surface_height);
        assert_eq!(placement.factor, 3);
        assert_eq!((placement.x, placement.y), (0, HEIGHT as u32 / 2));

        let mut hits = vec![0u32; WIDTH * HEIGHT];
        for y in 0..surface_height as i32 {
            for x in 0..surface_width as i32 {
                if let Some(point) = placement.frame_pixel(x, y) {
                    hits[usize::from(point.y()) * WIDTH + usize::from(point.x())] += 1;
                } else {
                    let inside =
                        (y as u32) >= placement.y && (y as u32) < placement.y + placement.height();
                    assert!(
                        !inside,
                        "({x}, {y}) is on the picture and mapped to nothing"
                    );
                }
            }
        }
        assert!(
            hits.iter().all(|&n| n == 9),
            "every pixel of the picture is a 3 by 3 square of the window"
        );
    }

    /// Outside the surface entirely, which is where the cursor goes when it
    /// leaves the window.
    #[test]
    fn a_point_outside_the_picture_is_nowhere() {
        let placement = fit(WIDTH as u32 * 2 + 20, HEIGHT as u32 * 2 + 40);
        assert_eq!(placement.factor, 2);
        assert_eq!((placement.x, placement.y), (10, 20));

        assert!(
            placement.frame_pixel(-1, 100).is_none(),
            "left of the surface"
        );
        assert!(placement.frame_pixel(100, -1).is_none(), "above it");
        assert!(placement.frame_pixel(9, 100).is_none(), "on the left band");
        assert!(placement.frame_pixel(100, 19).is_none(), "on the top band");
        assert!(placement.frame_pixel(10, 20).is_some(), "the first pixel");
        assert!(
            placement.frame_pixel(10 + WIDTH as i32 * 2, 20).is_none(),
            "one pixel past the right edge"
        );
        assert!(
            placement.frame_pixel(10, 20 + HEIGHT as i32 * 2).is_none(),
            "and one line past the bottom"
        );
    }

    /// The corners, named, because an off-by-one at either is the failure this
    /// whole transform can have.
    #[test]
    fn the_corners_of_the_picture_are_where_the_letterbox_says() {
        let placement = fit(1281, 801);
        assert_eq!(placement.factor, 4);

        assert_eq!(
            placement.frame_pixel(placement.x as i32, placement.y as i32),
            Point::new(0, 0)
        );
        assert_eq!(
            placement.frame_pixel(
                (placement.x + placement.width() - 1) as i32,
                (placement.y + placement.height() - 1) as i32,
            ),
            Point::new(WIDTH as u16 - 1, HEIGHT as u16 - 1)
        );
    }
}
