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

#[cfg(test)]
mod tests {
    use super::*;
    use to7_core::video::gpl;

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
}
