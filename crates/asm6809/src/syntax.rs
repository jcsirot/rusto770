//! What one source line means, once parsed.
//!
//! This is the crate's middle type: `parse` produces it, `encode` consumes it,
//! and a disassembler will eventually produce it from bytes and print it back
//! out. Keeping it free of both text and bytes is what will let those four
//! directions share one description of an instruction.

use m6809::{IndexReg, Mnemonic, RegisterSet, TransferReg};

/// An operand's numeric part: either it is written out, or it names a label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Number(i32),
    Symbol(String),
}

/// How the source forced the size of a plain address operand.
///
/// The assembler never guesses from a symbol, so `None` and `Extended` mean
/// the same thing here: both take the widest form the mnemonic offers. `<` is
/// the only prefix that changes anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddrForce {
    /// Written bare: `lda $1234`.
    None,
    /// Written `<`: direct page.
    Direct,
    /// Written `>`: extended.
    Extended,
}

/// How the source forced the size of an indexed offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffsetSize {
    /// Not forced. A literal takes the smallest form it fits in; a symbol
    /// takes 16 bits.
    Auto,
    /// Written `<`.
    Bits8,
    /// Written `>`.
    Bits16,
}

/// The shape of an indexed operand, indirection aside.
///
/// One variant per row of the postbyte table. It mirrors [`m6809::IndexMode`],
/// but holds what was *written* rather than what was decoded: an unresolved
/// symbol, and a size that may still be up to the assembler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexedForm {
    /// `,R`
    NoOffset(IndexReg),
    /// `,R+`
    PostInc1(IndexReg),
    /// `,R++`
    PostInc2(IndexReg),
    /// `,-R`
    PreDec1(IndexReg),
    /// `,--R`
    PreDec2(IndexReg),
    /// `A,R`
    AccA(IndexReg),
    /// `B,R`
    AccB(IndexReg),
    /// `D,R`
    AccD(IndexReg),
    /// `n,R`
    Offset {
        reg: IndexReg,
        value: Value,
        size: OffsetSize,
    },
    /// `n,PCR`, where `n` is the **target address**, not the offset. The
    /// assembler subtracts the address of the next instruction, which is what
    /// makes `lda table,pcr` mean what it looks like it means.
    PcRel { value: Value, size: OffsetSize },
    /// `[n]` — this form only exists indirect.
    ExtendedIndirect(Value),
}

/// A complete indexed operand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedOperand {
    pub form: IndexedForm,
    pub indirect: bool,
}

/// Everything an instruction can be written with.
///
/// The addressing mode is *not* here: it comes out of the operand's shape plus
/// what the opcode table offers for that mnemonic. See `encode::resolve_mode`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operand {
    /// Nothing was written.
    Inherent,
    /// `#n`
    Immediate(Value),
    /// `n`, `<n` or `>n`.
    Address { value: Value, force: AddrForce },
    /// Anything with a comma or a bracket.
    Indexed(IndexedOperand),
    /// `a,b,x` — already reduced to a postbyte, because which bit means what
    /// depends on the instruction.
    Registers(RegisterSet),
    /// `a,b` after `TFR` or `EXG` — two registers, in the order written.
    ///
    /// Kept as registers rather than reduced to a postbyte, unlike
    /// [`Operand::Registers`]: the codes mean the same thing whichever of the
    /// two instructions is running, so there is nothing to resolve yet, and a
    /// disassembler wants this shape rather than a byte.
    RegisterPair {
        source: TransferReg,
        destination: TransferReg,
    },
}

/// What a line does, label aside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// A label on a line of its own, or a blank line.
    Empty,
    Instruction {
        mnemonic: Mnemonic,
        operand: Operand,
    },
    /// `ORG` — set the assembly address.
    Org(u16),
    /// `FCB` — one byte per value.
    Fcb(Vec<Value>),
    /// `FDB` — one big-endian word per value.
    Fdb(Vec<Value>),
    /// `RMB` — advance the address without emitting anything.
    Rmb(u16),
}

/// A label definition, with where it was written so a duplicate can point at
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub name: String,
    pub line: usize,
    pub column: usize,
}

/// One source line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub label: Option<Label>,
    pub body: Body,
    /// Where the mnemonic or pseudo-op starts, 1-based.
    pub line: usize,
    pub column: usize,
    /// Where the operand starts, 1-based. Errors that only surface in pass 2
    /// — an undefined symbol, a branch out of range — point here.
    pub operand_column: usize,
}
