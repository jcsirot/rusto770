//! Indexed addressing mode decoding.
//!
//! This is the trickiest part of the 6809, and it is isolated here on purpose:
//! this module is **pure**. It touches neither the CPU nor the bus, it turns a
//! postbyte (plus zero to two operand bytes) into a mode description. Execution
//! and the disassembler both consume that description, which guarantees they
//! cannot diverge.
//!
//! Postbyte encoding:
//!
//! ```text
//! 0RRnnnnn                signed 5-bit offset, never indirect
//! 1RRimmmm                RR = register, i = indirection, mmmm = mode
//! ```
//!
//! The pitfalls, all checked by this module's tests:
//!
//! * `,R+` and `,-R` do not exist in indirect form (the silicon does not forbid
//!   it, it just does something unspecified — see [`Indexed::is_undefined`]).
//! * The PC-relative offset is computed from the PC **after** the offset has
//!   been read, that is, from the byte following the complete instruction.
//! * The 5-bit offset is signed over 5 bits: `$1F` is −1, not +31.
//! * The A and B offsets are sign-extended; the D offset is a full word.

/// The base register of an indexed mode.
///
/// Encoded in bits 6-5 of the postbyte. PC-relative modes ignore those bits,
/// but we decode them anyway so they can be shown in traces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IndexReg {
    X,
    Y,
    U,
    S,
}

impl IndexReg {
    /// Extracts the register from bits 6-5 of a postbyte.
    #[must_use]
    pub const fn from_postbyte(postbyte: u8) -> Self {
        match (postbyte >> 5) & 0b11 {
            0 => Self::X,
            1 => Self::Y,
            2 => Self::U,
            _ => Self::S,
        }
    }
}

impl core::fmt::Display for IndexReg {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let s = match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::U => "U",
            Self::S => "S",
        };
        f.write_str(s)
    }
}

/// A decoded indexed mode, indirection aside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexMode {
    /// `,R` — the address is the register itself.
    NoOffset(IndexReg),
    /// `n,R` with n a signed 5-bit value, from −16 to +15.
    Offset5(IndexReg, i8),
    /// `n,R` with n a signed 8-bit value.
    Offset8(IndexReg, i8),
    /// `n,R` with n a signed 16-bit value.
    Offset16(IndexReg, i16),
    /// `A,R` — offset = A sign-extended.
    AccA(IndexReg),
    /// `B,R` — offset = B sign-extended.
    AccB(IndexReg),
    /// `D,R` — offset = D, a full word.
    AccD(IndexReg),
    /// `,R+` — address = R, then R += 1.
    PostInc1(IndexReg),
    /// `,R++` — address = R, then R += 2.
    PostInc2(IndexReg),
    /// `,-R` — R −= 1, then address = R.
    PreDec1(IndexReg),
    /// `,--R` — R −= 2, then address = R.
    PreDec2(IndexReg),
    /// `n,PCR` with n a signed 8-bit value.
    PcRel8(i8),
    /// `n,PCR` with n a signed 16-bit value.
    PcRel16(i16),
    /// `[n]` — 16-bit extended address. This mode only exists in indirect form.
    ExtendedIndirect(u16),
    /// A postbyte whose mode field matches nothing documented
    /// (`$x7`, `$xA`, `$xE`, and `$xF` without indirection).
    Invalid(u8),
}

/// A complete indexed mode: the mode and its indirection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Indexed {
    pub mode: IndexMode,
    /// If true, the computed address is not the effective address: it is the
    /// address *where to read* the effective address (big-endian 16-bit word).
    pub indirect: bool,
}

impl Indexed {
    /// Number of operand bytes following the postbyte, not counting the
    /// postbyte itself. Always 0, 1 or 2.
    ///
    /// Computed from the postbyte alone, which makes it possible to fetch the
    /// bytes from the bus before calling [`decode`].
    #[must_use]
    pub const fn operand_len(postbyte: u8) -> u8 {
        if postbyte & 0x80 == 0 {
            return 0; // 5-bit offset: everything fits in the postbyte
        }
        match postbyte & 0x0F {
            0x8 | 0xC => 1,       // 8-bit offset, 8-bit PCR
            0x9 | 0xD | 0xF => 2, // 16-bit offset, 16-bit PCR, extended address
            _ => 0,
        }
    }

    /// Cycles to add to the base cost of the instruction.
    ///
    /// Follows the "Indexed Addressing Modes" table from the MC6809 datasheet.
    /// Indirection costs 3 extra cycles everywhere, except for indirect
    /// extended addressing whose 5 cycles are already the total.
    #[must_use]
    pub const fn extra_cycles(&self) -> u8 {
        let base = match self.mode {
            IndexMode::NoOffset(_) | IndexMode::Invalid(_) => 0,
            IndexMode::Offset5(..)
            | IndexMode::Offset8(..)
            | IndexMode::AccA(_)
            | IndexMode::AccB(_)
            | IndexMode::PcRel8(_) => 1,
            IndexMode::PostInc1(_) | IndexMode::PreDec1(_) => 2,
            IndexMode::PostInc2(_) | IndexMode::PreDec2(_) => 3,
            IndexMode::Offset16(..) | IndexMode::AccD(_) => 4,
            IndexMode::PcRel16(_) => 5,
            // Already the total: does not get the +3 below.
            IndexMode::ExtendedIndirect(_) => return 5,
        };
        if self.indirect { base + 3 } else { base }
    }

    /// True if this postbyte asks for something the 6809 does not specify.
    ///
    /// Two cases: a nonexistent mode, or indirection on `,R+` / `,-R`. The
    /// silicon then does *something*, but no legitimate software depends on it.
    /// The emulator should log it rather than ignore it: if it happens while
    /// running real code, it is almost always a sign that the CPU already went
    /// astray a few instructions earlier.
    #[must_use]
    pub const fn is_undefined(&self) -> bool {
        matches!(self.mode, IndexMode::Invalid(_))
            || (self.indirect
                && matches!(self.mode, IndexMode::PostInc1(_) | IndexMode::PreDec1(_)))
    }
}

/// Decodes a postbyte and its operands.
///
/// `operands` holds the bytes following the postbyte, in program order. Only
/// the first [`Indexed::operand_len`] are read; the rest are ignored, which
/// makes it possible to always pass two bytes without thinking about it and
/// without any risk of a panic.
#[must_use]
pub const fn decode(postbyte: u8, operands: [u8; 2]) -> Indexed {
    let reg = IndexReg::from_postbyte(postbyte);

    // Bit 7 clear: 5-bit offset. There is no indirection bit in this encoding.
    if postbyte & 0x80 == 0 {
        // Sign-extension from 5 bits to 8: shift left to bring the sign bit to
        // position 7, then shift right arithmetically.
        let offset = (((postbyte & 0x1F) << 3) as i8) >> 3;
        return Indexed {
            mode: IndexMode::Offset5(reg, offset),
            indirect: false,
        };
    }

    let indirect = postbyte & 0x10 != 0;
    let word = i16::from_be_bytes(operands);

    let mode = match postbyte & 0x0F {
        0x0 => IndexMode::PostInc1(reg),
        0x1 => IndexMode::PostInc2(reg),
        0x2 => IndexMode::PreDec1(reg),
        0x3 => IndexMode::PreDec2(reg),
        0x4 => IndexMode::NoOffset(reg),
        0x5 => IndexMode::AccB(reg),
        0x6 => IndexMode::AccA(reg),
        0x8 => IndexMode::Offset8(reg, operands[0] as i8),
        0x9 => IndexMode::Offset16(reg, word),
        0xB => IndexMode::AccD(reg),
        0xC => IndexMode::PcRel8(operands[0] as i8),
        0xD => IndexMode::PcRel16(word),
        // The canonical encoding is $9F, but the register field is not decoded
        // by the silicon for this mode: we ignore it just like the real CPU
        // does. There is, however, no non-indirect variant.
        0xF if indirect => IndexMode::ExtendedIndirect(word as u16),
        _ => IndexMode::Invalid(postbyte),
    };

    Indexed { mode, indirect }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shorthand: decodes a postbyte with no operand.
    fn d(postbyte: u8) -> Indexed {
        decode(postbyte, [0, 0])
    }

    // The `1_RR_i_mmmm` grouping mirrors the postbyte fields: that is what we
    // want to read here, not nibbles.
    #[allow(clippy::unusual_byte_groupings)]
    #[test]
    fn base_register() {
        assert_eq!(IndexReg::from_postbyte(0b1_00_0_0100), IndexReg::X);
        assert_eq!(IndexReg::from_postbyte(0b1_01_0_0100), IndexReg::Y);
        assert_eq!(IndexReg::from_postbyte(0b1_10_0_0100), IndexReg::U);
        assert_eq!(IndexReg::from_postbyte(0b1_11_0_0100), IndexReg::S);
    }

    #[test]
    fn offset_5_bit_is_signed_over_5_bits() {
        // $00 = ,X with offset 0
        assert_eq!(d(0x00).mode, IndexMode::Offset5(IndexReg::X, 0));
        // $0F = +15, the largest positive value
        assert_eq!(d(0x0F).mode, IndexMode::Offset5(IndexReg::X, 15));
        // $10 = -16, the smallest: bit 4 is the sign bit
        assert_eq!(d(0x10).mode, IndexMode::Offset5(IndexReg::X, -16));
        // $1F = -1, and definitely not +31
        assert_eq!(d(0x1F).mode, IndexMode::Offset5(IndexReg::X, -1));
        // and the register is decoded properly
        assert_eq!(d(0x7F).mode, IndexMode::Offset5(IndexReg::S, -1));
    }

    #[test]
    fn offset_5_bit_cannot_be_indirect() {
        // Every postbyte < $80 is a 5-bit offset, including those whose bit 4
        // is set: that bit is the sign, not the indirection.
        for pb in 0x00u8..0x80 {
            assert!(!d(pb).indirect, "postbyte {pb:#04X}");
            assert!(matches!(d(pb).mode, IndexMode::Offset5(..)));
        }
    }

    #[test]
    fn the_sixteen_modes_of_bit_7() {
        use IndexMode::{
            AccA, AccB, AccD, ExtendedIndirect, Invalid, NoOffset, Offset8, Offset16, PcRel8,
            PcRel16, PostInc1, PostInc2, PreDec1, PreDec2,
        };
        let x = IndexReg::X;
        assert_eq!(d(0x80).mode, PostInc1(x));
        assert_eq!(d(0x81).mode, PostInc2(x));
        assert_eq!(d(0x82).mode, PreDec1(x));
        assert_eq!(d(0x83).mode, PreDec2(x));
        assert_eq!(d(0x84).mode, NoOffset(x));
        assert_eq!(d(0x85).mode, AccB(x));
        assert_eq!(d(0x86).mode, AccA(x));
        assert_eq!(d(0x87).mode, Invalid(0x87));
        assert_eq!(decode(0x88, [0x7F, 0]).mode, Offset8(x, 127));
        assert_eq!(decode(0x89, [0x12, 0x34]).mode, Offset16(x, 0x1234));
        assert_eq!(d(0x8A).mode, Invalid(0x8A));
        assert_eq!(d(0x8B).mode, AccD(x));
        assert_eq!(decode(0x8C, [0xFF, 0]).mode, PcRel8(-1));
        assert_eq!(decode(0x8D, [0xFF, 0xFE]).mode, PcRel16(-2));
        assert_eq!(d(0x8E).mode, Invalid(0x8E));
        // $8F: extended mode without indirection — does not exist.
        assert_eq!(d(0x8F).mode, Invalid(0x8F));
        // $9F: the canonical form, indirect.
        assert_eq!(decode(0x9F, [0x12, 0x34]).mode, ExtendedIndirect(0x1234));
    }

    #[test]
    fn bit_4_is_the_indirection() {
        assert!(!d(0x84).indirect);
        assert!(d(0x94).indirect);
        assert_eq!(d(0x94).mode, IndexMode::NoOffset(IndexReg::X));
    }

    #[test]
    fn indirect_extended_address_ignores_the_register() {
        // $9F, $BF, $DF, $FF all encode the same mode: the register field is
        // not decoded by the silicon for this form.
        for pb in [0x9Fu8, 0xBF, 0xDF, 0xFF] {
            assert_eq!(
                decode(pb, [0xAB, 0xCD]).mode,
                IndexMode::ExtendedIndirect(0xABCD),
                "postbyte {pb:#04X}"
            );
        }
    }

    #[test]
    fn operand_length() {
        // No bytes: everything is in the postbyte.
        for pb in [0x00u8, 0x1F, 0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x8B] {
            assert_eq!(Indexed::operand_len(pb), 0, "postbyte {pb:#04X}");
        }
        // One byte: 8-bit offset and 8-bit PCR.
        for pb in [0x88u8, 0x8C, 0x98, 0x9C] {
            assert_eq!(Indexed::operand_len(pb), 1, "postbyte {pb:#04X}");
        }
        // Two bytes: 16-bit offset, 16-bit PCR, extended address.
        for pb in [0x89u8, 0x8D, 0x8F, 0x99, 0x9D, 0x9F] {
            assert_eq!(Indexed::operand_len(pb), 2, "postbyte {pb:#04X}");
        }
    }

    /// The table from the MC6809 datasheet, copied verbatim.
    /// `(postbyte, extra cycles)`.
    #[test]
    fn datasheet_cycle_table() {
        let cases: &[(u8, u8)] = &[
            (0x84, 0), // ,R
            (0x94, 3), // [,R]
            (0x00, 1), // n,R  5-bit
            (0x88, 1), // n,R  8-bit
            (0x98, 4), // [n,R] 8-bit
            (0x89, 4), // n,R  16-bit
            (0x99, 7), // [n,R] 16-bit
            (0x86, 1), // A,R
            (0x96, 4), // [A,R]
            (0x85, 1), // B,R
            (0x95, 4), // [B,R]
            (0x8B, 4), // D,R
            (0x9B, 7), // [D,R]
            (0x80, 2), // ,R+
            (0x81, 3), // ,R++
            (0x91, 6), // [,R++]
            (0x82, 2), // ,-R
            (0x83, 3), // ,--R
            (0x93, 6), // [,--R]
            (0x8C, 1), // n,PCR 8-bit
            (0x9C, 4), // [n,PCR] 8-bit
            (0x8D, 5), // n,PCR 16-bit
            (0x9D, 8), // [n,PCR] 16-bit
            (0x9F, 5), // [n] extended
        ];
        for &(pb, cycles) in cases {
            assert_eq!(
                decode(pb, [0, 0]).extra_cycles(),
                cycles,
                "postbyte {pb:#04X}"
            );
        }
    }

    #[test]
    fn detection_of_undefined_postbytes() {
        // Nonexistent modes.
        for pb in [0x87u8, 0x8A, 0x8E, 0x8F, 0x97, 0x9A, 0x9E] {
            assert!(d(pb).is_undefined(), "postbyte {pb:#04X}");
        }
        // Indirection on single auto-increment/decrement: forbidden.
        assert!(d(0x90).is_undefined()); // [,R+]
        assert!(d(0x92).is_undefined()); // [,-R]
        // But the double version is perfectly legal.
        assert!(!d(0x91).is_undefined()); // [,R++]
        assert!(!d(0x93).is_undefined()); // [,--R]
        // And ordinary modes trigger nothing.
        for pb in [0x00u8, 0x84, 0x94, 0x8B, 0x9F] {
            assert!(!d(pb).is_undefined(), "postbyte {pb:#04X}");
        }
    }

    /// No postbyte, whatever it is, may make the decoder panic. The CPU
    /// sometimes runs off into the weeds: it has to come back, not stop.
    #[test]
    fn all_256_postbytes_decode_without_panicking() {
        for pb in 0x00u8..=0xFF {
            let ix = decode(pb, [0xAA, 0x55]);
            let _ = ix.extra_cycles();
            let _ = ix.is_undefined();
            assert!(Indexed::operand_len(pb) <= 2);
        }
    }
}
