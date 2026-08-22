//! A small 6809 assembler, for writing `m6809` tests in assembly.
//!
//! This is a **test tool**, not a product. It exists because a program-shaped
//! CPU test written as hex is two independent claims — the bytes, and the
//! comment saying what they mean — with nothing confronting them:
//!
//! ```text
//! &[0xD6, 0x01, 0xDB, 0x03, 0x96, 0x00, 0x99, 0x02]   // what does it do?
//! ```
//!
//! So it optimises for readable tests and for error messages that point at a
//! column, and it deliberately refuses everything a real assembler would
//! offer: no expressions, no macros, no conditional assembly, no includes.
//!
//! # Example
//!
//! ```
//! # use m6809::{Bus, Cpu, FlatBus};
//! let program = asm6809::assemble(
//!     r"
//!         org   $1000
//!         lda   #$00
//!         ldb   #$04
//! loop:   adda  ,x+
//!         subb  #$01
//!         bne   loop
//! done:
//! ",
//! )
//! .unwrap();
//!
//! let mut bus = FlatBus::new();
//! program.load(&mut bus);
//! let mut cpu = Cpu::new();
//! cpu.pc = program.origin();
//! let done = program.symbol("done").unwrap();
//! assert_eq!(done, 0x100A);
//! ```
//!
//! # Syntax
//!
//! ```text
//!         org   $1000
//!         lda   #$42        ; a comment
//! label:  ldb   <$34        ; forced direct
//!         sta   >$1234      ; forced extended
//!         adda  ,x+
//!         ldx   [$3000]
//!         jsr   subroutine
//!         pshs  a,b,x
//!         fcb   $01,$02
//!         fdb   $1234
//!         rmb   16
//! ```
//!
//! * **A label must end with a colon.** Classic 6809 assemblers use column 1
//!   instead, but this source lives inside indented Rust string literals where
//!   column 1 means nothing.
//! * `;` starts a comment, to the end of the line.
//! * Numbers are `$` hex, `%` binary, or bare decimal, with an optional
//!   leading `-`.
//! * **There are no expressions.** `label+2` is an error, not a feature.
//! * Mnemonics and register names are case-insensitive; labels are
//!   case-sensitive.
//! * The pseudo-ops are `ORG`, `FCB`, `FDB` and `RMB`. There are no others.
//! * Inside an indexed operand, `a`, `b` and `d` always name accumulators,
//!   never labels.
//!
//! # Sizing
//!
//! The assembler **never guesses a size from a symbol**. It takes the widest
//! form and you make it smaller explicitly, which keeps assembly a single
//! deterministic pass over sizes:
//!
//! | Written | Result |
//! |---|---|
//! | `lda $1234` | extended |
//! | `lda <$34` | direct |
//! | `lda >$34` | extended |
//! | `lda 5,x` (literal) | smallest that fits: 5-bit, else 8-bit, else 16-bit |
//! | `lda sym,x` (symbol) | 16-bit offset |
//! | `lda <sym,x` | 8-bit offset, range-checked in pass 2 |
//! | `lda sym,pcr` | 16-bit |
//! | `lda <sym,pcr` | 8-bit, range-checked |
//!
//! # What it can assemble
//!
//! Opcode selection is a reverse lookup of [`m6809::OPCODES`] and its two
//! prefixed pages, so **the assembler can only emit instructions the emulator
//! implements**. `leax ,x` is an unknown mnemonic today rather than two bytes
//! that trap at run time, and the day `LEAX` reaches the dispatcher the
//! assembler gains it for free.

mod encode;
mod error;
mod lexer;
mod parser;
mod syntax;
mod table;

pub use error::Error;
pub use syntax::{
    AddrForce, Body, IndexedForm, IndexedOperand, Label, OffsetSize, Operand, Statement, Value,
};

use m6809::Bus;

/// Assembles a source file.
pub fn assemble(source: &str) -> Result<Assembled, Error> {
    let statements = parser::parse(source)?;
    let program = encode::encode(&statements)?;
    Ok(Assembled { program })
}

/// Parses without assembling.
///
/// The [`Statement`] type is the crate's middle form: a disassembler will
/// eventually produce it from bytes and print it back out, so parsing alone is
/// worth exposing.
pub fn parse(source: &str) -> Result<Vec<Statement>, Error> {
    parser::parse(source)
}

/// An assembled program: bytes, where they go, and what the labels mean.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assembled {
    program: encode::Program,
}

impl Assembled {
    /// Writes the program into memory. This is the usual entry point.
    pub fn load(&self, bus: &mut impl Bus) {
        for segment in &self.program.segments {
            for (i, byte) in segment.bytes.iter().enumerate() {
                bus.write(segment.addr.wrapping_add(i as u16), *byte);
            }
        }
    }

    /// The address a label stands for. Labels are case-sensitive.
    #[must_use]
    pub fn symbol(&self, name: &str) -> Option<u16> {
        self.program.symbols.get(name).copied()
    }

    /// Where assembly started: the first `ORG`, or `$0000` if there is none.
    #[must_use]
    pub const fn origin(&self) -> u16 {
        self.program.origin
    }

    /// The bytes of the program, for the single-segment case.
    ///
    /// # Panics
    ///
    /// If the program has more than one segment. `ORG` and `RMB` are what
    /// splits it; use [`Self::load`] for those.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        match self.program.segments.as_slice() {
            [] => &[],
            [only] => &only.bytes,
            many => panic!(
                "the program has {} segments — use `load` instead of `bytes`",
                many.len()
            ),
        }
    }

    /// Each contiguous run of bytes, as `(address, bytes)`.
    #[must_use]
    pub fn segments(&self) -> Vec<(u16, &[u8])> {
        self.program
            .segments
            .iter()
            .map(|s| (s.addr, s.bytes.as_slice()))
            .collect()
    }
}
