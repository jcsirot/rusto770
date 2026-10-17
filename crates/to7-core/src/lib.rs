//! The TO7/70 around the CPU: the memory map and its peripherals.
//!
//! `m6809` knows nothing about this machine and talks to it only through
//! [`m6809::Bus`]; this crate is what answers. The ROMs and the cartridge arrive as
//! bytes and nothing here opens a file. Design notes and open questions are in
//! `docs/to7-core.md`.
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
//! # Modules
//!
//! * [`machine`]: the memory map and the [`Machine`] that answers the CPU.
//! * [`clock`]: [`System`], which owns the CPU and the machine and advances the
//!   peripherals by what each instruction cost.
//! * [`mc6846`], [`pia`]: the timer and port chip, and the two PIAs.
//! * [`frame`], [`video`]: the beam and the 50 Hz signal, and the picture of
//!   palette indices computed from video RAM.
//! * [`keyboard`], [`lightpen`]: the key matrix and the light pen.
//! * [`cartridge`]: the slot behind `$0000-$3FFF`.
//! * [`cassette`]: the tape, its motor and the demodulated bit.
//! * [`sound`]: the buzzer and the 6-bit DAC, mixed into samples.
//! * [`snapshot`]: save states, as values; the file format is `to7-files`'.
//! * [`regions`]: the memory map as a table.
//!
//! Reads of an unbuilt peripheral return zero.

pub mod cartridge;
pub mod cassette;
pub mod clock;
pub mod frame;
pub mod keyboard;
pub mod lightpen;
pub mod machine;
pub mod mc6846;
pub mod pia;
pub mod regions;
pub mod snapshot;
pub mod sound;
pub mod video;

pub use cartridge::{Cartridge, CartridgeError};
pub use cassette::{Cassette, Tape};
pub use clock::{Clocked, System};
pub use frame::{Point, Timing};
pub use keyboard::{Key, Keyboard};
pub use lightpen::LightPen;
pub use machine::{MC6846_ROM_LEN, MONITOR_LEN, Machine};
pub use mc6846::Mc6846;
pub use pia::Pia;
pub use regions::{Chip, Kind, REGIONS, Region, Rom, region_of};
pub use snapshot::{Fingerprint, Snapshot, SnapshotError};
pub use video::{Frame, HEIGHT, WIDTH};
