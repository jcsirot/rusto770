//! Tools around the emulator, all of them built on MAME's `to770` driver: the
//! 6809 test corpus harvested from traces of instructions run in isolation,
//! the boot comparator that runs a machine of ours against a trace of the
//! monitor actually booting, the video RAM comparison, and the probes that put a
//! program of ours into both emulators to measure the hardware directly.
//!
//! The design notes are in `docs/to7-dev-tools.md`; the corpus pipeline is in
//! `docs/corpus-from-mame.md`, and the evidence in `docs/verification.md`.
//!
//! # The corpus
//!
//! Nothing here computes an expected 6809 result: the generator puts the CPU
//! into many states and runs many instructions, and MAME's trace records the
//! state before and after each one.
//!
//! 1. [`catalog`] says which opcodes are in scope and what each does to
//!    memory; [`case`] builds the states and operands; [`batch`] packs them
//!    into 6809 programs and debugger scripts, inside the memory map
//!    [`layout`] describes.
//! 2. MAME runs the scripts and writes traces. See the crate's `README.md`
//!    for the command line and for how long it takes.
//! 3. [`trace`] reads the trace lines, [`harvest`] pairs them with the
//!    manifests, and [`corpus`] writes the result as
//!    `corpus/<group>/<mnemonic>.json`.
//! 4. `crates/m6809/tests/corpus.rs` replays it.
//!
//! The sweep covers 262 of the 268 implemented opcodes: the 221 whose `PC`
//! continues linearly, and the 41 that move it (every branch short and long,
//! `JMP`, `JSR`, `BSR`, `LBSR` and `RTS`), which are a group of their own,
//! [`control`], with batches of their own. `RTI`, `SWI`, `SWI2`, `SWI3`, `CWAI`
//! and `SYNC` are not in it, and neither are undocumented opcodes.
//!
//! # The boot comparator
//!
//! [`boot`] ties it together: `to7-files` loads the ROMs, `to7-core` is the
//! machine, [`run`] turns any [`m6809::Bus`] into a trace of the same shape MAME
//! produces, and [`compare`] walks the two and says where they part. The score
//! is the number of instructions executed identically.
//! `crates/to7-dev-tools/tests/boot_score.rs` keeps it from going backwards.
//!
//! # The screen
//!
//! [`video`] captures MAME's copy of the sixteen kilobytes of video RAM at a
//! cycle, compares ours against it, and renders the frame `to7-core` builds;
//! `to7-files` writes the file.
//!
//! # Probes
//!
//! [`probe`] loads a 6809 program of ours into both emulators with the same
//! `b@` and `do pc =` machinery the corpus uses, and compares the buffer it
//! fills byte for byte.
//!
//! # Configurations
//!
//! A boot with a cartridge in the slot is a different program from a boot
//! without one. [`config`] names each configuration's captures apart, writes a
//! sidecar saying which image produced each, and refuses a comparison whose
//! capture came from another machine. `boot::RECORDS` holds one set of numbers
//! per configuration. A probe has no configuration: see [`probe`].
//!
//! This crate is not `no_std`: it is a tool for the project's developers and
//! nothing ships it. The converters people use are in `to7-tools`.

pub mod batch;
pub mod boot;
pub mod case;
pub mod catalog;
pub mod compare;
pub mod config;
pub mod control;
pub mod corpus;
pub mod coverage;
pub mod harvest;
pub mod layout;
pub mod pen;
pub mod probe;
pub mod rng;
pub mod run;
pub mod trace;
pub mod video;
