//! The tools for people who use the emulator rather than build it: the
//! converters between what the Thomson TO7/70 kept on a cassette and what
//! today's machines keep.
//!
//! - [`wav`] decodes a recorded cassette, a `.wav`, into the bytes on the tape,
//!   for `wav-to-k7`.
//! - [`k7_to_bas`] decides which file each BASIC program on a `.k7` goes to.
//! - [`bas_to_k7`] decides the name a program's tape carries.
//! - [`img_to_k7`] brings a picture down to what the screen can show and writes
//!   the tape that draws it.
//!
//! Each module is the decisions and none of the plumbing; `main.rs` reads and
//! writes the files. What the project's own tests are built on — the MAME
//! corpus, the boot comparison, the probes — is `to7-dev-tools`, and none of it
//! is here: nothing in this crate depends on it.
//!
//! This crate is not `no_std`: it is a tool and may take dependencies freely.

pub mod bas_to_k7;
pub mod img_to_k7;
pub mod k7_to_bas;
pub mod wav;
