//! The TO7/70 around the CPU: the memory map and its peripherals.
//!
//! `m6809` knows nothing about this machine and talks to it only through
//! [`m6809::Bus`]. This crate is what answers.
//!
//! ```no_run
//! use m6809::{Bus, Cpu};
//! use to7_core::Machine;
//!
//! # let (monitor, mc6846_rom) = ([0u8; 0x1000], [0u8; 0x800]);
//! let mut machine = Machine::new(&monitor, &mc6846_rom);
//! let mut cpu = Cpu::new();
//! cpu.reset(&mut machine);
//! ```
//!
//! # It holds no files
//!
//! The ROMs arrive as bytes and nothing here opens one. The Thomson ROMs are
//! not redistributable and are not in this repository, so a crate that needed
//! them to be testable would not be testable at all.
//!
//! # How far it goes
//!
//! Milestone 1: the memory map, the video window's two pages, and the part of
//! the MC6846 that selects between them. No timer, no PIA, no gate array, no
//! video output — and nothing counts cycles but the CPU, because nothing else
//! moves yet.
//!
//! The gaps are not hidden. Reads of an unbuilt peripheral return zero, and
//! `crates/to7-tools`'s boot comparator stops at the first place where that
//! answer differs from MAME's — which names the next thing to build instead of
//! guessing at it.

pub mod machine;
pub mod mc6846;
pub mod pia;
pub mod regions;

pub use machine::{MC6846_ROM_LEN, MONITOR_LEN, Machine};
pub use mc6846::Mc6846;
pub use pia::Pia;
pub use regions::{REGIONS, Region, region_of};
