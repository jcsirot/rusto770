//! The memory map as a table, for anything that has to *talk* about an
//! address.
//!
//! [`machine`][crate::machine] decodes addresses; this names them. The boot
//! comparator's divergence report is the caller that matters: knowing that the
//! byte which came back wrong was read from `$414C` is useful, and knowing
//! that `$414C` is the video window is the answer.
//!
//! The table is checked against the decoder rather than trusted to agree with
//! it by inspection — see the tests.

use core::fmt;

/// What answers in a region, in a form a test can act on.
///
/// The [`Region::name`] is for people and this is for the checks: each kind
/// promises a behaviour — a ROM keeps no write, RAM keeps every one, nothing
/// reads zero — that the machine's decoder can be held to address by address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The cartridge slot's window: the image when one is plugged in, the
    /// filler when none is, and never a write.
    Cartridge,
    /// One of the two 8 KB video pages, whichever the MC6846's bit 0 selects.
    VideoRam,
    /// RAM that neither the video page nor the RAM bank ever moves.
    BaseRam,
    /// RAM seen through one of six banks, chosen through the system PIA.
    BankedRam,
    /// Nothing answers: a read is zero and a write goes nowhere.
    Nothing,
    /// The registers of one of the machine's chips.
    Chip(Chip),
    /// One of the two ROMs: it reads its image and keeps no write.
    Rom(Rom),
}

/// Which ROM a [`Kind::Rom`] region shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rom {
    /// The monitor, at the top of the map with the vectors.
    Monitor,
    /// The MC6846's own ROM. Not the chip, whose registers are
    /// [`Chip::Mc6846`]: the same part, two regions.
    Mc6846,
}

/// Whose registers a [`Kind::Chip`] region holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chip {
    /// The MC6846's port, timer and status. Its ROM is [`Rom::Mc6846`].
    Mc6846,
    /// The PIA on `FIRQ`: keyboard, cassette and the RAM bank.
    SystemPia,
    /// The PIA on `IRQ`: joysticks and sound.
    GamePia,
    /// The video gate array: the beam's position, or the light pen's.
    GateArray,
}

/// One region of the map, and what lives there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    /// What answers there, as the checks read it.
    pub kind: Kind,
    pub start: u16,
    pub end: u16,
    /// A noun phrase, so it reads inside a sentence.
    pub name: &'static str,
}

impl fmt::Display for Region {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (${:04X}-${:04X})", self.name, self.start, self.end)
    }
}

/// Every address, in order, with no gap and no overlap.
pub const REGIONS: [Region; 13] = [
    Region {
        kind: Kind::Cartridge,
        start: 0x0000,
        end: 0x3FFF,
        name: "the cartridge window, four banks, $39 with nothing plugged in",
    },
    Region {
        kind: Kind::VideoRam,
        start: 0x4000,
        end: 0x5FFF,
        name: "the video window, one of two 8 KB pages chosen by the MC6846's bit 0",
    },
    Region {
        kind: Kind::BaseRam,
        start: 0x6000,
        end: 0x9FFF,
        name: "base RAM, never banked",
    },
    Region {
        kind: Kind::BankedRam,
        start: 0xA000,
        end: 0xDFFF,
        name: "banked RAM, six banks chosen through the system PIA",
    },
    Region {
        kind: Kind::Nothing,
        start: 0xE000,
        end: 0xE7BF,
        name: "the extension ROM, nothing plugged in",
    },
    Region {
        kind: Kind::Chip(Chip::Mc6846),
        start: 0xE7C0,
        end: 0xE7C7,
        name: "the MC6846: its port, its timer and its status",
    },
    Region {
        kind: Kind::Chip(Chip::SystemPia),
        start: 0xE7C8,
        end: 0xE7CB,
        name: "the system PIA: keyboard, cassette, RAM bank",
    },
    Region {
        kind: Kind::Chip(Chip::GamePia),
        start: 0xE7CC,
        end: 0xE7CF,
        name: "the game PIA: joysticks and sound",
    },
    Region {
        kind: Kind::Nothing,
        start: 0xE7D0,
        end: 0xE7E3,
        name: "the extension's I/O, nothing plugged in",
    },
    Region {
        kind: Kind::Chip(Chip::GateArray),
        start: 0xE7E4,
        end: 0xE7E7,
        name: "the video gate array",
    },
    Region {
        kind: Kind::Nothing,
        start: 0xE7E8,
        end: 0xE7FF,
        name: "unmapped I/O",
    },
    Region {
        kind: Kind::Rom(Rom::Mc6846),
        start: 0xE800,
        end: 0xEFFF,
        name: "the MC6846's own ROM",
    },
    Region {
        kind: Kind::Rom(Rom::Monitor),
        start: 0xF000,
        end: 0xFFFF,
        name: "the monitor ROM",
    },
];

/// Which region `addr` falls in. Every address falls in exactly one.
#[must_use]
pub fn region_of(addr: u16) -> &'static Region {
    REGIONS
        .iter()
        .find(|r| (r.start..=r.end).contains(&addr))
        .expect("the table covers the whole address space")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exhaustive, because a table with a hole in it would only show up as a
    /// panic in a divergence report, which is the worst moment for one.
    #[test]
    fn every_address_belongs_to_exactly_one_region() {
        for addr in 0..=u16::MAX {
            let matches = REGIONS
                .iter()
                .filter(|r| (r.start..=r.end).contains(&addr))
                .count();
            assert_eq!(matches, 1, "${addr:04X} is in {matches} regions");
        }
    }

    #[test]
    fn the_regions_are_in_order_and_meet_end_to_end() {
        assert_eq!(REGIONS[0].start, 0x0000);
        assert_eq!(REGIONS[REGIONS.len() - 1].end, 0xFFFF);
        for pair in REGIONS.windows(2) {
            assert_eq!(
                pair[0].end + 1,
                pair[1].start,
                "{} then {}",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn a_region_names_itself_with_its_bounds() {
        assert_eq!(
            region_of(0x414C).to_string(),
            "the video window, one of two 8 KB pages chosen by the MC6846's bit 0 ($4000-$5FFF)"
        );
    }
}
