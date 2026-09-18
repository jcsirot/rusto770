//! Which opcodes the sweep covers, what group each belongs to, and what each
//! one does to memory.
//!
//! The list is derived from [`m6809::OPCODES`] and its two prefixed pages, so
//! it covers exactly the opcodes the dispatcher implements and cannot drift
//! from them. That decides *what* is tested; every expectation still comes
//! from MAME's trace.

use m6809::opcodes::ALIASES;
use m6809::{AddrMode, Mnemonic, OPCODES, OPCODES_PAGE2, OPCODES_PAGE3, OpInfo, Page};

/// One opcode in scope, with everything the generator needs to build cases for
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Op {
    pub page: Page,
    pub opcode: u8,
    pub mnemonic: Mnemonic,
    /// The assembler spelling, `"ADDA"`.
    pub name: &'static str,
    pub mode: AddrMode,
    pub group: Group,
    /// What the datasheet says this costs, before the indexed postbyte's own
    /// cost. Kept so the report can say which cycle counts MAME contradicts.
    pub cycles: u8,
}

impl Op {
    /// The prefix byte, if this opcode is on page 2 or 3.
    #[must_use]
    pub const fn prefix(self) -> Option<u8> {
        match self.page {
            Page::One => None,
            Page::Two => Some(0x10),
            Page::Three => Some(0x11),
        }
    }
}

/// The corpus is split along the same lines as the hand-written suite: each
/// group has a counterpart in `crates/m6809/tests/` covering the same
/// instructions — `loads` and `load_store.rs`, `rmw` and
/// `read_modify_write.rs`, and the four that share a name outright. So a
/// failure points at a group someone already has a mental model of, and at the
/// tests to read beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Loads,
    Arithmetic,
    Rmw,
    SixteenBit,
    Transfers,
    Stack,
}

impl Group {
    /// The directory the group's cases go in.
    #[must_use]
    pub const fn dir(self) -> &'static str {
        match self {
            Self::Loads => "loads",
            Self::Arithmetic => "arithmetic",
            Self::Rmw => "rmw",
            Self::SixteenBit => "sixteen_bit",
            Self::Transfers => "transfers",
            Self::Stack => "stack",
        }
    }

    /// Every group, so the replay test can check none went missing.
    pub const ALL: [Self; 6] = [
        Self::Loads,
        Self::Arithmetic,
        Self::Rmw,
        Self::SixteenBit,
        Self::Transfers,
        Self::Stack,
    ];
}

/// How wide the operand is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    Byte,
    Word,
}

impl Width {
    #[must_use]
    pub const fn bytes(self) -> u16 {
        match self {
            Self::Byte => 1,
            Self::Word => 2,
        }
    }
}

/// What an instruction does to the memory its addressing mode names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Nothing: an inherent instruction, an immediate operand, or a `LEA`
    /// whose postbyte is not indirect.
    None,
    Read,
    Write,
    /// `CLR` on memory reads the location before overwriting it, and so do the
    /// ten other read-modify-writes. On a TO7/70 that read is what
    /// acknowledges a PIA interrupt, which is why it is not a detail.
    ReadWrite,
}

/// The operand's width and what happens to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub width: Width,
    pub access: Access,
}

/// What each mnemonic does to a memory operand.
///
/// Written out one arm at a time rather than derived from spelling: `TST`
/// reads and never writes while `INC` does both, and `LEAX` names an address
/// without touching it at all. Those are three different answers that no
/// pattern in the name distinguishes.
///
/// [`Access::None`] here means "no memory operand in direct, indexed or
/// extended mode"; an indirect indexed postbyte still reads its pointer, and
/// the indexed generator accounts for that separately.
// One line per group of instructions that share an answer, rather than one
// arm per distinct answer. The dispatcher in `m6809` is written the same way
// and for the same reason: being able to grep for a mnemonic and land on the
// line that decides its behaviour is worth more than the repetition costs.
#[allow(clippy::match_same_arms)]
#[must_use]
pub fn shape(mnemonic: Mnemonic) -> Shape {
    use Access::{None, Read, ReadWrite, Write};
    use Mnemonic as M;
    use Width::{Byte, Word};

    let (width, access) = match mnemonic {
        // Eight-bit reads.
        M::Lda | M::Ldb | M::Adda | M::Addb | M::Adca | M::Adcb => (Byte, Read),
        M::Suba | M::Subb | M::Sbca | M::Sbcb | M::Cmpa | M::Cmpb => (Byte, Read),
        M::Anda | M::Andb | M::Bita | M::Bitb | M::Ora | M::Orb => (Byte, Read),
        M::Eora | M::Eorb | M::Tst => (Byte, Read),

        // Sixteen-bit reads.
        M::Ldd | M::Ldx | M::Ldy | M::Lds | M::Ldu => (Word, Read),
        M::Addd | M::Subd => (Word, Read),
        M::Cmpd | M::Cmpx | M::Cmpy | M::Cmpu | M::Cmps => (Word, Read),

        // Stores.
        M::Sta | M::Stb => (Byte, Write),
        M::Std | M::Stx | M::Sty | M::Sts | M::Stu => (Word, Write),

        // Read-modify-write, on memory only: the accumulator forms are
        // inherent and reach this table with no operand to describe.
        M::Neg | M::Com | M::Lsr | M::Ror | M::Asr => (Byte, ReadWrite),
        M::Asl | M::Rol | M::Dec | M::Inc | M::Clr => (Byte, ReadWrite),

        // Everything else names no memory: the inherent forms, the four `LEA`s,
        // the immediate-only `ANDCC` and `ORCC`, the register postbytes.
        _ => (Byte, None),
    };
    Shape { width, access }
}

/// Which group a mnemonic's cases go in.
fn group(name: &str) -> Group {
    match name {
        "LDA" | "LDB" | "STA" | "STB" | "LDD" | "LDX" | "LDY" | "LDS" | "LDU" | "STD" | "STX"
        | "STY" | "STS" | "STU" => Group::Loads,

        "ADDA" | "ADDB" | "ADCA" | "ADCB" | "SUBA" | "SUBB" | "SBCA" | "SBCB" | "CMPA" | "CMPB"
        | "ANDA" | "ANDB" | "BITA" | "BITB" | "ORA" | "ORB" | "EORA" | "EORB" | "ADDD" | "SUBD"
        | "CMPD" | "CMPX" | "CMPY" | "CMPU" | "CMPS" => Group::Arithmetic,

        "NEG" | "NEGA" | "NEGB" | "COM" | "COMA" | "COMB" | "LSR" | "LSRA" | "LSRB" | "ROR"
        | "RORA" | "RORB" | "ASR" | "ASRA" | "ASRB" | "ASL" | "ASLA" | "ASLB" | "ROL" | "ROLA"
        | "ROLB" | "DEC" | "DECA" | "DECB" | "INC" | "INCA" | "INCB" | "TST" | "TSTA" | "TSTB"
        | "CLR" | "CLRA" | "CLRB" => Group::Rmw,

        "LEAX" | "LEAY" | "LEAS" | "LEAU" => Group::SixteenBit,

        "PSHS" | "PULS" | "PSHU" | "PULU" => Group::Stack,

        // `TFR`, `EXG`, `ANDCC`, `ORCC`, `ABX`, `MUL`, `SEX`, `DAA` and `NOP`.
        _ => Group::Transfers,
    }
}

/// Whether an opcode's `PC` continues to the next instruction.
///
/// This is what the trampoline after each case depends on, so everything that
/// jumps, calls, returns or waits is out of scope here. They are deferred, not
/// abandoned — see the crate documentation.
fn is_linear(name: &str, mode: AddrMode) -> bool {
    if matches!(mode, AddrMode::Relative8 | AddrMode::Relative16) {
        return false; // every branch, short and long
    }
    !matches!(
        name,
        "JMP" | "JSR" | "BSR" | "LBSR" | "RTS" | "RTI" | "SWI" | "SWI2" | "SWI3" | "CWAI" | "SYNC"
    )
}

/// Every opcode the sweep covers, in page and opcode order.
#[must_use]
pub fn linear_opcodes() -> Vec<Op> {
    let mut ops = Vec::new();
    for (page, table) in [
        (Page::One, &OPCODES),
        (Page::Two, &OPCODES_PAGE2),
        (Page::Three, &OPCODES_PAGE3),
    ] {
        for (opcode, info) in table.iter().enumerate() {
            let OpInfo {
                mnemonic,
                mode,
                cycles,
            } = *info;
            // `Prefix` is not an instruction and `Illegal` is undocumented:
            // undocumented opcodes trap in `m6809` by policy, so there is
            // nothing to compare them against.
            if !info.is_implemented() || mnemonic == Mnemonic::Prefix {
                continue;
            }
            // An alias is out of scope, and not because it could not be
            // harvested. A case is written as assembly, and `asm6809` emits
            // the documented encoding for `NEG` — so a case for $01 would
            // assemble to $00 and test $00 twice. Nor would a trace add
            // anything: an alias is right exactly when it does what its twin
            // does, the twin is in the sweep, and `m6809`'s `tests/aliases.rs`
            // compares the two exhaustively rather than on sampled cases.
            if page == Page::One && ALIASES.iter().any(|&(a, _)| a == opcode as u8) {
                continue;
            }
            let name = mnemonic.name().expect("an implemented opcode has a name");
            if !is_linear(name, mode) {
                continue;
            }
            ops.push(Op {
                page,
                opcode: opcode as u8,
                mnemonic,
                name,
                mode,
                group: group(name),
                cycles,
            });
        }
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sweep_covers_every_implemented_opcode_that_does_not_jump() {
        let ops = linear_opcodes();
        assert_eq!(ops.len(), 221);
    }

    /// Not one branch, call, return or wait: the trampoline that follows every
    /// case only works when the instruction falls through to it.
    #[test]
    fn nothing_that_changes_pc_is_in_scope() {
        for op in linear_opcodes() {
            assert!(
                !matches!(op.mode, AddrMode::Relative8 | AddrMode::Relative16),
                "{} is relative",
                op.name
            );
            assert!(
                !matches!(
                    op.name,
                    "JMP" | "JSR" | "RTS" | "RTI" | "SWI" | "CWAI" | "SYNC"
                ),
                "{} is in scope and should not be",
                op.name
            );
        }
    }

    /// Every opcode lands in exactly one group, and no group is empty.
    #[test]
    fn every_group_has_opcodes() {
        let ops = linear_opcodes();
        for group in Group::ALL {
            assert!(
                ops.iter().any(|op| op.group == group),
                "{} is empty",
                group.dir()
            );
        }
    }

    /// `TST` reads and never writes, `INC` does both, and `LEAX` names an
    /// address without touching it. Three answers no naming pattern gives.
    #[test]
    fn the_shapes_that_are_easy_to_get_wrong() {
        assert_eq!(shape(Mnemonic::Tst).access, Access::Read);
        assert_eq!(shape(Mnemonic::Inc).access, Access::ReadWrite);
        assert_eq!(shape(Mnemonic::Clr).access, Access::ReadWrite);
        assert_eq!(shape(Mnemonic::Sta).access, Access::Write);
        assert_eq!(shape(Mnemonic::Leax).access, Access::None);
        assert_eq!(shape(Mnemonic::Ldd).width, Width::Word);
        assert_eq!(shape(Mnemonic::Lda).width, Width::Byte);
    }

    /// A memory-addressing opcode with no shape would be generated with no
    /// touched addresses, and a case that writes somewhere the corpus does not
    /// record fails silently. So: every direct, indexed or extended opcode
    /// must name an access.
    #[test]
    fn every_memory_addressing_opcode_says_what_it_does_to_memory() {
        for op in linear_opcodes() {
            if !matches!(
                op.mode,
                AddrMode::Direct | AddrMode::Indexed | AddrMode::Extended
            ) {
                continue;
            }
            // The four `LEA`s are the exception the type cannot express: they
            // are indexed and they touch nothing.
            if matches!(op.name, "LEAX" | "LEAY" | "LEAS" | "LEAU") {
                continue;
            }
            assert_ne!(
                shape(op.mnemonic).access,
                Access::None,
                "{} {:?} names memory and no shape says what it does with it",
                op.name,
                op.mode
            );
        }
    }
}
