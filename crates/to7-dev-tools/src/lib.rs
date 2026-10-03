//! Tools around the emulator, all of them built on MAME's `to770` driver: the
//! 6809 test corpus harvested from traces of instructions run in isolation,
//! the boot comparator that runs a machine of ours against a trace of the
//! monitor actually booting, and the probes that put a program of ours into
//! both emulators to measure the hardware directly.
//!
//! # Why this exists
//!
//! There is no ready-made 6809 test suite — no `SingleStepTests` JSON set, no
//! ZEXALL equivalent. MAME has a `to770` driver with an independent 6809 core
//! and a debugger that dumps one line per instruction with the full register
//! set and a cumulative cycle counter. We drive it, harvest what comes out,
//! and freeze the result as a corpus the test suite replays with no MAME, no
//! ROM and no network.
//!
//! # The rule everything else follows from
//!
//! **The corpus is harvested, not predicted.** Nothing here computes an
//! expected 6809 result. The generator puts the CPU into many different states
//! and runs many different instructions; MAME's trace records what the state
//! actually was before and after each one. A bug in the generator therefore
//! cannot manufacture a wrong expectation — it can only mean a state was
//! tested that nobody intended to test, which is harmless, because the trace
//! says which state it really was.
//!
//! If you find yourself writing code here that predicts a 6809 result, that is
//! a wrong turn.
//!
//! # The pipeline
//!
//! 1. [`catalog`] says which opcodes are in scope and what each does to
//!    memory; [`case`] builds the states and operands; [`batch`] packs them
//!    into 6809 programs and debugger scripts, inside the memory map
//!    [`layout`] describes.
//! 2. MAME runs the scripts and writes traces. See the crate's `README.md`
//!    for the command line and for how long it takes.
//! 3. [`trace`] reads the trace lines, [`harvest`] pairs them with the
//!    manifests, and [`corpus`] writes
//!    the result as `corpus/<group>/<mnemonic>.json`.
//! 4. `crates/m6809/tests/corpus.rs` replays it.
//!
//! # The boot comparator
//!
//! A different question with the same machinery: **how many instructions of
//! the monitor's boot do we execute identically to MAME?** [`boot`] ties it
//! together — `to7-files` loads the ROMs, `to7-core` is the machine, [`run`]
//! turns any [`m6809::Bus`] into a trace of the same shape MAME produces, and
//! [`compare`] walks the two and says where they part.
//!
//! The score is the emulator's progress meter, and where it stops says what to
//! build next. `crates/to7-dev-tools/tests/boot_score.rs` keeps it from going
//! backwards.
//!
//! # The screen
//!
//! A third question, same oracle, much cheaper than a trace: **do the sixteen
//! kilobytes our machine computed equal the sixteen kilobytes MAME computed,
//! at the same cycle?** [`video`] captures MAME's copy, compares ours against
//! it, and renders the frame `to7-core` builds — `to7-files` writes the file,
//! because the picture belongs neither in the machine nor in one caller: the
//! frontend's screenshot key produces the same PNG.
//!
//! Every byte of video RAM is downstream of the memory map, the page
//! switching, the MC6846's port, both PIAs and every instruction that ran, so
//! sixteen kilobytes check a stretch of execution that would cost hundreds of
//! megabytes of trace to walk line by line.
//!
//! # Probes: a question of our own
//!
//! The three above all watch a program somebody else wrote. [`probe`] is the
//! other half: **our own 6809 program, loaded into both emulators, asking the
//! hardware a question we chose.** `asm6809` writes it, the same `b@` and
//! `do pc =` machinery the corpus uses loads it, and the buffer it fills is
//! compared byte for byte. Both sides run the same instructions, so the
//! comparison is exact — any difference at all is a real difference in the
//! machine.
//!
//! The facility is the point rather than any one measurement: the keyboard
//! matrix, the MC6846's timer modes and the cassette are all measurable this
//! way instead of taken on trust from MAME's source.
//!
//! # A measurement belongs to a machine
//!
//! Since the cartridge slot has something to put in it, none of the three
//! questions above has a single answer: the monitor hands over to the
//! cartridge, so a boot with BASIC in the slot is a different program from a
//! boot without it. [`config`] is what keeps the two apart — each
//! configuration's captures are named and stored apart, each carries a sidecar
//! saying which image produced it, and a comparison whose capture came from
//! another machine is refused rather than scored. `boot::RECORDS` holds one
//! set of numbers per configuration, and nothing computes one from another.
//!
//! A probe is the exception, and it is one by argument rather than by
//! omission: the monitor never runs and no probe reads the cartridge window,
//! so the slot cannot reach the result. See [`probe`].
//!
//! # What the sweep covers, and the gap that is a decision
//!
//! **262 of the 268 implemented opcodes**: the 221 whose `PC` continues
//! linearly, and the 41 that move it (every branch short and long, `JMP`,
//! `JSR`, `BSR`, `LBSR` and `RTS`), which are a group of their own,
//! [`control`], with batches of their own.
//!
//! The six that are out are the interrupt machinery, and that is a decision:
//! `RTI`, `SWI`, `SWI2`, `SWI3`, `CWAI` and `SYNC`. The corpus tests nothing
//! about interrupts and the harness guarantees none is ever raised, which the
//! check that discards a case that landed somewhere unplanned depends on. `SWI`
//! vectors into the monitor ROM, `CWAI` and `SYNC` wait for a line nothing will
//! assert, and `RTI` is checked byte by byte by `stack.rs` while `interrupts.rs`
//! covers all six.
//!
//! Undocumented opcodes are out by policy: they trap in `m6809`, so there is
//! nothing to compare.
//!
//! This crate is not `no_std` and never will be: it is a tool for the
//! project's developers, nothing ships it, and it may take dependencies
//! freely. The converters people use are in `to7-tools`. `m6809` is the one that
//! keeps the zero-dependency invariant.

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
