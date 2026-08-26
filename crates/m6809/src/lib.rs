//! Motorola MC6809 / MC6809E CPU emulation.
//!
//! This crate knows nothing about the TO7/70 or any other machine: it talks to
//! the outside world only through the [`Bus`] trait. That is deliberate — it
//! makes the CPU testable on its own, and it forces the memory interface to be
//! explicit.
//!
//! # Layout
//!
//! * [`alu`] — the arithmetic and logic unit, pure and stateless.
//! * [`bus`] — the [`Bus`] trait and a flat memory for tests.
//! * [`flags`] — the condition code register.
//! * [`indexed`] — indexed mode decoding, pure and stateless.
//! * [`cpu`] — the CPU state and effective address computation.
//! * [`opcodes`] — the opcode table, as data.
//! * [`stack`] — the push/pull register set and its stacking order.
//! * [`transfer`] — the `TFR` / `EXG` register-pair postbyte, pure.
//! * [`exec`] — the dispatcher and the instructions themselves.
//!
//! # Status
//!
//! **The CPU is complete**: 268 opcodes across the three pages.
//! Address decoding, `NOP`, `LDA`/`LDB`, `STA`/`STB`, and `ADD`, `ADC`,
//! `SUB`, `SBC`, `CMP`, `AND`, `BIT`, `OR`, `EOR` on both accumulators in all
//! four modes; every branch, short and long; the whole stack and subroutine
//! group — `JMP`, `JSR`, `BSR`, `LBSR`, `RTS`, `PSHS`/`PULS`/`PSHU`/`PULU`,
//! `RTI`, `SWI`/`SWI2`/`SWI3`, `CWAI` and `SYNC`; the whole 16-bit block —
//! `LDD`/`LDX`/`LDY`/`LDU`/`LDS` and their stores, `ADDD`, `SUBD`, the five
//! 16-bit compares, and `LEAX`/`LEAY`/`LEAS`/`LEAU`; the whole
//! read-modify-write block — `NEG`, `COM`, `LSR`, `ROR`, `ASR`, `ASL`, `ROL`,
//! `DEC`, `INC`, `TST` and `CLR`; and the transfers and odd ones — `TFR`,
//! `EXG`, `ANDCC`, `ORCC`, `ABX`, `MUL`, `SEX` and `DAA`.
//!
//! Everything left is undocumented and traps as [`Trap::IllegalOpcode`]. A
//! `TFR` or `EXG` whose postbyte mixes register widths, or names one of the
//! six undefined codes, traps as [`Trap::IllegalRegisterPair`] — the opcode is
//! legal there, only its operand is not.
//!
//! The three hardware lines are there too. A machine drives them through
//! [`Bus::nmi`], [`Bus::firq`] and [`Bus::irq`], which [`Cpu::step`] samples
//! between instructions: `NMI` edge-triggered and inhibited until the first
//! `LDS`, `FIRQ` and `IRQ` level-triggered and masked by `F` and `I`. `CWAI`
//! and `SYNC` wake from them, the first without stacking a second frame and
//! the second without vectoring at all when the interrupt is masked.
//!
//! # Example
//!
//! ```
//! use m6809::{Bus, Cpu, FlatBus};
//!
//! let mut bus = FlatBus::new();
//! let mut cpu = Cpu::new();
//!
//! // LDA ,X++  ->  postbyte $81
//! bus.load(0x0100, &[0x81]);
//! bus.load(0x2000, &[0x42]);
//! cpu.pc = 0x0100;
//! cpu.x = 0x2000;
//!
//! let ea = cpu.ea_indexed(&mut bus);
//! assert_eq!(ea, 0x2000); // the address is the one from before the increment
//! assert_eq!(cpu.x, 0x2002); // and X has indeed moved on by two
//! assert_eq!(bus.read(ea), 0x42);
//! ```

#![cfg_attr(not(feature = "std"), no_std)]

pub mod alu;
pub mod bus;
pub mod cpu;
pub mod exec;
pub mod flags;
pub mod indexed;
pub mod opcodes;
pub mod stack;
pub mod transfer;

pub use alu::{Alu8, Alu16};
pub use bus::Bus;
#[cfg(feature = "std")]
pub use bus::FlatBus;
pub use cpu::{Cpu, CpuState, vectors};
pub use exec::{Step, StepKind, Trap};
pub use flags::Ccr;
pub use indexed::{IndexMode, IndexReg, Indexed};
pub use opcodes::{
    AddrMode, MemMode, Mnemonic, OPCODES, OPCODES_PAGE2, OPCODES_PAGE3, OpInfo, Page, Src8, Src16,
    lookup,
};
pub use stack::{PUSH_ORDER, RegisterSet, StackReg, StackedReg};
pub use transfer::{PairError, TransferReg};
