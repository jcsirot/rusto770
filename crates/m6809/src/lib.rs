//! Motorola MC6809 / MC6809E CPU emulation.
//!
//! The CPU talks to the outside world only through the [`Bus`] trait, and
//! knows nothing about the machine around it. Design notes, approximations and
//! open questions are in `docs/m6809.md`.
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
//! # Behaviour
//!
//! [`Cpu::step`] executes one instruction, takes one interrupt, or burns one
//! wait cycle of a stopped CPU, and returns a [`Step`]. Undocumented opcodes
//! trap as [`Trap::IllegalOpcode`], except the aliases listed in
//! [`opcodes::ALIASES`]. A `TFR` or `EXG` postbyte that mixes register widths or
//! names an undefined code traps as [`Trap::IllegalRegisterPair`].
//!
//! The three interrupt lines are read through [`Bus::nmi`], [`Bus::firq`] and
//! [`Bus::irq`] between instructions. `NMI` is edge-triggered and ignored until
//! the first `LDS`; `FIRQ` and `IRQ` are level-triggered and masked by `F` and
//! `I`.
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
