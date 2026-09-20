//! The files around the machine: romsets and cartridge images in, screenshots
//! out.
//!
//! # Why this is a crate and not a module
//!
//! `to7-core` opens no files, and that is an invariant rather than an
//! accident: the Thomson ROMs are not redistributable and are not in this
//! repository, so a machine that could only be built from a path could not be
//! tested at all. It takes its ROMs and its cartridge as bytes, and something
//! else has to produce them.
//!
//! For a while that something else was `to7-tools`, which was fine while it
//! was the only caller. It is not any more: `to7-desktop` needs the same two
//! ROMs, the same `.m7` images and the same PNG. Reading files is neither the
//! machine's job nor a tool's speciality, so it is here, where both can reach
//! it and neither owns it.
//!
//! # What it does not do
//!
//! It has no opinion of its own about what is legal. A romset entry is the
//! length `to7-core` declares; an image is a cartridge exactly when
//! [`to7_core::Cartridge::load`] says so. This crate reports the path in the
//! message and nothing more, so that a file rejected here would be rejected
//! by the machine too.
//!
//! [`k7`] is the newest of them and the one with the most opinions: a `.k7`
//! is a stream of blocks with a checksum, and the rule that checksum follows
//! is not in MAME at all — it was read out of BASIC 1.0's own block reader,
//! which is the program that refuses a bad one. Same division as everywhere
//! here: the file format is this crate's, the signal it becomes is
//! `to7-core`'s.
//!
//! [`basic`] handles what a `.k7` carries when it is a BASIC program, both
//! ways: the tokenised form BASIC keeps in memory back to the text `LIST`
//! prints, and a program's text stored as typing it would store it, written
//! as `SAVE` writes it. Its keyword tables are written into the code, so that
//! neither needs a ROM, and a test holds them against the cartridge when it
//! is there.
//!
//! [`screenshot`] goes the other way, and belongs with the rest for the same
//! reason: a frame written by the tools and a frame written by the frontend
//! must be the same file, or the door between the interactive world and the
//! measured one does not open.
//!
//! [`savestate`] is the file a [`to7_core::Snapshot`] becomes: a header that
//! lets a foreign, future, truncated or damaged file be told apart and
//! refused, and the snapshot inside it. `to7-core` decides what a snapshot
//! holds; this decides what its bytes look like, the same division as `.k7`
//! and the tape.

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
