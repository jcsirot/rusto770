//! The files around the machine: romsets and cartridge images in, cassette
//! images both ways, screenshots and save states out.
//!
//! * [`romset`] reads the two ROMs out of a MAME romset zip.
//! * [`cartridge`] reads a `.m7` image and checks it with
//!   [`to7_core::Cartridge::load`].
//! * [`k7`] parses a `.k7` into blocks and raw runs, builds the
//!   [`to7_core::cassette::Tape`] from it, and reads one back.
//! * [`basic`] converts a tokenised BASIC program to text and back, and
//!   writes it as a `.k7`.
//! * [`binary`] writes a binary file as a `.k7`, as `SAVEM` would.
//! * [`screenshot`] writes a [`to7_core::video::Frame`] as an indexed PNG.
//! * [`savestate`] is the file a [`to7_core::Snapshot`] becomes: a header and
//!   the snapshot.
//!
//! Nothing here decides what a legal image is: that is `to7-core`'s. The
//! design notes are in `docs/to7-files.md`, the `.k7` layout in
//! `docs/cassette.md` and the save-state layout in `docs/savestate.md`.

pub mod basic;
pub mod binary;
pub mod cartridge;
pub mod k7;
pub mod romset;
pub mod savestate;
pub mod screenshot;

pub use cartridge::Image;
pub use k7::K7;
pub use romset::Roms;
