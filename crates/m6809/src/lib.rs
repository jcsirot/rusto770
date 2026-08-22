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
//! * [`exec`] — the dispatcher and the instructions themselves.
//!
//! # Status
//!
//! Address decoding is complete and tested. The whole regular 8-bit block
//! runs: `NOP`, `LDA`/`LDB`, `STA`/`STB`, and `ADD`, `ADC`, `SUB`, `SBC`,
//! `CMP`, `AND`, `BIT`, `OR`, `EOR` on both accumulators in all four modes;
//! every branch, short and long; the whole stack and subroutine group —
//! `JMP`, `JSR`, `BSR`, `LBSR`, `RTS`, `PSHS`/`PULS`/`PSHU`/`PULU`, `RTI`,
//! `SWI`/`SWI2`/`SWI3`, `CWAI` and `SYNC`; and the whole 16-bit block —
//! `LDD`/`LDX`/`LDY`/`LDU`/`LDS` and their stores, `ADDD`, `SUBD`, the five
//! 16-bit compares, and `LEAX`/`LEAY`/`LEAS`/`LEAU`; and the whole
//! read-modify-write block — `NEG`, `COM`, `LSR`, `ROR`, `ASR`, `ASL`, `ROL`,
//! `DEC`, `INC`, `TST` and `CLR`. Everything else traps as
//! [`Trap::IllegalOpcode`].
//!
//! The hardware interrupt lines are not implemented yet, so nothing wakes a
//! CPU stopped by `CWAI` or `SYNC`.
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

pub use alu::{Alu8, Alu16};
pub use bus::Bus;
#[cfg(feature = "std")]
pub use bus::FlatBus;
pub use cpu::{Cpu, CpuState, vectors};
pub use exec::Trap;
pub use flags::Ccr;
pub use indexed::{IndexMode, IndexReg, Indexed};
pub use opcodes::{
    AddrMode, MemMode, Mnemonic, OPCODES, OPCODES_PAGE2, OPCODES_PAGE3, OpInfo, Page, Src8, Src16,
    lookup,
};
pub use stack::{PUSH_ORDER, RegisterSet, StackReg, StackedReg};
