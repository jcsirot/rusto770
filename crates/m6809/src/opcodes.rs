//! The opcode table: what each opcode is, before anything executes it.
//!
//! This module is **data**. It describes instructions; it does not run them.
//! Two consumers share it — the dispatcher in [`crate::exec`] and, later, the
//! disassembler — which is what keeps them from drifting apart.
//!
//! The table only describes opcodes that are actually implemented. Everything
//! else is [`Mnemonic::Illegal`], and a test asserts that the table and the
//! dispatcher agree on exactly which those are. Adding an instruction means
//! adding one line here and one arm there; forget either and the test fails.

/// What an opcode does, independent of how it finds its operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mnemonic {
    /// Not implemented, or not a valid 6809 opcode.
    Illegal,
    Nop,
    Lda,
    Ldb,
    Sta,
    Stb,
    Adca,
    Adcb,
    Adda,
    Addb,
    Anda,
    Andb,
    Bita,
    Bitb,
    Cmpa,
    Cmpb,
    Eora,
    Eorb,
    Ora,
    Orb,
    Sbca,
    Sbcb,
    Suba,
    Subb,
}

/// How an instruction finds its operand.
///
/// This is the descriptive form, used by the table and the disassembler. The
/// dispatcher uses [`Src8`] and [`MemMode`] instead, which cannot express the
/// combinations that do not exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddrMode {
    /// No operand: the opcode is the whole instruction.
    Inherent,
    /// The operand is the byte(s) following the opcode.
    Immediate,
    /// One byte follows; DP supplies the high byte of the address.
    Direct,
    /// A postbyte follows — see [`crate::indexed`].
    Indexed,
    /// A full 16-bit address follows.
    Extended,
}

/// An addressing mode that names a memory location.
///
/// Immediate is absent **by construction**: there is no address to store to.
/// That is why `STA` has no immediate form — `$87` is not "STA immediate", it
/// is one of the undocumented opcodes. Encoding the asymmetry in the type means
/// the dispatcher cannot accidentally write one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemMode {
    Direct,
    Indexed,
    Extended,
}

/// Where an 8-bit source operand comes from.
///
/// The mirror of [`MemMode`] for reads, where immediate *is* legal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Src8 {
    Immediate,
    Direct,
    Indexed,
    Extended,
}

impl From<MemMode> for Src8 {
    fn from(m: MemMode) -> Self {
        match m {
            MemMode::Direct => Self::Direct,
            MemMode::Indexed => Self::Indexed,
            MemMode::Extended => Self::Extended,
        }
    }
}

impl From<MemMode> for AddrMode {
    fn from(m: MemMode) -> Self {
        match m {
            MemMode::Direct => Self::Direct,
            MemMode::Indexed => Self::Indexed,
            MemMode::Extended => Self::Extended,
        }
    }
}

impl From<Src8> for AddrMode {
    fn from(s: Src8) -> Self {
        match s {
            Src8::Immediate => Self::Immediate,
            Src8::Direct => Self::Direct,
            Src8::Indexed => Self::Indexed,
            Src8::Extended => Self::Extended,
        }
    }
}

/// One row of the opcode table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpInfo {
    pub mnemonic: Mnemonic,
    pub mode: AddrMode,
    /// Base cycle count from the datasheet.
    ///
    /// For indexed modes this excludes the postbyte's own cost, which
    /// [`crate::Indexed::extra_cycles`] adds separately.
    pub cycles: u8,
}

impl OpInfo {
    const ILLEGAL: Self = Self {
        mnemonic: Mnemonic::Illegal,
        mode: AddrMode::Inherent,
        cycles: 0,
    };

    const fn new(mnemonic: Mnemonic, mode: AddrMode, cycles: u8) -> Self {
        Self {
            mnemonic,
            mode,
            cycles,
        }
    }

    /// True if this opcode is described by the table, i.e. implemented.
    #[must_use]
    pub const fn is_implemented(&self) -> bool {
        !matches!(self.mnemonic, Mnemonic::Illegal)
    }
}

/// The page 1 opcode table — opcodes with no `$10` or `$11` prefix.
pub static OPCODES: [OpInfo; 256] = build_page1();

const fn build_page1() -> [OpInfo; 256] {
    use AddrMode::{Direct, Extended, Immediate, Indexed, Inherent};
    use Mnemonic::{
        Adca, Adcb, Adda, Addb, Anda, Andb, Bita, Bitb, Cmpa, Cmpb, Eora, Eorb, Lda, Ldb, Nop, Ora,
        Orb, Sbca, Sbcb, Sta, Stb, Suba, Subb,
    };

    let mut t = [OpInfo::ILLEGAL; 256];

    t[0x12] = OpInfo::new(Nop, Inherent, 2);

    // The regular block: immediate / direct / indexed / extended, in that
    // order, four opcodes apart in the high nibble. A accumulator at $8x-$Bx,
    // B accumulator at $Cx-$Fx.
    t[0x86] = OpInfo::new(Lda, Immediate, 2);
    t[0x96] = OpInfo::new(Lda, Direct, 4);
    t[0xA6] = OpInfo::new(Lda, Indexed, 4);
    t[0xB6] = OpInfo::new(Lda, Extended, 5);

    t[0xC6] = OpInfo::new(Ldb, Immediate, 2);
    t[0xD6] = OpInfo::new(Ldb, Direct, 4);
    t[0xE6] = OpInfo::new(Ldb, Indexed, 4);
    t[0xF6] = OpInfo::new(Ldb, Extended, 5);

    // No $87 / $C7: a store has nowhere to put its result in immediate mode.
    // Those opcodes exist on silicon and do something strange; see the
    // undocumented-behaviour notes in CLAUDE.md. We do not implement them.
    t[0x97] = OpInfo::new(Sta, Direct, 4);
    t[0xA7] = OpInfo::new(Sta, Indexed, 4);
    t[0xB7] = OpInfo::new(Sta, Extended, 5);

    t[0xD7] = OpInfo::new(Stb, Direct, 4);
    t[0xE7] = OpInfo::new(Stb, Indexed, 4);
    t[0xF7] = OpInfo::new(Stb, Extended, 5);

    // The 8-bit ALU block. Same four modes, same cycle counts, laid out in
    // columns of the low nibble: $x0 SUB, $x1 CMP, $x2 SBC, $x4 AND, $x5 BIT,
    // $x8 EOR, $x9 ADC, $xA OR, $xB ADD.
    // SUBA
    t[0x80] = OpInfo::new(Suba, Immediate, 2);
    t[0x90] = OpInfo::new(Suba, Direct, 4);
    t[0xA0] = OpInfo::new(Suba, Indexed, 4);
    t[0xB0] = OpInfo::new(Suba, Extended, 5);
    // SUBB
    t[0xC0] = OpInfo::new(Subb, Immediate, 2);
    t[0xD0] = OpInfo::new(Subb, Direct, 4);
    t[0xE0] = OpInfo::new(Subb, Indexed, 4);
    t[0xF0] = OpInfo::new(Subb, Extended, 5);

    // CMPA
    t[0x81] = OpInfo::new(Cmpa, Immediate, 2);
    t[0x91] = OpInfo::new(Cmpa, Direct, 4);
    t[0xA1] = OpInfo::new(Cmpa, Indexed, 4);
    t[0xB1] = OpInfo::new(Cmpa, Extended, 5);
    // CMPB
    t[0xC1] = OpInfo::new(Cmpb, Immediate, 2);
    t[0xD1] = OpInfo::new(Cmpb, Direct, 4);
    t[0xE1] = OpInfo::new(Cmpb, Indexed, 4);
    t[0xF1] = OpInfo::new(Cmpb, Extended, 5);

    // SBCA
    t[0x82] = OpInfo::new(Sbca, Immediate, 2);
    t[0x92] = OpInfo::new(Sbca, Direct, 4);
    t[0xA2] = OpInfo::new(Sbca, Indexed, 4);
    t[0xB2] = OpInfo::new(Sbca, Extended, 5);
    // SBCB
    t[0xC2] = OpInfo::new(Sbcb, Immediate, 2);
    t[0xD2] = OpInfo::new(Sbcb, Direct, 4);
    t[0xE2] = OpInfo::new(Sbcb, Indexed, 4);
    t[0xF2] = OpInfo::new(Sbcb, Extended, 5);

    // ANDA
    t[0x84] = OpInfo::new(Anda, Immediate, 2);
    t[0x94] = OpInfo::new(Anda, Direct, 4);
    t[0xA4] = OpInfo::new(Anda, Indexed, 4);
    t[0xB4] = OpInfo::new(Anda, Extended, 5);
    // ANDB
    t[0xC4] = OpInfo::new(Andb, Immediate, 2);
    t[0xD4] = OpInfo::new(Andb, Direct, 4);
    t[0xE4] = OpInfo::new(Andb, Indexed, 4);
    t[0xF4] = OpInfo::new(Andb, Extended, 5);

    // BITA
    t[0x85] = OpInfo::new(Bita, Immediate, 2);
    t[0x95] = OpInfo::new(Bita, Direct, 4);
    t[0xA5] = OpInfo::new(Bita, Indexed, 4);
    t[0xB5] = OpInfo::new(Bita, Extended, 5);
    // BITB
    t[0xC5] = OpInfo::new(Bitb, Immediate, 2);
    t[0xD5] = OpInfo::new(Bitb, Direct, 4);
    t[0xE5] = OpInfo::new(Bitb, Indexed, 4);
    t[0xF5] = OpInfo::new(Bitb, Extended, 5);

    // EORA
    t[0x88] = OpInfo::new(Eora, Immediate, 2);
    t[0x98] = OpInfo::new(Eora, Direct, 4);
    t[0xA8] = OpInfo::new(Eora, Indexed, 4);
    t[0xB8] = OpInfo::new(Eora, Extended, 5);
    // EORB
    t[0xC8] = OpInfo::new(Eorb, Immediate, 2);
    t[0xD8] = OpInfo::new(Eorb, Direct, 4);
    t[0xE8] = OpInfo::new(Eorb, Indexed, 4);
    t[0xF8] = OpInfo::new(Eorb, Extended, 5);

    // ADCA
    t[0x89] = OpInfo::new(Adca, Immediate, 2);
    t[0x99] = OpInfo::new(Adca, Direct, 4);
    t[0xA9] = OpInfo::new(Adca, Indexed, 4);
    t[0xB9] = OpInfo::new(Adca, Extended, 5);
    // ADCB
    t[0xC9] = OpInfo::new(Adcb, Immediate, 2);
    t[0xD9] = OpInfo::new(Adcb, Direct, 4);
    t[0xE9] = OpInfo::new(Adcb, Indexed, 4);
    t[0xF9] = OpInfo::new(Adcb, Extended, 5);

    // ORA
    t[0x8A] = OpInfo::new(Ora, Immediate, 2);
    t[0x9A] = OpInfo::new(Ora, Direct, 4);
    t[0xAA] = OpInfo::new(Ora, Indexed, 4);
    t[0xBA] = OpInfo::new(Ora, Extended, 5);
    // ORB
    t[0xCA] = OpInfo::new(Orb, Immediate, 2);
    t[0xDA] = OpInfo::new(Orb, Direct, 4);
    t[0xEA] = OpInfo::new(Orb, Indexed, 4);
    t[0xFA] = OpInfo::new(Orb, Extended, 5);

    // ADDA
    t[0x8B] = OpInfo::new(Adda, Immediate, 2);
    t[0x9B] = OpInfo::new(Adda, Direct, 4);
    t[0xAB] = OpInfo::new(Adda, Indexed, 4);
    t[0xBB] = OpInfo::new(Adda, Extended, 5);
    // ADDB
    t[0xCB] = OpInfo::new(Addb, Immediate, 2);
    t[0xDB] = OpInfo::new(Addb, Direct, 4);
    t[0xEB] = OpInfo::new(Addb, Indexed, 4);
    t[0xFB] = OpInfo::new(Addb, Extended, 5);

    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unimplemented_opcodes_are_illegal() {
        assert!(!OPCODES[0x00].is_implemented());
        assert!(!OPCODES[0xFF].is_implemented());
        // The page prefixes are not decoded yet.
        assert!(!OPCODES[0x10].is_implemented());
        assert!(!OPCODES[0x11].is_implemented());
    }

    #[test]
    fn store_has_no_immediate_form() {
        // $87 and $C7 would be "STA immediate" and "STB immediate" if the
        // regular pattern held. It does not: they are undocumented opcodes.
        assert!(!OPCODES[0x87].is_implemented());
        assert!(!OPCODES[0xC7].is_implemented());
    }

    #[test]
    fn datasheet_cycle_counts() {
        // MC6809 datasheet, 8-bit load/store: 2 immediate, 4 direct,
        // 4+ indexed, 5 extended.
        assert_eq!(OPCODES[0x86].cycles, 2);
        assert_eq!(OPCODES[0x96].cycles, 4);
        assert_eq!(OPCODES[0xA6].cycles, 4);
        assert_eq!(OPCODES[0xB6].cycles, 5);
        assert_eq!(OPCODES[0x12].cycles, 2);
    }

    #[test]
    fn the_regular_block_is_offset_by_0x40_between_a_and_b() {
        // The property that makes the rest of the instruction set cheap to add:
        // the B forms sit exactly $40 above the A forms.
        for a_opcode in [0x86u8, 0x96, 0xA6, 0xB6] {
            let a = OPCODES[a_opcode as usize];
            let b = OPCODES[a_opcode as usize + 0x40];
            assert_eq!(a.mode, b.mode, "opcode {a_opcode:#04X}");
            assert_eq!(a.cycles, b.cycles, "opcode {a_opcode:#04X}");
        }
    }
}
