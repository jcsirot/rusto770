//! A picture, brought down to what a TO7/70 can show, on a tape that draws
//! it.
//!
//! Three steps, each losing something the next one cannot get back:
//! [`fitted`] crops and scales the picture to 320 x 200,
//! [`encode_picture`] turns those pixels into the two video pages — dithering
//! as it goes, because the two are the same decision — and [`tape`] wraps
//! them with a loader in the `.k7` that `LOADM"NAME",,R` reads.
//!
//! # Eight pixels, two colours
//!
//! The machine's constraint is not the palette — sixteen colours would be
//! generous — but that **eight pixels across share one byte of each page**,
//! and that byte holds two colours between them: a *forme* bit per pixel
//! says which of the two it takes. [`to7_core::video::gpl`] is the encoding,
//! read out of MAME, and [`couleur_byte`] is its inverse.
//!
//! So the picture is encoded a group of eight at a time, and each group is
//! its own little problem: which two of the sixteen colours, and which
//! pixels take which. Sixteen colours make 256 pairs, few enough to try them
//! all — an exhaustive search has no heuristic to tune and cannot be subtly
//! wrong, which a cleverer one would be.
//!
//! On its own that mechanism is idle on an even area of colour, whose eight
//! pixels are alike and land on one entry. Diffusing each pixel's error over
//! its neighbours is what wakes it up — a colour the palette does not have
//! is then carried by two that it does — and that diffusion belongs inside
//! [`encode_picture`], after the pair is chosen, so that what is spread is
//! the error the machine will really make.
//!
//! # The loader, and why there is one
//!
//! The two pages live at the same address: the window at `$4000` shows the
//! *forme* page or the *couleur* one, and bit 0 of the MC6846's port says
//! which. A tape cannot fill both by itself, because nothing runs between
//! one of its segments and the next to turn the page over. Hence the loader
//! [`tape`] puts ahead of the pages: a few instructions that copy each page
//! into the window in turn and then loop for ever, since returning to BASIC
//! would mean `OK` printed across the picture.
//!
//! Where it loads is the one number here that was measured rather than
//! reasoned out. See [`LOAD`].

use image::RgbImage;
use to7_core::video::{HEIGHT, SCANNED_PER_PAGE, WIDTH};

/// Where the loader and the two pages go.
///
/// Above `$65FB`, the highest byte BASIC and the ROM were seen to use for
/// themselves while `LOADM` runs: a loader below that is overwritten while
/// it is being read in. Measured by filling RAM with a marker and loading a
/// tape over it.
pub const LOAD: u16 = 0x6800;

/// $65FB is the highest byte BASIC and the ROM were seen to use for
/// themselves during a `LOADM`; a loader below it is overwritten while it
/// arrives, a few bytes at a time, and runs into whatever is left.
const _: () = assert!(LOAD > 0x65FB);

/// Where each page waits before the loader copies it to the video window.
const FORME: u16 = LOAD + 0x100;
const COULEUR: u16 = FORME + SCANNED_PER_PAGE as u16;

/// The couleur byte that makes a group show `foreground` on set bits and
/// `background` on clear ones.
#[must_use]
pub const fn couleur_byte(foreground: u8, background: u8) -> u8 {
    (((foreground ^ 8) & 0xF) << 3) | ((background ^ 8) & 7) | (((background & 8) ^ 8) << 4)
}

/// How far apart two colours are: the squared distance between them in RGB.
const fn distance(a: [u8; 3], b: [u8; 3]) -> u32 {
    ((a[0] as i32 - b[0] as i32).pow(2)
        + (a[1] as i32 - b[1] as i32).pow(2)
        + (a[2] as i32 - b[2] as i32).pow(2)) as u32
}

/// The forme and couleur bytes that come closest to eight pixels.
#[must_use]
pub fn encode_group(pixels: &[[u8; 3]; 8]) -> (u8, u8) {
    let palette: [[u8; 3]; 16] = to7_core::video::palette();
    let mut best: (u32, u8, u8) = (u32::MAX, 0, 0);

    for foreground in 0..16 {
        for background in 0..16 {
            let mut error = 0;
            let mut forme = 0;
            for (i, &pixel) in pixels.iter().enumerate() {
                let df: u32 = distance(pixel, palette[foreground]);
                let db: u32 = distance(pixel, palette[background]);
                if df < db {
                    forme |= 0x80 >> i;
                    error += df;
                } else {
                    error += db;
                }
            }
            if error < best.0 {
                best = (
                    error,
                    forme,
                    couleur_byte(foreground as u8, background as u8),
                );
            }
        }
    }

    (best.1, best.2)
}

/// A colour carrying its share of the error, back in bytes.
///
/// The error is signed and can take a channel past either end, which a byte
/// cannot hold; clamping is what the screen does anyway, since it has
/// nothing brighter than white to show.
fn to_bytes(colour: [f32; 3]) -> [u8; 3] {
    [
        colour[0].clamp(0.0, 255.0) as u8,
        colour[1].clamp(0.0, 255.0) as u8,
        colour[2].clamp(0.0, 255.0) as u8,
    ]
}

/// How far `colour` is from a palette entry, squared, keeping the fractions
/// a diffused error leaves behind.
fn far_from(colour: [f32; 3], entry: [u8; 3]) -> f32 {
    let d = [
        colour[0] - f32::from(entry[0]),
        colour[1] - f32::from(entry[1]),
        colour[2] - f32::from(entry[2]),
    ];
    d[0].mul_add(d[0], d[1].mul_add(d[1], d[2] * d[2]))
}

/// The two video pages a picture becomes.
#[derive(Debug)]
pub struct Pages {
    pub forme: Vec<u8>,
    pub couleur: Vec<u8>,
}

/// The pages that come closest to a 320 x 200 picture, given line by line
/// from the top.
///
/// # Two colours, and the error that will not fit between them
///
/// A group of eight gets the pair of palette colours that suits it best —
/// [`encode_group`] tries all 256 — and each of its pixels then takes the
/// nearer of the two. What that costs is not thrown away: the difference
/// between the colour a pixel wanted and the one it got is handed on to the
/// pixels after it, by Floyd and Steinberg's fractions — 7/16 to the right,
/// then 3/16, 5/16 and 1/16 on the line below. The picture is walked in
/// reading order, so those four are exactly the ones still to be decided,
/// and the fractions that would fall off an edge are dropped.
///
/// **The diffusion has to happen here, inside the group**, and that is the
/// whole point. Dithering the picture first and encoding it afterwards
/// produces groups of three, four, five colours — on one test picture, 6812
/// groups out of 8000 — and the encoder then has to throw most of that away,
/// which shows as a grain the screen never asked for. Diffusing the error
/// *after* the pair is chosen means the error being spread is the one the
/// machine will really make.
///
/// What this buys: an area of a colour the palette does not have, which used
/// to come out flatly as the nearest entry, is carried by two entries the
/// eye averages back to it. It costs the sharpness of a dither, which is the
/// usual bargain.
///
/// # Panics
///
/// If `pixels` is not a 320 x 200 picture.
#[must_use]
pub fn encode_picture(pixels: &[[u8; 3]]) -> Pages {
    assert_eq!(
        pixels.len(),
        WIDTH * HEIGHT,
        "a picture is {WIDTH}x{HEIGHT}"
    );
    let palette = to7_core::video::palette();
    let mut wanted: Vec<[f32; 3]> = pixels
        .iter()
        .map(|p| [f32::from(p[0]), f32::from(p[1]), f32::from(p[2])])
        .collect();
    let mut forme = Vec::with_capacity(SCANNED_PER_PAGE);
    let mut couleur = Vec::with_capacity(SCANNED_PER_PAGE);

    for group in 0..SCANNED_PER_PAGE {
        let first = group * 8;
        // The pair is chosen from the eight colours as they stand, error
        // included, by the same exhaustive search as an undithered picture.
        let rounded: [[u8; 3]; 8] = std::array::from_fn(|i| to_bytes(wanted[first + i]));
        let (_, byte) = encode_group(&rounded);
        // What that byte shows, which is the pair, read back through the
        // machine's own encoding rather than kept alongside it.
        let foreground = palette[usize::from(to7_core::video::gpl(0xFF, byte)[0])];
        let background = palette[usize::from(to7_core::video::gpl(0x00, byte)[0])];

        let mut bits = 0u8;
        for i in 0..8 {
            let at = first + i;
            let colour = wanted[at];
            let chosen = if far_from(colour, foreground) < far_from(colour, background) {
                bits |= 0x80 >> i;
                foreground
            } else {
                background
            };
            let error = [
                colour[0] - f32::from(chosen[0]),
                colour[1] - f32::from(chosen[1]),
                colour[2] - f32::from(chosen[2]),
            ];

            let (x, y) = (at % WIDTH, at / WIDTH);
            let mut spread = |x: usize, y: usize, share: f32| {
                let pixel = &mut wanted[y * WIDTH + x];
                for (channel, error) in pixel.iter_mut().zip(error) {
                    *channel += error * share;
                }
            };
            if x + 1 < WIDTH {
                spread(x + 1, y, 7.0 / 16.0);
            }
            if y + 1 < HEIGHT {
                if x > 0 {
                    spread(x - 1, y + 1, 3.0 / 16.0);
                }
                spread(x, y + 1, 5.0 / 16.0);
                if x + 1 < WIDTH {
                    spread(x + 1, y + 1, 1.0 / 16.0);
                }
            }
        }

        forme.push(bits);
        couleur.push(byte);
    }

    Pages { forme, couleur }
}

/// The 320 x 200 pixels of `source`, cropped from the middle to the screen's
/// shape and scaled to it.
///
/// The screen is filled rather than fitted: what does not share its shape is
/// cut off at the sides or at the top and bottom, whichever the picture has
/// too much of, and nothing is stretched. The two are the same choice made
/// twice — a picture the machine cannot show whole is better shown truthfully
/// than distorted — and the cut is centred because a photograph's subject
/// usually is.
///
/// The screen's shape here is 320 by 200 *square* pixels, which is what
/// `to7-desktop` draws. A television of the period would have spread the same
/// picture over a 4:3 tube and made it a little tall. That is the machine's
/// doing, not this crate's, and the frontend is the one place where it could
/// be answered.
#[must_use]
pub fn fitted(source: &RgbImage) -> Vec<[u8; 3]> {
    // In 64 bits, and by cross-multiplying rather than dividing, so that the
    // comparison is exact whatever the picture's size.
    let (width, height) = (u64::from(source.width()), u64::from(source.height()));
    let (keep_width, keep_height) = if width * HEIGHT as u64 > height * WIDTH as u64 {
        (height * WIDTH as u64 / HEIGHT as u64, height)
    } else {
        (width, width * HEIGHT as u64 / WIDTH as u64)
    };
    // A picture small or narrow enough for the division to land on zero still
    // has a pixel to scale up.
    let keep_width = keep_width.max(1) as u32;
    let keep_height = keep_height.max(1) as u32;

    let cropped = image::imageops::crop_imm(
        source,
        (source.width() - keep_width) / 2,
        (source.height() - keep_height) / 2,
        keep_width,
        keep_height,
    )
    .to_image();
    // Lanczos3 rather than a cheaper filter: this runs once on one picture,
    // and everything downstream of it — sixteen colours, two per eight
    // pixels — loses quite enough on its own.
    let scaled = image::imageops::resize(
        &cropped,
        WIDTH as u32,
        HEIGHT as u32,
        image::imageops::FilterType::Lanczos3,
    );

    scaled.pixels().map(|pixel| pixel.0).collect()
}

/// The 6809 loader: it picks each video page in turn and copies a page of
/// bytes into the window at `$4000`, then loops for ever so that BASIC never
/// prints over the picture.
///
/// A copy is needed because the two pages are never both reachable: the
/// window at `$4000` shows one or the other, and bit 0 of the MC6846's port
/// says which. So a tape cannot land its two pages on the screen by itself —
/// nothing runs between one segment and the next to turn the page over.
///
/// The addresses come from the constants above rather than from the text, so
/// that moving [`LOAD`] moves the `org`, the two sources and the tape's own
/// header together. Assembling here rather than keeping the bytes means the
/// instructions stay readable, which is the same argument
/// `m6809`'s tests make about hex.
///
/// # Panics
///
/// If the source does not assemble, which would be a bug in this file rather
/// than anything the caller did.
fn loader() -> Vec<u8> {
    let source = format!(
        "
        org   ${LOAD:04X}
        lda   $E7C3       ; the port drives more than the page: read, change,
        ora   #$01        ; and write back, or the border colour goes with it
        sta   $E7C3       ; bit 0 set: the page at offset zero, the forme one
        ldx   #${FORME:04X}
        bsr   copy

        lda   $E7C3
        anda  #$FE        ; bit 0 clear: the couleur page
        sta   $E7C3
        ldx   #${COULEUR:04X}
        bsr   copy

stop:   bra   stop        ; the screen is ours: BASIC would print OK over it

copy:   ldu   #$4000      ; the window, wherever the page bit left it
        ldy   #{SCANNED_PER_PAGE}    ; what the screen reads of a page
loop:   lda   ,x+
        sta   ,u+
        leay  -1,y        ; LEAY sets Z, so this counts the loop down
        bne   loop
        rts"
    );
    asm6809::assemble(&source)
        .expect("the loader assembles")
        .bytes()
        .to_vec()
}

/// The `.k7` that shows `pages` when `LOADM"NAME",,R` reads it.
///
/// One segment holds the lot: the loader, zeros up to where it expects the
/// first page, and the two pages one after the other, in the order it reads
/// them. `SAVEM` writes a single segment and so does this. `LOADM` reads
/// several — a commercial tape was seen to load nine, see `docs/cassette.md` —
/// but one is all a picture needs.
///
/// # Panics
///
/// If the loader does not fit before the first page, or if a page is not the
/// [`SCANNED_PER_PAGE`] bytes the loader
/// copies: both would put a picture on
/// tape that draws something else.
#[must_use]
pub fn tape(name: &str, pages: &Pages) -> Vec<u8> {
    assert_eq!(pages.forme.len(), SCANNED_PER_PAGE, "the forme page");
    assert_eq!(pages.couleur.len(), SCANNED_PER_PAGE, "the couleur page");

    let mut segment = loader();
    let gap = usize::from(FORME - LOAD);
    assert!(
        segment.len() <= gap,
        "the loader takes {} bytes, more than the {gap} before the first page",
        segment.len()
    );

    segment.resize(gap, 0x00);
    segment.extend(&pages.forme);
    segment.extend(&pages.couleur);

    to7_files::binary::save(name, LOAD, &segment, LOAD)
}

#[cfg(test)]
mod tests {
    use super::*;
    use to7_core::video::{Frame, HEIGHT, SCANNED_PER_PAGE, WIDTH, gpl};

    #[test]
    fn every_colour_pair_round_trips_through_gpl() {
        for foreground in 0..16 {
            for background in 0..16 {
                let couleur = couleur_byte(foreground, background);

                assert_eq!(
                    gpl(0xFF, couleur),
                    [foreground; 8],
                    "set bits of {couleur:#010b} should show {foreground}"
                );
                assert_eq!(
                    gpl(0x00, couleur),
                    [background; 8],
                    "clear bits of {couleur:#010b} should show {background}"
                );
            }
        }
    }

    #[test]
    fn a_colour_is_at_no_distance_from_itself() {
        for colour in to7_core::video::palette() {
            assert_eq!(distance(colour, colour), 0, "{colour:?}");
        }
    }

    #[test]
    fn distance_does_not_depend_on_the_order() {
        let palette = to7_core::video::palette();
        for a in palette {
            for b in palette {
                assert_eq!(distance(a, b), distance(b, a), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn black_and_white_are_as_far_apart_as_colours_get_without_overflowing() {
        assert_eq!(distance([0, 0, 0], [255, 255, 255]), 3 * 255 * 255);
        assert_eq!(distance([255, 255, 255], [0, 0, 0]), 3 * 255 * 255);
    }

    #[test]
    fn each_component_counts_as_its_difference_squared() {
        for a in 0..=255_u8 {
            for b in 0..=255_u8 {
                let expected = (i64::from(a) - i64::from(b)).pow(2);
                let expected = u32::try_from(expected).unwrap();

                assert_eq!(distance([a, 0, 0], [b, 0, 0]), expected, "red {a} vs {b}");
                assert_eq!(distance([0, a, 0], [0, b, 0]), expected, "green {a} vs {b}");
                assert_eq!(distance([0, 0, a], [0, 0, b]), expected, "blue {a} vs {b}");
            }
        }
    }

    /// What the screen shows for a forme and a couleur byte, in RGB.
    fn shown(forme: u8, couleur: u8) -> [[u8; 3]; 8] {
        let palette = to7_core::video::palette();
        gpl(forme, couleur).map(|index| palette[usize::from(index)])
    }

    #[test]
    fn a_group_the_screen_can_show_is_found_exactly() {
        let palette = to7_core::video::palette();
        let patterns = [
            0b1000_0000,
            0b0000_0001,
            0b1010_0110,
            0b1111_0000,
            0b0011_1110,
        ];

        for foreground in 0..16 {
            for background in 0..16 {
                for pattern in patterns {
                    let pixels: [[u8; 3]; 8] = std::array::from_fn(|i| {
                        if pattern & (0x80 >> i) != 0 {
                            palette[foreground]
                        } else {
                            palette[background]
                        }
                    });

                    let (forme, couleur) = encode_group(&pixels);

                    assert_eq!(
                        shown(forme, couleur),
                        pixels,
                        "{foreground} on {background}, pattern {pattern:#010b}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_colour_off_the_palette_becomes_the_nearest_one() {
        let almost_red = [240, 10, 20];
        let (forme, couleur) = encode_group(&[almost_red; 8]);

        let red = to7_core::video::palette()[1];
        assert_eq!(shown(forme, couleur), [red; 8]);
    }

    #[test]
    fn the_leftmost_pixel_is_the_high_bit_of_the_forme() {
        let palette = to7_core::video::palette();
        let (black, white) = (palette[0], palette[7]);
        let pixels = [white, black, black, black, black, black, black, black];

        let (forme, couleur) = encode_group(&pixels);

        assert_eq!(shown(forme, couleur), pixels);
        assert!(
            forme == 0b1000_0000 || forme == 0b0111_1111,
            "only the leftmost pixel differs, so bit 7 is alone: {forme:#010b}"
        );
    }

    /// What the screen shows for two pages, in RGB, line by line from the top.
    fn shown_picture(pages: &Pages) -> Vec<[u8; 3]> {
        let palette = to7_core::video::palette();
        Frame::from_pages(&pages.forme, &pages.couleur, 0)
            .pixels()
            .iter()
            .map(|&index| palette[usize::from(index)])
            .collect()
    }

    /// A picture the screen can show exactly, whose groups change from one
    /// to the next, so that a group put in the wrong place shows.
    fn showable_picture() -> Vec<[u8; 3]> {
        let palette = to7_core::video::palette();
        let mut pixels = Vec::with_capacity(WIDTH * HEIGHT);
        for group in 0..SCANNED_PER_PAGE {
            let foreground = palette[group % 16];
            let background = palette[(group / 7) % 16];
            let pattern = (group * 37) as u8;
            for i in 0..8 {
                if pattern & (0x80 >> i) != 0 {
                    pixels.push(foreground);
                } else {
                    pixels.push(background);
                }
            }
        }
        pixels
    }

    #[test]
    fn both_pages_are_as_long_as_the_screen_reads() {
        let pages = encode_picture(&showable_picture());

        assert_eq!(pages.forme.len(), SCANNED_PER_PAGE);
        assert_eq!(pages.couleur.len(), SCANNED_PER_PAGE);
    }

    #[test]
    fn a_picture_the_screen_can_show_is_found_exactly() {
        let pixels = showable_picture();
        let pages = encode_picture(&pixels);

        let shown = shown_picture(&pages);
        for (i, (got, wanted)) in shown.iter().zip(&pixels).enumerate() {
            assert_eq!(got, wanted, "pixel ({}, {})", i % WIDTH, i / WIDTH);
        }
    }

    #[test]
    fn the_first_byte_is_the_top_left_group_and_the_last_the_bottom_right() {
        let palette = to7_core::video::palette();
        let (black, white) = (palette[0], palette[7]);

        let mut pixels = vec![black; WIDTH * HEIGHT];
        pixels[0] = white;
        let pages = encode_picture(&pixels);
        assert_ne!(
            (pages.forme[0], pages.couleur[0]),
            (pages.forme[1], pages.couleur[1]),
            "a white top left pixel changes the first byte"
        );

        let mut pixels = vec![black; WIDTH * HEIGHT];
        pixels[WIDTH * HEIGHT - 1] = white;
        let pages = encode_picture(&pixels);
        let last = SCANNED_PER_PAGE - 1;
        assert_ne!(
            (pages.forme[last], pages.couleur[last]),
            (pages.forme[last - 1], pages.couleur[last - 1]),
            "a white bottom right pixel changes the last byte"
        );
    }

    #[test]
    #[should_panic(expected = "320x200")]
    fn a_picture_of_the_wrong_size_is_refused() {
        let pixels = vec![[0, 0, 0]; 320 * 199];
        let _ = encode_picture(&pixels);
    }

    /// A picture of one colour, `w` by `h`, with `bands` painted over it.
    fn painted(
        w: u32,
        h: u32,
        ground: [u8; 3],
        bands: &[(u32, u32, u32, u32, [u8; 3])],
    ) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| {
            for &(bx, by, bw, bh, colour) in bands {
                if x >= bx && x < bx + bw && y >= by && y < by + bh {
                    return image::Rgb(colour);
                }
            }
            image::Rgb(ground)
        })
    }

    const RED: [u8; 3] = [255, 0, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const WHITE: [u8; 3] = [255, 255, 255];

    #[test]
    fn a_picture_already_the_right_size_comes_back_pixel_for_pixel() {
        let source = RgbImage::from_fn(WIDTH as u32, HEIGHT as u32, |x, y| {
            image::Rgb([x as u8, y as u8, (x ^ y) as u8])
        });

        let fitted = fitted(&source);

        assert_eq!(fitted.len(), WIDTH * HEIGHT);
        for (i, pixel) in fitted.iter().enumerate() {
            let (x, y) = (i % WIDTH, i / WIDTH);
            assert_eq!(*pixel, source.get_pixel(x as u32, y as u32).0, "({x}, {y})");
        }
    }

    #[test]
    fn a_tall_picture_keeps_its_middle_and_loses_the_top_and_bottom() {
        // 400 x 400: the screen's shape needs 250 lines, so 75 go at each end.
        let source = painted(
            400,
            400,
            WHITE,
            &[(0, 0, 400, 55, RED), (0, 345, 400, 55, BLUE)],
        );

        let fitted = fitted(&source);

        assert!(!fitted.contains(&RED), "the top band is cropped away");
        assert!(!fitted.contains(&BLUE), "the bottom band is cropped away");
    }

    #[test]
    fn a_wide_picture_keeps_its_middle_and_loses_the_sides() {
        // 1000 x 200: the screen's shape needs 320 columns, so 340 go at each side.
        let source = painted(
            1000,
            200,
            WHITE,
            &[(0, 0, 320, 200, RED), (680, 0, 320, 200, BLUE)],
        );

        let fitted = fitted(&source);

        assert!(!fitted.contains(&RED), "the left band is cropped away");
        assert!(!fitted.contains(&BLUE), "the right band is cropped away");
    }

    #[test]
    fn what_is_kept_stays_where_it_was() {
        // A red square in the middle quarter of a square picture is in the
        // middle of the screen, and the corners are not red.
        let source = painted(400, 400, WHITE, &[(150, 150, 100, 100, RED)]);

        let fitted = fitted(&source);
        let at = |x: usize, y: usize| fitted[y * WIDTH + x];

        assert_eq!(at(WIDTH / 2, HEIGHT / 2), RED, "the middle");
        assert_eq!(at(4, 4), WHITE, "the top left corner");
        assert_eq!(at(WIDTH - 5, HEIGHT - 5), WHITE, "the bottom right corner");
    }

    #[test]
    fn a_picture_smaller_than_the_screen_is_blown_up_to_it() {
        let source = painted(16, 10, WHITE, &[]);

        assert_eq!(fitted(&source).len(), WIDTH * HEIGHT);
    }

    #[test]
    fn an_even_colour_on_the_palette_is_shown_flat() {
        // Nothing to diffuse, so nothing should speckle: a colour the screen
        // has comes out whole, and the dithering must not invent grain.
        let green = to7_core::video::palette()[10];
        let pages = encode_picture(&vec![green; WIDTH * HEIGHT]);

        assert!(
            shown_picture(&pages).iter().all(|&pixel| pixel == green),
            "a palette colour came back mixed with something"
        );
    }

    #[test]
    fn an_even_colour_off_the_palette_is_carried_by_the_ones_around_it() {
        // Halfway between black and gray, which the palette has no entry for.
        let target = [97_u8, 97, 97];
        let shown = shown_picture(&encode_picture(&vec![target; WIDTH * HEIGHT]));

        let mut colours = shown.clone();
        colours.sort_unstable();
        colours.dedup();
        assert!(
            colours.len() >= 2,
            "a colour off the palette needs at least two to stand in for it: {colours:?}"
        );

        // Compared as totals, so that the pixel count stays an integer.
        for channel in 0..3 {
            let total: u32 = shown.iter().map(|pixel| u32::from(pixel[channel])).sum();
            let wanted = u32::from(target[channel]) * shown.len() as u32;
            assert!(
                total.abs_diff(wanted) < 6 * shown.len() as u32,
                "channel {channel} totals {total}, not {wanted}"
            );
        }
    }

    #[test]
    fn a_group_never_shows_more_than_the_two_colours_it_can() {
        // The reason the diffusion lives inside the encoder: dithering the
        // picture first leaves groups of three and more, which the screen
        // cannot show and the encoder has to throw away.
        let shown = shown_picture(&encode_picture(&showable_picture()));

        for (group, eight) in shown.chunks_exact(8).enumerate() {
            let mut colours = eight.to_vec();
            colours.sort_unstable();
            colours.dedup();
            assert!(colours.len() <= 2, "group {group} shows {colours:?}");
        }
    }
}
