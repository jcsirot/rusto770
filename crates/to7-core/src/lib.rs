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
//! The memory map, the video window's two pages and the MC6846 — port, timer
//! and all; both PIAs and their interrupt lines; the screen those two pages
//! describe; the cartridge slot, banks and all, see [`cartridge`]; and **a
//! clock**; and the keyboard matrix, which the machine reads and
//! [`Machine::set_key`] writes; and **the light pen**, which
//! [`Machine::set_light_pen`] aims and [`lightpen`] explains; and **the
//! cassette reader**, which [`Machine::insert_cassette`] loads and
//! [`cassette`] explains — the tape, its motor and the demodulated bit the
//! monitor's routine measures; and **the speaker**, which
//! [`Machine::enable_sound`] turns on and [`sound`] explains — the buzzer and
//! the 6-bit DAC, mixed and averaged into samples at whatever rate the
//! frontend asks for.
//!
//! # The clock, and the one `step`
//!
//! Five things now move with time: the beam, the 50 Hz signal it puts on the
//! system PIA's `CA1`, the MC6846's timer, the tape — that one only while
//! its motor line says so — and the speaker, once someone listens. They advance by catch-up at
//! instruction boundaries, and the thing that advances them is [`System`],
//! which owns the CPU as well as the machine so that neither can run without
//! the other. See [`clock`] for the model and what it approximates, and
//! [`frame`] for the geometry it is built on.
//!
//! A [`Frame`] is still computed on demand rather than scanned out by that
//! beam: nothing in the boot waits for the screen, and the beam counter the
//! gate array reports is a position, not a picture. See [`video`].
//!
//! # Save states
//!
//! [`System::snapshot`] freezes a running machine into a [`Snapshot`] and
//! [`System::restore`] puts one back, given the same ROMs and cartridge — the
//! snapshot names those by [`Fingerprint`] and never carries them. `serde`'s
//! derives are all this crate contributes; the file is `to7-files`'. See
//! [`snapshot`].
//!
//! The gaps are not hidden. Reads of an unbuilt peripheral return zero, and
//! `crates/to7-dev-tools`'s boot comparator stops at the first place where that
//! answer differs from MAME's — which names the next thing to build instead of
//! guessing at it.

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
