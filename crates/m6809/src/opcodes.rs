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

// The tables are long by nature: one line per opcode, and there are 256 of
// them per page.
#![allow(clippy::too_many_lines)]

/// What an opcode does, independent of how it finds its operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mnemonic {
    /// Not implemented, or not a valid 6809 opcode.
    Illegal,
    /// Not an instruction: a page prefix that selects another opcode table.
    Prefix,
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
    Addd,
    Subd,
    Cmpd,
    Cmps,
    Cmpu,
    Cmpx,
    Cmpy,
    Ldd,
    Ldx,
    Ldy,
    Lds,
    Ldu,
    Std,
    Stx,
    Sty,
    Sts,
    Stu,
    Leax,
    Leay,
    Leas,
    Leau,
    Neg,
    Nega,
    Negb,
    Com,
    Coma,
    Comb,
    Lsr,
    Lsra,
    Lsrb,
    Ror,
    Rora,
    Rorb,
    Asr,
    Asra,
    Asrb,
    Asl,
    Asla,
    Aslb,
    Rol,
    Rola,
    Rolb,
    Dec,
    Deca,
    Decb,
    Inc,
    Inca,
    Incb,
    Tst,
    Tsta,
    Tstb,
    Clr,
    Clra,
    Clrb,
    Bra,
    Brn,
    Bhi,
    Bls,
    Bcc,
    Bcs,
    Bne,
    Beq,
    Bvc,
    Bvs,
    Bpl,
    Bmi,
    Bge,
    Blt,
    Bgt,
    Ble,
    Lbra,
    Lbrn,
    Lbhi,
    Lbls,
    Lbcc,
    Lbcs,
    Lbne,
    Lbeq,
    Lbvc,
    Lbvs,
    Lbpl,
    Lbmi,
    Lbge,
    Lblt,
    Lbgt,
    Lble,
    Jmp,
    Jsr,
    Bsr,
    Lbsr,
    Rts,
    Rti,
    Pshs,
    Puls,
    Pshu,
    Pulu,
    Swi,
    Swi2,
    Swi3,
    Cwai,
    Sync,
    Daa,
    Orcc,
    Andcc,
    Sex,
    Exg,
    Tfr,
    Abx,
    Mul,
}

impl Mnemonic {
    /// The assembler spelling of this mnemonic, or `None` for the two variants
    /// that are not instructions.
    ///
    /// It is always the variant name uppercased. Written out by hand rather
    /// than derived, for the same reason the dispatcher is: one line per
    /// instruction, greppable, and impossible to get subtly wrong in bulk.
    ///
    /// This is the single source of truth for the spelling — the assembler
    /// looks mnemonics up by it, and the disassembler will print from it.
    #[must_use]
    pub const fn name(self) -> Option<&'static str> {
        match self {
            Self::Illegal | Self::Prefix => None,
            Self::Nop => Some("NOP"),
            Self::Lda => Some("LDA"),
            Self::Ldb => Some("LDB"),
            Self::Sta => Some("STA"),
            Self::Stb => Some("STB"),
            Self::Adca => Some("ADCA"),
            Self::Adcb => Some("ADCB"),
            Self::Adda => Some("ADDA"),
            Self::Addb => Some("ADDB"),
            Self::Anda => Some("ANDA"),
            Self::Andb => Some("ANDB"),
            Self::Bita => Some("BITA"),
            Self::Bitb => Some("BITB"),
            Self::Cmpa => Some("CMPA"),
            Self::Cmpb => Some("CMPB"),
            Self::Eora => Some("EORA"),
            Self::Eorb => Some("EORB"),
            Self::Ora => Some("ORA"),
            Self::Orb => Some("ORB"),
            Self::Sbca => Some("SBCA"),
            Self::Sbcb => Some("SBCB"),
            Self::Suba => Some("SUBA"),
            Self::Subb => Some("SUBB"),
            Self::Addd => Some("ADDD"),
            Self::Subd => Some("SUBD"),
            Self::Cmpd => Some("CMPD"),
            Self::Cmps => Some("CMPS"),
            Self::Cmpu => Some("CMPU"),
            Self::Cmpx => Some("CMPX"),
            Self::Cmpy => Some("CMPY"),
            Self::Ldd => Some("LDD"),
            Self::Ldx => Some("LDX"),
            Self::Ldy => Some("LDY"),
            Self::Lds => Some("LDS"),
            Self::Ldu => Some("LDU"),
            Self::Std => Some("STD"),
            Self::Stx => Some("STX"),
            Self::Sty => Some("STY"),
            Self::Sts => Some("STS"),
            Self::Stu => Some("STU"),
            Self::Leax => Some("LEAX"),
            Self::Leay => Some("LEAY"),
            Self::Leas => Some("LEAS"),
            Self::Leau => Some("LEAU"),
            Self::Neg => Some("NEG"),
            Self::Nega => Some("NEGA"),
            Self::Negb => Some("NEGB"),
            Self::Com => Some("COM"),
            Self::Coma => Some("COMA"),
            Self::Comb => Some("COMB"),
            Self::Lsr => Some("LSR"),
            Self::Lsra => Some("LSRA"),
            Self::Lsrb => Some("LSRB"),
            Self::Ror => Some("ROR"),
            Self::Rora => Some("RORA"),
            Self::Rorb => Some("RORB"),
            Self::Asr => Some("ASR"),
            Self::Asra => Some("ASRA"),
            Self::Asrb => Some("ASRB"),
            Self::Asl => Some("ASL"),
            Self::Asla => Some("ASLA"),
            Self::Aslb => Some("ASLB"),
            Self::Rol => Some("ROL"),
            Self::Rola => Some("ROLA"),
            Self::Rolb => Some("ROLB"),
            Self::Dec => Some("DEC"),
            Self::Deca => Some("DECA"),
            Self::Decb => Some("DECB"),
            Self::Inc => Some("INC"),
            Self::Inca => Some("INCA"),
            Self::Incb => Some("INCB"),
            Self::Tst => Some("TST"),
            Self::Tsta => Some("TSTA"),
            Self::Tstb => Some("TSTB"),
            Self::Clr => Some("CLR"),
            Self::Clra => Some("CLRA"),
            Self::Clrb => Some("CLRB"),
            Self::Bra => Some("BRA"),
            Self::Brn => Some("BRN"),
            Self::Bhi => Some("BHI"),
            Self::Bls => Some("BLS"),
            Self::Bcc => Some("BCC"),
            Self::Bcs => Some("BCS"),
            Self::Bne => Some("BNE"),
            Self::Beq => Some("BEQ"),
            Self::Bvc => Some("BVC"),
            Self::Bvs => Some("BVS"),
            Self::Bpl => Some("BPL"),
            Self::Bmi => Some("BMI"),
            Self::Bge => Some("BGE"),
            Self::Blt => Some("BLT"),
            Self::Bgt => Some("BGT"),
            Self::Ble => Some("BLE"),
            Self::Lbra => Some("LBRA"),
            Self::Lbrn => Some("LBRN"),
            Self::Lbhi => Some("LBHI"),
            Self::Lbls => Some("LBLS"),
            Self::Lbcc => Some("LBCC"),
            Self::Lbcs => Some("LBCS"),
            Self::Lbne => Some("LBNE"),
            Self::Lbeq => Some("LBEQ"),
            Self::Lbvc => Some("LBVC"),
            Self::Lbvs => Some("LBVS"),
            Self::Lbpl => Some("LBPL"),
            Self::Lbmi => Some("LBMI"),
            Self::Lbge => Some("LBGE"),
            Self::Lblt => Some("LBLT"),
            Self::Lbgt => Some("LBGT"),
            Self::Lble => Some("LBLE"),
            Self::Jmp => Some("JMP"),
            Self::Jsr => Some("JSR"),
            Self::Bsr => Some("BSR"),
            Self::Lbsr => Some("LBSR"),
            Self::Rts => Some("RTS"),
            Self::Rti => Some("RTI"),
            Self::Pshs => Some("PSHS"),
            Self::Puls => Some("PULS"),
            Self::Pshu => Some("PSHU"),
            Self::Pulu => Some("PULU"),
            Self::Swi => Some("SWI"),
            Self::Swi2 => Some("SWI2"),
            Self::Swi3 => Some("SWI3"),
            Self::Cwai => Some("CWAI"),
            Self::Sync => Some("SYNC"),
            Self::Daa => Some("DAA"),
            Self::Orcc => Some("ORCC"),
            Self::Andcc => Some("ANDCC"),
            Self::Sex => Some("SEX"),
            Self::Exg => Some("EXG"),
            Self::Tfr => Some("TFR"),
            Self::Abx => Some("ABX"),
            Self::Mul => Some("MUL"),
        }
    }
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
    /// A signed 8-bit offset from the following instruction.
    Relative8,
    /// A signed 16-bit offset from the following instruction.
    Relative16,
    /// A postbyte naming a set of registers — see [`crate::stack`].
    RegisterList,
    /// A postbyte naming two registers, source and destination — see
    /// [`crate::transfer`]. A *pair*, not a list: `TFR A,B` names exactly two
    /// registers and their order is what the instruction is about.
    RegisterPair,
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

/// Where a 16-bit source operand comes from.
///
/// The same four modes as [`Src8`], and a distinct type rather than a shared
/// one, because the immediate form is two bytes wide here and one byte wide
/// there. Confusing the two would misplace PC by a byte, which is exactly the
/// kind of mistake a type can prevent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Src16 {
    Immediate,
    Direct,
    Indexed,
    Extended,
}

impl From<MemMode> for Src16 {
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

impl From<Src16> for AddrMode {
    fn from(s: Src16) -> Self {
        match s {
            Src16::Immediate => Self::Immediate,
            Src16::Direct => Self::Direct,
            Src16::Indexed => Self::Indexed,
            Src16::Extended => Self::Extended,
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

/// Which of the three opcode tables an opcode belongs to.
///
/// The 6809 escapes its 256-opcode budget with two prefix bytes. `$10` selects
/// page 2, `$11` selects page 3; the byte after the prefix is then looked up in
/// a different table. Cycle counts on pages 2 and 3 include the prefix fetch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// No prefix.
    One,
    /// Prefixed with `$10`.
    Two,
    /// Prefixed with `$11`.
    Three,
}

/// Looks an opcode up in the table for its page.
#[must_use]
pub const fn lookup(page: Page, opcode: u8) -> OpInfo {
    match page {
        Page::One => OPCODES[opcode as usize],
        Page::Two => OPCODES_PAGE2[opcode as usize],
        Page::Three => OPCODES_PAGE3[opcode as usize],
    }
}

/// The undocumented opcodes this CPU runs, each paired with the documented
/// opcode it is an exact alias of.
///
/// # Why these eleven and not the rest
///
/// Undocumented opcodes are not implemented here, and the reason is in
/// [`crate::exec::Trap::IllegalOpcode`]: seeing one usually means the CPU
/// went astray earlier, and a loud failure beats a plausible one. These
/// eleven are the exception, because they are not behaviour anyone had to
/// work out — they are the *same instruction*, reached by a second encoding.
/// The 6809Decoder notes say so in as many words: "bit 0 of the opcode is
/// ignored when decoding NEG", the same for `LSR`, and `$1B` "behaves the
/// same as NOP (`$12`)". Nothing is guessed, nothing is new: an alias that
/// did anything of its own would not be on this list.
///
/// Refusing them costs real programs. Commercial tapes sprinkle them through
/// their loaders, which is cheap protection against an emulator that decodes
/// only the datasheet: `les-passagers-1a_to7.k7` enters its loader on a `$01`
/// and used to trap on the first instruction it ran.
///
/// The other undocumented opcodes stay illegal, and they are a separate
/// question each: `$x2` is `NEG` or `COM` depending on the carry, `$xB` is
/// `DEC` with a carry rule of its own, `$4E`/`$5E` clear an accumulator
/// without touching carry, `$87`/`$8F`/`$C7`/`$CF` are half-working stores
/// whose flags depend on *the previous instruction*, and `$14`/`$15`/`$CD`
/// halt the processor until reset. None of those is an alias.
///
/// The table is data, like the rest of this module: the tests walk it rather
/// than repeating it, so an alias added here without an arm in the
/// dispatcher fails the same way a documented opcode would.
pub const ALIASES: [(u8, u8); 11] = [
    // NEG: bit 0 of the opcode is not decoded.
    (0x01, 0x00),
    (0x41, 0x40),
    (0x51, 0x50),
    (0x61, 0x60),
    (0x71, 0x70),
    // LSR: the same.
    (0x05, 0x04),
    (0x45, 0x44),
    (0x55, 0x54),
    (0x65, 0x64),
    (0x75, 0x74),
    // And the second NOP.
    (0x1B, 0x12),
];

/// The page 1 opcode table — opcodes with no prefix.
pub static OPCODES: [OpInfo; 256] = build_page1();

/// The page 2 opcode table — opcodes prefixed with `$10`.
pub static OPCODES_PAGE2: [OpInfo; 256] = build_page2();

/// The page 3 opcode table — opcodes prefixed with `$11`.
pub static OPCODES_PAGE3: [OpInfo; 256] = build_page3();

const fn build_page1() -> [OpInfo; 256] {
    use AddrMode::{
        Direct, Extended, Immediate, Indexed, Inherent, RegisterList, RegisterPair, Relative8,
        Relative16,
    };
    use Mnemonic::{
        Adca, Adcb, Adda, Addb, Addd, Anda, Andb, Bcc, Bcs, Beq, Bge, Bgt, Bhi, Bita, Bitb, Ble,
        Bls, Blt, Bmi, Bne, Bpl, Bra, Brn, Bsr, Bvc, Bvs, Cmpa, Cmpb, Cmpx, Cwai, Eora, Eorb, Jmp,
        Jsr, Lbra, Lbsr, Lda, Ldb, Ldd, Ldu, Ldx, Leas, Leau, Leax, Leay, Nop, Ora, Orb, Prefix,
        Pshs, Pshu, Puls, Pulu, Rti, Rts, Sbca, Sbcb, Sta, Stb, Std, Stu, Stx, Suba, Subb, Subd,
        Swi, Sync,
    };
    // The read-modify-write block, kept in its own `use` so the list above
    // stays the one that was there before it arrived.
    use Mnemonic::{
        Asl, Asla, Aslb, Asr, Asra, Asrb, Clr, Clra, Clrb, Com, Coma, Comb, Dec, Deca, Decb, Inc,
        Inca, Incb, Lsr, Lsra, Lsrb, Neg, Nega, Negb, Rol, Rola, Rolb, Ror, Rora, Rorb, Tst, Tsta,
        Tstb,
    };
    // The transfers and the odd ones, likewise kept apart.
    use Mnemonic::{Abx, Andcc, Daa, Exg, Mul, Orcc, Sex, Tfr};

    let mut t = [OpInfo::ILLEGAL; 256];

    t[0x12] = OpInfo::new(Nop, Inherent, 2);

    // The two escapes. They cost no cycles of their own: the counts on pages
    // 2 and 3 already include the prefix fetch.
    t[0x10] = OpInfo::new(Prefix, Inherent, 0);
    t[0x11] = OpInfo::new(Prefix, Inherent, 0);

    // Short branches: one signed byte of reach, 3 cycles whether taken or not.
    // The low nibble is the condition, in the same order as page 2's long
    // forms.
    t[0x20] = OpInfo::new(Bra, Relative8, 3);
    t[0x21] = OpInfo::new(Brn, Relative8, 3);
    t[0x22] = OpInfo::new(Bhi, Relative8, 3);
    t[0x23] = OpInfo::new(Bls, Relative8, 3);
    t[0x24] = OpInfo::new(Bcc, Relative8, 3);
    t[0x25] = OpInfo::new(Bcs, Relative8, 3);
    t[0x26] = OpInfo::new(Bne, Relative8, 3);
    t[0x27] = OpInfo::new(Beq, Relative8, 3);
    t[0x28] = OpInfo::new(Bvc, Relative8, 3);
    t[0x29] = OpInfo::new(Bvs, Relative8, 3);
    t[0x2A] = OpInfo::new(Bpl, Relative8, 3);
    t[0x2B] = OpInfo::new(Bmi, Relative8, 3);
    t[0x2C] = OpInfo::new(Bge, Relative8, 3);
    t[0x2D] = OpInfo::new(Blt, Relative8, 3);
    t[0x2E] = OpInfo::new(Bgt, Relative8, 3);
    t[0x2F] = OpInfo::new(Ble, Relative8, 3);

    // The only unconditional long branch on page 1. Its 5 cycles are flat --
    // unlike the page 2 conditional forms, it has no "not taken" case.
    t[0x16] = OpInfo::new(Lbra, Relative16, 5);

    // Jumps and subroutine calls.
    t[0x0E] = OpInfo::new(Jmp, Direct, 3);
    t[0x6E] = OpInfo::new(Jmp, Indexed, 3);
    t[0x7E] = OpInfo::new(Jmp, Extended, 4);

    t[0x8D] = OpInfo::new(Bsr, Relative8, 7);
    t[0x17] = OpInfo::new(Lbsr, Relative16, 9);
    t[0x9D] = OpInfo::new(Jsr, Direct, 7);
    t[0xAD] = OpInfo::new(Jsr, Indexed, 7);
    t[0xBD] = OpInfo::new(Jsr, Extended, 8);
    t[0x39] = OpInfo::new(Rts, Inherent, 5);

    // Stack instructions. The 5 cycles are the base; each byte actually moved
    // costs one more, and the dispatcher adds those from the postbyte.
    t[0x34] = OpInfo::new(Pshs, RegisterList, 5);
    t[0x35] = OpInfo::new(Puls, RegisterList, 5);
    t[0x36] = OpInfo::new(Pshu, RegisterList, 5);
    t[0x37] = OpInfo::new(Pulu, RegisterList, 5);

    // Interrupt-shaped instructions. RTI's 6 cycles are the E-clear case; the
    // dispatcher adds 9 more when the stacked CC turns out to have E set.
    t[0x3B] = OpInfo::new(Rti, Inherent, 6);
    t[0x3F] = OpInfo::new(Swi, Inherent, 19);
    // Both are "at least": the wait is unbounded, and the CPU charges one
    // cycle per step of it. CWAI's 20 already covers the vector fetch its
    // wake-up performs, so waking costs nothing more.
    // Source: MC6809 datasheet, Table 8 — CWAI ≥20, SYNC ≥4.
    t[0x3C] = OpInfo::new(Cwai, Immediate, 20);
    t[0x13] = OpInfo::new(Sync, Inherent, 4);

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

    // The 16-bit block. It follows the same four-mode layout as the 8-bit one,
    // one cycle dearer everywhere because there is a second byte to move.
    // Arithmetic on D at $x3 and $xC; loads and stores of the pointer
    // registers at $xE and $xF.
    // SUBD
    t[0x83] = OpInfo::new(Subd, Immediate, 4);
    t[0x93] = OpInfo::new(Subd, Direct, 6);
    t[0xA3] = OpInfo::new(Subd, Indexed, 6);
    t[0xB3] = OpInfo::new(Subd, Extended, 7);
    // ADDD
    t[0xC3] = OpInfo::new(Addd, Immediate, 4);
    t[0xD3] = OpInfo::new(Addd, Direct, 6);
    t[0xE3] = OpInfo::new(Addd, Indexed, 6);
    t[0xF3] = OpInfo::new(Addd, Extended, 7);

    // CMPX. Its page 2 and page 3 twins CMPY, CMPD, CMPU and CMPS sit at the
    // same offsets one page up.
    t[0x8C] = OpInfo::new(Cmpx, Immediate, 4);
    t[0x9C] = OpInfo::new(Cmpx, Direct, 6);
    t[0xAC] = OpInfo::new(Cmpx, Indexed, 6);
    t[0xBC] = OpInfo::new(Cmpx, Extended, 7);

    // LDX / STX
    t[0x8E] = OpInfo::new(Ldx, Immediate, 3);
    t[0x9E] = OpInfo::new(Ldx, Direct, 5);
    t[0xAE] = OpInfo::new(Ldx, Indexed, 5);
    t[0xBE] = OpInfo::new(Ldx, Extended, 6);
    // No $8F: a store still has nowhere to put its result in immediate mode.
    t[0x9F] = OpInfo::new(Stx, Direct, 5);
    t[0xAF] = OpInfo::new(Stx, Indexed, 5);
    t[0xBF] = OpInfo::new(Stx, Extended, 6);

    // LDD / STD
    t[0xCC] = OpInfo::new(Ldd, Immediate, 3);
    t[0xDC] = OpInfo::new(Ldd, Direct, 5);
    t[0xEC] = OpInfo::new(Ldd, Indexed, 5);
    t[0xFC] = OpInfo::new(Ldd, Extended, 6);
    t[0xDD] = OpInfo::new(Std, Direct, 5);
    t[0xED] = OpInfo::new(Std, Indexed, 5);
    t[0xFD] = OpInfo::new(Std, Extended, 6);

    // LDU / STU
    t[0xCE] = OpInfo::new(Ldu, Immediate, 3);
    t[0xDE] = OpInfo::new(Ldu, Direct, 5);
    t[0xEE] = OpInfo::new(Ldu, Indexed, 5);
    t[0xFE] = OpInfo::new(Ldu, Extended, 6);
    t[0xDF] = OpInfo::new(Stu, Direct, 5);
    t[0xEF] = OpInfo::new(Stu, Indexed, 5);
    t[0xFF] = OpInfo::new(Stu, Extended, 6);

    // The read-modify-write block. Eleven operations, five forms each, and
    // the map is uniform: the low nibble picks the operation and the high
    // nibble the form -- $0x direct, $4x on A, $5x on B, $6x indexed,
    // $7x extended -- so every row below is one operation read downwards.
    // $xE is JMP. Of the four undocumented low nibbles, $x1 and $x5 are
    // aliases and appear below; $x2 and $xB are their own instructions and
    // do not.
    // NEG
    t[0x00] = OpInfo::new(Neg, Direct, 6);
    t[0x40] = OpInfo::new(Nega, Inherent, 2);
    t[0x50] = OpInfo::new(Negb, Inherent, 2);
    t[0x60] = OpInfo::new(Neg, Indexed, 6);
    t[0x70] = OpInfo::new(Neg, Extended, 7);

    // NEG again, and LSR again: the silicon does not decode bit 0 of either
    // opcode, so $x1 *is* $x0 and $x5 *is* $x4, cycle counts included. The
    // whole argument, and the list, is at `ALIASES`.
    t[0x01] = OpInfo::new(Neg, Direct, 6);
    t[0x41] = OpInfo::new(Nega, Inherent, 2);
    t[0x51] = OpInfo::new(Negb, Inherent, 2);
    t[0x61] = OpInfo::new(Neg, Indexed, 6);
    t[0x71] = OpInfo::new(Neg, Extended, 7);
    t[0x05] = OpInfo::new(Lsr, Direct, 6);
    t[0x45] = OpInfo::new(Lsra, Inherent, 2);
    t[0x55] = OpInfo::new(Lsrb, Inherent, 2);
    t[0x65] = OpInfo::new(Lsr, Indexed, 6);
    t[0x75] = OpInfo::new(Lsr, Extended, 7);
    // The second NOP, which is the same NOP.
    t[0x1B] = OpInfo::new(Nop, Inherent, 2);

    // COM
    t[0x03] = OpInfo::new(Com, Direct, 6);
    t[0x43] = OpInfo::new(Coma, Inherent, 2);
    t[0x53] = OpInfo::new(Comb, Inherent, 2);
    t[0x63] = OpInfo::new(Com, Indexed, 6);
    t[0x73] = OpInfo::new(Com, Extended, 7);

    // LSR
    t[0x04] = OpInfo::new(Lsr, Direct, 6);
    t[0x44] = OpInfo::new(Lsra, Inherent, 2);
    t[0x54] = OpInfo::new(Lsrb, Inherent, 2);
    t[0x64] = OpInfo::new(Lsr, Indexed, 6);
    t[0x74] = OpInfo::new(Lsr, Extended, 7);

    // ROR
    t[0x06] = OpInfo::new(Ror, Direct, 6);
    t[0x46] = OpInfo::new(Rora, Inherent, 2);
    t[0x56] = OpInfo::new(Rorb, Inherent, 2);
    t[0x66] = OpInfo::new(Ror, Indexed, 6);
    t[0x76] = OpInfo::new(Ror, Extended, 7);

    // ASR
    t[0x07] = OpInfo::new(Asr, Direct, 6);
    t[0x47] = OpInfo::new(Asra, Inherent, 2);
    t[0x57] = OpInfo::new(Asrb, Inherent, 2);
    t[0x67] = OpInfo::new(Asr, Indexed, 6);
    t[0x77] = OpInfo::new(Asr, Extended, 7);

    // ASL
    t[0x08] = OpInfo::new(Asl, Direct, 6);
    t[0x48] = OpInfo::new(Asla, Inherent, 2);
    t[0x58] = OpInfo::new(Aslb, Inherent, 2);
    t[0x68] = OpInfo::new(Asl, Indexed, 6);
    t[0x78] = OpInfo::new(Asl, Extended, 7);

    // ROL
    t[0x09] = OpInfo::new(Rol, Direct, 6);
    t[0x49] = OpInfo::new(Rola, Inherent, 2);
    t[0x59] = OpInfo::new(Rolb, Inherent, 2);
    t[0x69] = OpInfo::new(Rol, Indexed, 6);
    t[0x79] = OpInfo::new(Rol, Extended, 7);

    // DEC
    t[0x0A] = OpInfo::new(Dec, Direct, 6);
    t[0x4A] = OpInfo::new(Deca, Inherent, 2);
    t[0x5A] = OpInfo::new(Decb, Inherent, 2);
    t[0x6A] = OpInfo::new(Dec, Indexed, 6);
    t[0x7A] = OpInfo::new(Dec, Extended, 7);

    // INC
    t[0x0C] = OpInfo::new(Inc, Direct, 6);
    t[0x4C] = OpInfo::new(Inca, Inherent, 2);
    t[0x5C] = OpInfo::new(Incb, Inherent, 2);
    t[0x6C] = OpInfo::new(Inc, Indexed, 6);
    t[0x7C] = OpInfo::new(Inc, Extended, 7);

    // TST
    t[0x0D] = OpInfo::new(Tst, Direct, 6);
    t[0x4D] = OpInfo::new(Tsta, Inherent, 2);
    t[0x5D] = OpInfo::new(Tstb, Inherent, 2);
    t[0x6D] = OpInfo::new(Tst, Indexed, 6);
    t[0x7D] = OpInfo::new(Tst, Extended, 7);

    // CLR
    t[0x0F] = OpInfo::new(Clr, Direct, 6);
    t[0x4F] = OpInfo::new(Clra, Inherent, 2);
    t[0x5F] = OpInfo::new(Clrb, Inherent, 2);
    t[0x6F] = OpInfo::new(Clr, Indexed, 6);
    t[0x7F] = OpInfo::new(Clr, Extended, 7);
    // The four LEA. Indexed only -- computing an effective address is the
    // whole instruction, so there is no other mode it could have. 4 cycles
    // plus whatever the postbyte costs.
    // The transfers, the CC masks and the odd ones. All inherent or
    // immediate, all on page 1, and $1B — an undocumented second NOP — stays
    // illegal like everything undocumented.
    t[0x19] = OpInfo::new(Daa, Inherent, 2);
    t[0x1A] = OpInfo::new(Orcc, Immediate, 3);
    t[0x1C] = OpInfo::new(Andcc, Immediate, 3);
    t[0x1D] = OpInfo::new(Sex, Inherent, 2);
    t[0x1E] = OpInfo::new(Exg, RegisterPair, 8);
    t[0x1F] = OpInfo::new(Tfr, RegisterPair, 6);
    t[0x3A] = OpInfo::new(Abx, Inherent, 3);
    t[0x3D] = OpInfo::new(Mul, Inherent, 11);

    t[0x30] = OpInfo::new(Leax, Indexed, 4);
    t[0x31] = OpInfo::new(Leay, Indexed, 4);
    t[0x32] = OpInfo::new(Leas, Indexed, 4);
    t[0x33] = OpInfo::new(Leau, Indexed, 4);

    t
}

/// Page 2 holds the long conditional branches, `CMPD` and `CMPY`, and the
/// `Y` and `S` halves of the 16-bit load/store block.
///
/// The cycle counts include the `$10` prefix fetch. A long conditional branch
/// costs 5 cycles, or 6 when it is taken -- the extra cycle is added by the
/// dispatcher, not by this table, because it depends on the flags.
const fn build_page2() -> [OpInfo; 256] {
    use AddrMode::{Direct, Extended, Immediate, Indexed, Inherent, Relative16};
    use Mnemonic::{
        Cmpd, Cmpy, Lbcc, Lbcs, Lbeq, Lbge, Lbgt, Lbhi, Lble, Lbls, Lblt, Lbmi, Lbne, Lbpl, Lbrn,
        Lbvc, Lbvs, Lds, Ldy, Sts, Sty, Swi2,
    };

    let mut t = [OpInfo::ILLEGAL; 256];

    // $10 $20 does not exist: the unconditional long branch lives on page 1
    // as $16. The conditional forms start at $21.
    t[0x21] = OpInfo::new(Lbrn, Relative16, 5);
    t[0x22] = OpInfo::new(Lbhi, Relative16, 5);
    t[0x23] = OpInfo::new(Lbls, Relative16, 5);
    t[0x24] = OpInfo::new(Lbcc, Relative16, 5);
    t[0x25] = OpInfo::new(Lbcs, Relative16, 5);
    t[0x26] = OpInfo::new(Lbne, Relative16, 5);
    t[0x27] = OpInfo::new(Lbeq, Relative16, 5);
    t[0x28] = OpInfo::new(Lbvc, Relative16, 5);
    t[0x29] = OpInfo::new(Lbvs, Relative16, 5);
    t[0x2A] = OpInfo::new(Lbpl, Relative16, 5);
    t[0x2B] = OpInfo::new(Lbmi, Relative16, 5);
    t[0x2C] = OpInfo::new(Lbge, Relative16, 5);
    t[0x2D] = OpInfo::new(Lblt, Relative16, 5);
    t[0x2E] = OpInfo::new(Lbgt, Relative16, 5);
    t[0x2F] = OpInfo::new(Lble, Relative16, 5);

    // SWI2 does not mask interrupts, unlike SWI: it is meant to be usable
    // from inside a handler.
    t[0x3F] = OpInfo::new(Swi2, Inherent, 20);

    // The 16-bit block, second half. Every count below is exactly one more
    // than its page 1 twin -- CMPD against SUBD, CMPY against CMPX, LDY
    // against LDX, LDS against LDU -- because it includes the prefix fetch.
    // CMPD
    t[0x83] = OpInfo::new(Cmpd, Immediate, 5);
    t[0x93] = OpInfo::new(Cmpd, Direct, 7);
    t[0xA3] = OpInfo::new(Cmpd, Indexed, 7);
    t[0xB3] = OpInfo::new(Cmpd, Extended, 8);
    // CMPY
    t[0x8C] = OpInfo::new(Cmpy, Immediate, 5);
    t[0x9C] = OpInfo::new(Cmpy, Direct, 7);
    t[0xAC] = OpInfo::new(Cmpy, Indexed, 7);
    t[0xBC] = OpInfo::new(Cmpy, Extended, 8);

    // LDY / STY
    t[0x8E] = OpInfo::new(Ldy, Immediate, 4);
    t[0x9E] = OpInfo::new(Ldy, Direct, 6);
    t[0xAE] = OpInfo::new(Ldy, Indexed, 6);
    t[0xBE] = OpInfo::new(Ldy, Extended, 7);
    t[0x9F] = OpInfo::new(Sty, Direct, 6);
    t[0xAF] = OpInfo::new(Sty, Indexed, 6);
    t[0xBF] = OpInfo::new(Sty, Extended, 7);

    // LDS / STS
    t[0xCE] = OpInfo::new(Lds, Immediate, 4);
    t[0xDE] = OpInfo::new(Lds, Direct, 6);
    t[0xEE] = OpInfo::new(Lds, Indexed, 6);
    t[0xFE] = OpInfo::new(Lds, Extended, 7);
    t[0xDF] = OpInfo::new(Sts, Direct, 6);
    t[0xEF] = OpInfo::new(Sts, Indexed, 6);
    t[0xFF] = OpInfo::new(Sts, Extended, 7);

    t
}

/// Page 3 holds `SWI3` and the `CMPU` and `CMPS` compares.
const fn build_page3() -> [OpInfo; 256] {
    use AddrMode::{Direct, Extended, Immediate, Indexed, Inherent};
    use Mnemonic::{Cmps, Cmpu, Swi3};

    let mut t = [OpInfo::ILLEGAL; 256];
    t[0x3F] = OpInfo::new(Swi3, Inherent, 20);

    // The two remaining compares, at the same offsets their page 1 and page 2
    // siblings use, and with the prefix fetch included in the counts.
    // CMPU
    t[0x83] = OpInfo::new(Cmpu, Immediate, 5);
    t[0x93] = OpInfo::new(Cmpu, Direct, 7);
    t[0xA3] = OpInfo::new(Cmpu, Indexed, 7);
    t[0xB3] = OpInfo::new(Cmpu, Extended, 8);
    // CMPS
    t[0x8C] = OpInfo::new(Cmps, Immediate, 5);
    t[0x9C] = OpInfo::new(Cmps, Direct, 7);
    t[0xAC] = OpInfo::new(Cmps, Indexed, 7);
    t[0xBC] = OpInfo::new(Cmps, Extended, 8);

    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_non_instructions_have_no_name() {
        assert_eq!(Mnemonic::Illegal.name(), None);
        assert_eq!(Mnemonic::Prefix.name(), None);
        for page in [&OPCODES, &OPCODES_PAGE2, &OPCODES_PAGE3] {
            for info in page {
                if info.is_implemented() && info.mnemonic != Mnemonic::Prefix {
                    assert!(info.mnemonic.name().is_some(), "{:?}", info.mnemonic);
                }
            }
        }
    }

    #[test]
    fn a_name_is_uppercase_and_never_empty() {
        for page in [&OPCODES, &OPCODES_PAGE2, &OPCODES_PAGE3] {
            for info in page {
                let Some(name) = info.mnemonic.name() else {
                    continue;
                };
                assert!(!name.is_empty(), "{:?}", info.mnemonic);
                assert!(
                    name.bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()),
                    "{name} is not the uppercased variant name"
                );
            }
        }
    }

    #[test]
    fn two_mnemonics_never_share_a_name() {
        // The assembler resolves a mnemonic by its spelling, so a collision
        // would silently make one of the two unreachable.
        let mut seen: Vec<(&str, Mnemonic)> = Vec::new();
        for page in [&OPCODES, &OPCODES_PAGE2, &OPCODES_PAGE3] {
            for info in page {
                let Some(name) = info.mnemonic.name() else {
                    continue;
                };
                if let Some(&(_, other)) = seen.iter().find(|(n, _)| *n == name) {
                    assert_eq!(other, info.mnemonic, "{name} names two mnemonics");
                } else {
                    seen.push((name, info.mnemonic));
                }
            }
        }
    }

    #[test]
    fn unimplemented_opcodes_are_illegal() {
        // $CF would be "STU immediate", which on real silicon writes the low
        // byte of U over the low byte of its own operand and sets flags out
        // of whatever ran before it. That is not an alias of anything, so it
        // stays illegal; see `ALIASES` for the eleven that are.
        assert!(!OPCODES[0xCF].is_implemented());
        assert!(
            !OPCODES[0x02].is_implemented(),
            "$02 is NEG or COM, by carry"
        );
        assert!(!OPCODES[0x4E].is_implemented(), "$4E is CLRA sparing carry");
    }

    /// Every alias carries exactly the entry its twin carries: the same
    /// mnemonic, the same addressing mode and the same cycle count. That is
    /// what "exact alias" means, and it is why the disassembler needs no
    /// second spelling for them.
    #[test]
    fn an_alias_has_the_entry_of_the_opcode_it_aliases() {
        for (alias, documented) in ALIASES {
            let (a, d) = (OPCODES[alias as usize], OPCODES[documented as usize]);
            assert!(
                d.is_implemented(),
                "{documented:#04X} is the documented one"
            );
            assert_eq!(a.mnemonic, d.mnemonic, "{alias:#04X} vs {documented:#04X}");
            assert_eq!(a.mode, d.mode, "{alias:#04X} vs {documented:#04X}");
            assert_eq!(a.cycles, d.cycles, "{alias:#04X} vs {documented:#04X}");
        }
    }

    /// The list is eleven distinct opcodes, none of them a documented one:
    /// an alias pointing at an alias, or at itself, would make the test
    /// above pass while proving nothing.
    #[test]
    fn the_aliases_are_distinct_and_none_of_them_is_a_documented_opcode() {
        let mut seen = [false; 256];
        for (alias, documented) in ALIASES {
            assert!(!seen[alias as usize], "{alias:#04X} is listed twice");
            seen[alias as usize] = true;
            assert!(
                ALIASES.iter().all(|&(a, _)| a != documented),
                "{documented:#04X} is itself an alias"
            );
        }
    }

    #[test]
    fn the_transfer_group_is_where_the_datasheet_puts_it() {
        // MC6809 datasheet, the instruction-set tables. The cycle counts are
        // the interesting half: EXG costs two more than TFR because it writes
        // twice, and MUL's eleven are the most any inherent instruction takes.
        for (opcode, mnemonic, mode, cycles) in [
            (0x19u8, Mnemonic::Daa, AddrMode::Inherent, 2u8),
            (0x1A, Mnemonic::Orcc, AddrMode::Immediate, 3),
            (0x1C, Mnemonic::Andcc, AddrMode::Immediate, 3),
            (0x1D, Mnemonic::Sex, AddrMode::Inherent, 2),
            (0x1E, Mnemonic::Exg, AddrMode::RegisterPair, 8),
            (0x1F, Mnemonic::Tfr, AddrMode::RegisterPair, 6),
            (0x3A, Mnemonic::Abx, AddrMode::Inherent, 3),
            (0x3D, Mnemonic::Mul, AddrMode::Inherent, 11),
        ] {
            let info = OPCODES[opcode as usize];
            assert_eq!(info.mnemonic, mnemonic, "opcode {opcode:#04X}");
            assert_eq!(info.mode, mode, "opcode {opcode:#04X}");
            assert_eq!(info.cycles, cycles, "opcode {opcode:#04X}");
        }
    }

    #[test]
    fn only_tfr_and_exg_take_a_register_pair() {
        let pairs: Vec<Mnemonic> = [&OPCODES, &OPCODES_PAGE2, &OPCODES_PAGE3]
            .iter()
            .flat_map(|page| page.iter())
            .filter(|info| info.mode == AddrMode::RegisterPair)
            .map(|info| info.mnemonic)
            .collect();
        assert_eq!(pairs, [Mnemonic::Exg, Mnemonic::Tfr]);
    }

    #[test]
    fn the_read_modify_write_block_is_uniform() {
        // The unusual thing about this block is that it has no exceptions:
        // eleven operations, five forms each, the same five cycle counts and
        // the same five addressing modes every time. One loop over the eleven
        // low nibbles therefore checks all 55 entries, and catches a
        // transcription slip anywhere in them.
        let forms = [
            (0x00u8, AddrMode::Direct, 6u8),
            (0x40, AddrMode::Inherent, 2),
            (0x50, AddrMode::Inherent, 2),
            (0x60, AddrMode::Indexed, 6),
            (0x70, AddrMode::Extended, 7),
        ];
        for low in [0x0u8, 0x3, 0x4, 0x6, 0x7, 0x8, 0x9, 0xA, 0xC, 0xD, 0xF] {
            for (high, mode, cycles) in forms {
                let opcode = high | low;
                let info = OPCODES[opcode as usize];
                assert!(info.is_implemented(), "opcode {opcode:#04X} is missing");
                assert_eq!(info.mode, mode, "opcode {opcode:#04X}");
                assert_eq!(info.cycles, cycles, "opcode {opcode:#04X}");
            }
        }
    }

    #[test]
    fn the_holes_in_the_read_modify_write_block_stay_illegal() {
        // $x2 and $xB are undocumented instructions of their own — a NEG or a
        // COM by the carry, and a DEC with a carry rule — and neither is
        // implemented. $x1 and $x5 are the two that are, because they are
        // aliases and not instructions; `ALIASES` says why. $xE is JMP, a
        // real instruction but not part of this block.
        for low in [0x2u8, 0xB] {
            for high in [0x00u8, 0x40, 0x50, 0x60, 0x70] {
                let opcode = high | low;
                assert!(
                    !OPCODES[opcode as usize].is_implemented(),
                    "opcode {opcode:#04X} is undocumented and must stay illegal"
                );
            }
        }
        // $4E and $5E clear an accumulator on real silicon while leaving C
        // alone — a different instruction from CLRA/CLRB at $4F/$5F, and one
        // we do not implement.
        assert!(!OPCODES[0x4E].is_implemented());
        assert!(!OPCODES[0x5E].is_implemented());
        assert_eq!(OPCODES[0x4F].mnemonic, Mnemonic::Clra);
        assert_eq!(OPCODES[0x5F].mnemonic, Mnemonic::Clrb);
        // And $xE is JMP, from the subroutine group.
        assert_eq!(OPCODES[0x0E].mnemonic, Mnemonic::Jmp);
        assert_eq!(OPCODES[0x6E].mnemonic, Mnemonic::Jmp);
        assert_eq!(OPCODES[0x7E].mnemonic, Mnemonic::Jmp);
    }

    #[test]
    fn the_b_form_of_a_read_modify_write_sits_0x10_above_the_a_form() {
        // The same property the 8-bit block has between $8x and $Cx, at a
        // smaller stride: $50 is NEGB to $40's NEGA.
        for low in [0x0u8, 0x3, 0x4, 0x6, 0x7, 0x8, 0x9, 0xA, 0xC, 0xD, 0xF] {
            let a = OPCODES[(0x40 | low) as usize];
            let b = OPCODES[(0x50 | low) as usize];
            assert_eq!(a.mode, b.mode, "low nibble {low:#X}");
            assert_eq!(a.cycles, b.cycles, "low nibble {low:#X}");
            // The spellings differ by exactly their last letter.
            let (a_name, b_name) = (a.mnemonic.name().unwrap(), b.mnemonic.name().unwrap());
            assert_eq!(&a_name[..a_name.len() - 1], &b_name[..b_name.len() - 1]);
            assert!(a_name.ends_with('A') && b_name.ends_with('B'));
        }
    }

    #[test]
    fn both_prefixes_are_registered() {
        assert_eq!(OPCODES[0x10].mnemonic, Mnemonic::Prefix);
        assert_eq!(OPCODES[0x11].mnemonic, Mnemonic::Prefix);
    }

    #[test]
    fn a_prefix_costs_no_cycles_of_its_own() {
        // The page 2 and 3 counts already include the prefix fetch, so
        // charging for `$10` or `$11` as well would double-count it.
        assert_eq!(OPCODES[0x10].cycles, 0);
        assert_eq!(OPCODES[0x11].cycles, 0);
    }

    #[test]
    fn the_three_software_interrupts_live_on_three_pages() {
        // Same low byte, three different tables. SWI2 and SWI3 pay one extra
        // cycle for their prefix fetch.
        assert_eq!(OPCODES[0x3F].mnemonic, Mnemonic::Swi);
        assert_eq!(OPCODES[0x3F].cycles, 19);
        assert_eq!(OPCODES_PAGE2[0x3F].mnemonic, Mnemonic::Swi2);
        assert_eq!(OPCODES_PAGE2[0x3F].cycles, 20);
        assert_eq!(OPCODES_PAGE3[0x3F].mnemonic, Mnemonic::Swi3);
        assert_eq!(OPCODES_PAGE3[0x3F].cycles, 20);
    }

    #[test]
    fn datasheet_stack_and_subroutine_cycle_counts() {
        // The base counts; PSHS/PULS add one per byte and RTI adds nine when
        // the stacked CC has E set.
        let cases = [
            (0x0Eu8, 3), // JMP direct
            (0x6E, 3),   // JMP indexed
            (0x7E, 4),   // JMP extended
            (0x8D, 7),   // BSR
            (0x17, 9),   // LBSR
            (0x9D, 7),   // JSR direct
            (0xAD, 7),   // JSR indexed
            (0xBD, 8),   // JSR extended
            (0x39, 5),   // RTS
            (0x34, 5),   // PSHS
            (0x35, 5),   // PULS
            (0x36, 5),   // PSHU
            (0x37, 5),   // PULU
            (0x3B, 6),   // RTI, short form
            // The two "at least" counts of Table 8: CWAI ≥20, SYNC ≥4. The
            // table holds the floor; the waiting itself is charged one cycle
            // per step by the dispatcher.
            (0x3C, 20), // CWAI
            (0x13, 4),  // SYNC
        ];
        for (opcode, cycles) in cases {
            assert_eq!(OPCODES[opcode as usize].cycles, cycles, "{opcode:#04X}");
        }
    }

    #[test]
    fn the_branch_conditions_line_up_across_the_two_pages() {
        // Short `$2x` and long `$10 $2x` encode the same condition in the same
        // low nibble. Only `$20` differs: the unconditional long branch lives
        // on page 1 as `$16`.
        for low in 0x1u8..=0xF {
            let short = OPCODES[0x20 + low as usize];
            let long = OPCODES_PAGE2[0x20 + low as usize];
            assert!(short.is_implemented(), "short {low:#X}");
            assert!(long.is_implemented(), "long {low:#X}");
            assert_eq!(short.mode, AddrMode::Relative8);
            assert_eq!(long.mode, AddrMode::Relative16);
        }
        assert!(
            !OPCODES_PAGE2[0x20].is_implemented(),
            "$10 $20 does not exist"
        );
        assert_eq!(OPCODES[0x16].mnemonic, Mnemonic::Lbra);
    }

    #[test]
    fn datasheet_branch_cycle_counts() {
        // Short branches: 3, taken or not. Long conditional: 5, the sixth
        // cycle being added by the dispatcher when taken. LBRA: a flat 5.
        for low in 0x0u8..=0xF {
            assert_eq!(OPCODES[0x20 + low as usize].cycles, 3, "short {low:#X}");
        }
        for low in 0x1u8..=0xF {
            assert_eq!(
                OPCODES_PAGE2[0x20 + low as usize].cycles,
                5,
                "long {low:#X}"
            );
        }
        assert_eq!(OPCODES[0x16].cycles, 5);
    }

    #[test]
    fn store_has_no_immediate_form() {
        // $87 and $C7 would be "STA immediate" and "STB immediate" if the
        // regular pattern held. It does not: they are undocumented opcodes.
        assert!(!OPCODES[0x87].is_implemented());
        assert!(!OPCODES[0xC7].is_implemented());
        // The 16-bit block has the same hole in the same place: $8F, $CF and
        // their page 2 twins would be "STX/STU/STY/STS immediate".
        assert!(!OPCODES[0x8F].is_implemented());
        assert!(!OPCODES[0xCF].is_implemented());
        assert!(!OPCODES_PAGE2[0x8F].is_implemented());
        assert!(!OPCODES_PAGE2[0xCF].is_implemented());
    }

    #[test]
    fn datasheet_16_bit_cycle_counts() {
        // MC6809 datasheet, 16-bit block. The four modes sit $10 apart, so
        // each row below is one instruction across immediate, direct, indexed
        // and extended -- the stores starting at direct, having no immediate
        // form.
        //
        // Loads: 3 / 5 / 5+ / 6. Stores: 5 / 5+ / 6. Arithmetic and the
        // compares: 4 / 6 / 6+ / 7.
        let rows: &[(&[OpInfo; 256], u8, &[u8])] = &[
            (&OPCODES, 0x8E, &[3, 5, 5, 6]),       // LDX
            (&OPCODES, 0xCC, &[3, 5, 5, 6]),       // LDD
            (&OPCODES, 0xCE, &[3, 5, 5, 6]),       // LDU
            (&OPCODES, 0x9F, &[5, 5, 6]),          // STX, from direct
            (&OPCODES, 0xDD, &[5, 5, 6]),          // STD
            (&OPCODES, 0xDF, &[5, 5, 6]),          // STU
            (&OPCODES, 0x83, &[4, 6, 6, 7]),       // SUBD
            (&OPCODES, 0xC3, &[4, 6, 6, 7]),       // ADDD
            (&OPCODES, 0x8C, &[4, 6, 6, 7]),       // CMPX
            (&OPCODES_PAGE2, 0x8E, &[4, 6, 6, 7]), // LDY
            (&OPCODES_PAGE2, 0xCE, &[4, 6, 6, 7]), // LDS
            (&OPCODES_PAGE2, 0x9F, &[6, 6, 7]),    // STY
            (&OPCODES_PAGE2, 0xDF, &[6, 6, 7]),    // STS
            (&OPCODES_PAGE2, 0x83, &[5, 7, 7, 8]), // CMPD
            (&OPCODES_PAGE2, 0x8C, &[5, 7, 7, 8]), // CMPY
            (&OPCODES_PAGE3, 0x83, &[5, 7, 7, 8]), // CMPU
            (&OPCODES_PAGE3, 0x8C, &[5, 7, 7, 8]), // CMPS
        ];
        for (table, base, counts) in rows {
            for (i, want) in counts.iter().enumerate() {
                let opcode = *base as usize + 0x10 * i;
                let info = table[opcode];
                assert!(info.is_implemented(), "opcode {opcode:#04X} is missing");
                assert_eq!(info.cycles, *want, "opcode {opcode:#04X}");
            }
        }

        // The four LEA: indexed only, 4 cycles plus the postbyte's own cost.
        for (opcode, info) in OPCODES.iter().enumerate().skip(0x30).take(4) {
            assert_eq!(info.cycles, 4, "opcode {opcode:#04X}");
            assert_eq!(info.mode, AddrMode::Indexed, "opcode {opcode:#04X}");
        }
    }

    #[test]
    fn a_page_2_form_costs_exactly_one_cycle_more_than_its_page_1_twin() {
        // Y is X one page up, and S is U one page up, at the very same
        // opcodes. The extra cycle is the prefix fetch and nothing else, so
        // one loop catches a transcription slip anywhere in the page 2 table.
        // CMPD against SUBD is the same relation: page 2's $83 twins page 1's.
        for (opcode, (page1, page2)) in OPCODES.iter().zip(OPCODES_PAGE2.iter()).enumerate() {
            if !page2.is_implemented() || page2.mode == AddrMode::Relative16 {
                continue; // the long branches have no page 1 twin at all
            }
            assert!(
                page1.is_implemented(),
                "page 2 {opcode:#04X} has no page 1 twin"
            );
            assert_eq!(page1.mode, page2.mode, "opcode {opcode:#04X}");
            assert_eq!(
                page2.cycles,
                page1.cycles + 1,
                "opcode {opcode:#04X}: page 2 charges {} against page 1's {}",
                page2.cycles,
                page1.cycles
            );
        }
    }

    #[test]
    fn the_page_3_compares_cost_one_more_than_their_page_1_shape() {
        // CMPU and CMPS have no page 1 twin of their own, but they share the
        // shape of every other 16-bit compare: 5 / 7 / 7+ / 8.
        for base in [0x83usize, 0x8C] {
            for (i, want) in [5u8, 7, 7, 8].iter().enumerate() {
                let opcode = base + 0x10 * i;
                assert_eq!(OPCODES_PAGE3[opcode].cycles, *want, "opcode {opcode:#04X}");
            }
        }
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
