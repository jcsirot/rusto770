//! The register-pair postbyte of `TFR` and `EXG`.
//!
//! Like [`crate::indexed`] and [`crate::stack`], this module is **pure**: it
//! turns a postbyte into a description and touches neither the CPU nor the
//! bus. Execution, the assembler and — later — the disassembler all consume
//! this one decoder, which is what keeps them from diverging.
//!
//! # The postbyte
//!
//! ```text
//!  7   6   5   4   3   2   1   0
//! ┌───┬───┬───┬───┼───┬───┬───┬───┐
//! │    source     │  destination  │
//! └───────────────┴───────────────┘
//! ```
//!
//! | code | register | | code | register |
//! |---|---|---|---|---|
//! | `$0` | `D` | | `$8` | `A` |
//! | `$1` | `X` | | `$9` | `B` |
//! | `$2` | `Y` | | `$A` | `CC` |
//! | `$3` | `U` | | `$B` | `DP` |
//! | `$4` | `S` | | | |
//! | `$5` | `PC` | | | |
//!
//! **Bit 3 of the code is the width**: `$0`–`$5` are 16-bit, `$8`–`$B` are
//! 8-bit. `$6`, `$7` and `$C`–`$F` name nothing on an MC6809 — the 6309
//! defines some of them, and this is not a 6309.
//!
//! # Two deliberate refusals
//!
//! [`decode`] rejects a postbyte whose two nibbles differ in width, and one
//! that names an undefined code. Neither is an omission:
//!
//! * The datasheet says only same-width transfers are defined. Real silicon
//!   *does* something for `TFR A,X` — the 6809Decoder notes describe it — but
//!   it is undocumented, and this project's standing policy is that
//!   undocumented behaviour traps rather than being approximated. Read those
//!   notes before "completing" this.
//! * An undefined code has no register to name at all.
//!
//! If a trace ever diverges on real software because of this, that is the
//! moment to revisit it — the same rule as everywhere else.

/// One register a `TFR` / `EXG` postbyte nibble can name.
///
/// Ten of the sixteen codes; the other six name nothing. `PC` is in the list
/// and is a perfectly ordinary destination: `TFR X,PC` is a jump.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferReg {
    D,
    X,
    Y,
    U,
    S,
    Pc,
    A,
    B,
    Cc,
    Dp,
}

impl TransferReg {
    /// The register a postbyte nibble names, or `None` for the six codes that
    /// name none. Only the low four bits of `code` are looked at.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code & 0x0F {
            0x0 => Some(Self::D),
            0x1 => Some(Self::X),
            0x2 => Some(Self::Y),
            0x3 => Some(Self::U),
            0x4 => Some(Self::S),
            0x5 => Some(Self::Pc),
            0x8 => Some(Self::A),
            0x9 => Some(Self::B),
            0xA => Some(Self::Cc),
            0xB => Some(Self::Dp),
            _ => None,
        }
    }

    /// The nibble that names this register.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::D => 0x0,
            Self::X => 0x1,
            Self::Y => 0x2,
            Self::U => 0x3,
            Self::S => 0x4,
            Self::Pc => 0x5,
            Self::A => 0x8,
            Self::B => 0x9,
            Self::Cc => 0xA,
            Self::Dp => 0xB,
        }
    }

    /// True for the six 16-bit registers.
    ///
    /// Bit 3 of the code says so on its own, which is the encoding's one
    /// piece of regularity — but reading it off the variant keeps the two
    /// halves of the table from having to agree by accident.
    #[must_use]
    pub const fn is_wide(self) -> bool {
        matches!(
            self,
            Self::D | Self::X | Self::Y | Self::U | Self::S | Self::Pc
        )
    }

    /// How the assembler and the disassembler spell it.
    ///
    /// The single source of truth for these names, for the same reason
    /// [`crate::Mnemonic::name`] is for mnemonics.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::D => "D",
            Self::X => "X",
            Self::Y => "Y",
            Self::U => "U",
            Self::S => "S",
            Self::Pc => "PC",
            Self::A => "A",
            Self::B => "B",
            Self::Cc => "CC",
            Self::Dp => "DP",
        }
    }

    /// Looks a register up by its spelling. `name` must already be uppercase.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "D" => Self::D,
            "X" => Self::X,
            "Y" => Self::Y,
            "U" => Self::U,
            "S" => Self::S,
            "PC" => Self::Pc,
            "A" => Self::A,
            "B" => Self::B,
            "CC" => Self::Cc,
            "DP" => Self::Dp,
            _ => return None,
        })
    }
}

impl core::fmt::Display for TransferReg {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.name())
    }
}

/// Why a postbyte names no transfer this CPU will perform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairError {
    /// A nibble holding one of the six codes that name no register.
    ///
    /// Carries the offending code, not the whole postbyte: the caller already
    /// has that.
    UndefinedCode(u8),
    /// Both nibbles name a register, but of different widths — `TFR A,X`.
    ///
    /// Refused on purpose; see the module documentation.
    MixedWidth {
        source: TransferReg,
        destination: TransferReg,
    },
}

/// Splits a `TFR` / `EXG` postbyte into source and destination.
///
/// The high nibble is the source, the low nibble the destination — which is
/// the order `TFR A,B` is written in, and the opposite of the order the two
/// registers are stored in on some other CPUs.
pub const fn decode(postbyte: u8) -> Result<(TransferReg, TransferReg), PairError> {
    let source_code = postbyte >> 4;
    let destination_code = postbyte & 0x0F;

    let Some(source) = TransferReg::from_code(source_code) else {
        return Err(PairError::UndefinedCode(source_code));
    };
    let Some(destination) = TransferReg::from_code(destination_code) else {
        return Err(PairError::UndefinedCode(destination_code));
    };

    if source.is_wide() == destination.is_wide() {
        Ok((source, destination))
    } else {
        Err(PairError::MixedWidth {
            source,
            destination,
        })
    }
}

/// The postbyte that names a pair. The inverse of [`decode`].
#[must_use]
pub const fn encode(source: TransferReg, destination: TransferReg) -> u8 {
    (source.code() << 4) | destination.code()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ten codes that name something, in code order.
    const DEFINED: [(u8, TransferReg); 10] = [
        (0x0, TransferReg::D),
        (0x1, TransferReg::X),
        (0x2, TransferReg::Y),
        (0x3, TransferReg::U),
        (0x4, TransferReg::S),
        (0x5, TransferReg::Pc),
        (0x8, TransferReg::A),
        (0x9, TransferReg::B),
        (0xA, TransferReg::Cc),
        (0xB, TransferReg::Dp),
    ];

    #[test]
    fn the_code_table_reads_both_ways() {
        for (code, reg) in DEFINED {
            assert_eq!(TransferReg::from_code(code), Some(reg), "code {code:#X}");
            assert_eq!(reg.code(), code, "{reg}");
        }
    }

    #[test]
    fn six_codes_name_nothing() {
        for code in [0x6u8, 0x7, 0xC, 0xD, 0xE, 0xF] {
            assert_eq!(TransferReg::from_code(code), None, "code {code:#X}");
        }
    }

    #[test]
    fn bit_three_of_the_code_is_the_width() {
        // The datasheet states it as a rule; the table states it register by
        // register. This is where the two are confronted.
        for (code, reg) in DEFINED {
            assert_eq!(reg.is_wide(), code & 0x08 == 0, "{reg} ({code:#X})");
        }
    }

    #[test]
    fn a_name_round_trips_through_its_spelling() {
        for (_, reg) in DEFINED {
            assert_eq!(TransferReg::from_name(reg.name()), Some(reg));
        }
        assert_eq!(TransferReg::from_name("E"), None, "that is a 6309 register");
        assert_eq!(TransferReg::from_name("pc"), None, "the caller uppercases");
    }

    #[test]
    fn exactly_fifty_two_postbytes_are_accepted() {
        // Six 16-bit registers and four 8-bit ones, each paired within its own
        // width: 6*6 + 4*4 = 52 of the 256 postbytes. Counted from the rule,
        // not from the decoder.
        let accepted = (0x00u8..=0xFF).filter(|&p| decode(p).is_ok()).count();
        assert_eq!(accepted, 6 * 6 + 4 * 4);
        assert_eq!(accepted, 52);
    }

    #[test]
    fn every_postbyte_is_classified_by_its_two_nibbles() {
        for postbyte in 0x00u8..=0xFF {
            let source = TransferReg::from_code(postbyte >> 4);
            let destination = TransferReg::from_code(postbyte & 0x0F);
            let expected = match (source, destination) {
                (None, _) => Err(PairError::UndefinedCode(postbyte >> 4)),
                (Some(_), None) => Err(PairError::UndefinedCode(postbyte & 0x0F)),
                (Some(s), Some(d)) if s.is_wide() != d.is_wide() => Err(PairError::MixedWidth {
                    source: s,
                    destination: d,
                }),
                (Some(s), Some(d)) => Ok((s, d)),
            };
            assert_eq!(decode(postbyte), expected, "postbyte {postbyte:#04X}");
        }
    }

    #[test]
    fn an_undefined_source_is_reported_before_an_undefined_destination() {
        // Both nibbles are bad here; the message must name one of them, and
        // which one is fixed so the error text is predictable.
        assert_eq!(decode(0x6F), Err(PairError::UndefinedCode(0x6)));
    }

    #[test]
    fn encoding_a_pair_is_the_inverse_of_decoding_it() {
        for postbyte in 0x00u8..=0xFF {
            if let Ok((source, destination)) = decode(postbyte) {
                assert_eq!(encode(source, destination), postbyte);
            }
        }
    }

    #[test]
    fn mixed_width_pairs_are_refused_both_ways_round() {
        assert_eq!(
            decode(encode(TransferReg::A, TransferReg::X)),
            Err(PairError::MixedWidth {
                source: TransferReg::A,
                destination: TransferReg::X
            })
        );
        assert_eq!(
            decode(encode(TransferReg::X, TransferReg::A)),
            Err(PairError::MixedWidth {
                source: TransferReg::X,
                destination: TransferReg::A
            })
        );
    }
}
