//! The boot comparison, end to end: our machine against MAME's trace.
//!
//! One question, one number: **how many instructions of the TO7/70 monitor's
//! boot do we execute identically to MAME before diverging?** That number is
//! the progress meter for the emulator, and the point where it stops says what
//! to build next — if we diverge because the monitor read `$E7C3`, the MC6846
//! is what is missing.
//!
//! # The first instruction is nobody's
//!
//! MAME does not trace the first instruction it executes after the debugger
//! lets it go. The RESET vector of the `to770` romset is `$F98D`, and the
//! first line of a boot trace is `$F98F` with `B` already loaded — the `LDB
//! #$60` at `$F98D` ran untraced. So our side drops its first instruction too.
//! Without that the two traces are offset by one line from the very start and
//! every comparison after it is meaningless.
//!
//! This is a fact about the capture, checked against a real trace, not a
//! guess: [`FIRST_UNTRACED`] is where it is written down.

use std::path::Path;

use m6809::{Cpu, Trap};

use crate::compare::{self, Outcome};
use crate::romset;
use crate::run::{Trace, Watched};
use crate::trace;

/// The argument MAME's `gtime` takes.
///
/// Named after the command rather than after a unit, because the unit is not
/// one this project can justify: see [`debugscript`]. A capture is identified
/// by the cycle count it ends at.
pub type Gtime = u32;

/// The `gtime` that reproduces the committed boot score.
///
/// The capture it produces ends at 1 280 008 cycles, 312 287 instructions in.
/// Raise it when there is something past that worth comparing; the score is a
/// floor bounded by this number, not by the emulator.
pub const DEFAULT_GTIME: Gtime = 500;

/// How many instructions of ours MAME's trace does not contain.
///
/// One: the instruction the debugger was stopped on when the trace was armed.
/// See the module docs.
pub const FIRST_UNTRACED: usize = 1;

/// A boot comparison and how our machine ended it.
#[derive(Debug)]
pub struct BootRun {
    pub outcome: Outcome,
    /// What stopped our machine, if a trap did. An illegal opcode here almost
    /// always means the CPU went astray earlier, not that the opcode matters.
    pub trap: Option<Trap>,
    /// Whether our machine stopped on a `CWAI` or a `SYNC` with nothing to
    /// wake it. The stand-in has no interrupt source at all, so this says
    /// "the monitor is waiting for hardware we have not built".
    pub stalled: bool,
}

/// Runs the stand-in against a MAME boot trace and reports how far they agree.
///
/// # Errors
///
/// If the romset or the trace cannot be read, or a line of the trace that
/// looks like a trace line does not parse.
pub fn compare_against(
    romset: &Path,
    trace_file: &Path,
) -> Result<BootRun, Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(trace_file)
        .map_err(|e| format!("{}: {e}", trace_file.display()))?;
    // A boot trace logs no scratch window: comparing a boot is about
    // registers, and a memory error reaches a register quickly enough.
    let reference = trace::parse(&text, 0)?;

    let roms = romset::load(romset)?;
    let mut bus = Watched::new(to7_core::Machine::new(&roms.monitor, &roms.mc6846));
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);

    // Never more instructions than the reference can account for: our machine
    // may well be in a loop MAME never entered, and there is nothing to
    // compare past the end of the reference anyway.
    let limit = reference.len() + FIRST_UNTRACED;
    let mut ours = Trace::new(&mut cpu, &mut bus, limit);
    let outcome = compare::compare(ours.by_ref().skip(FIRST_UNTRACED), reference);
    let trap = ours.trap();
    let stalled = ours.stalled();

    Ok(BootRun {
        outcome,
        trap,
        stalled,
    })
}

/// The debugger script that captures MAME's side.
///
/// The monitor **must run** — that is the whole point — so unlike the corpus
/// scripts this one sets nothing, pokes nothing and hijacks no `PC`. It arms
/// the trace, lets the machine run, and quits.
///
/// # Why the bound is `gtime` and not a cycle count
///
/// A capture ought to be bounded by cycles: cycles are exact, they are what
/// the trace carries, and they require knowing no clock. MAME's `go` takes an
/// optional condition, so `go totalcycles>=1280008` should be exactly that.
///
/// **It is not, in MAME 0.281.** Measured, not assumed:
///
/// * `go totalcycles>=N` and `go pc==N` abort the command outright — the
///   script carries straight on to `quit` and the trace comes out empty. Any
///   condition containing `=` does this;
/// * `go totalcycles>N` parses and then never fires: a run left going was
///   still going three times past its bound when it was killed;
/// * `step N` bounds by instructions instead, and single-steps at some six
///   hundred instructions a second — nine minutes for this capture.
///
/// So the bound stays `gtime`, whose argument is [`Gtime`] and whose unit this
/// project deliberately does not interpret: at the 1 MHz the `to770` driver
/// gives its `MC6809E`, 500 of them ought to be 500 000 cycles and the trace
/// ends at 1 280 008. **What identifies a capture is therefore the cycle count
/// it ends at**, which the trace states, and not the number handed to `gtime`.
///
/// `trace_file` is written in verbatim, so an absolute path is what makes the
/// capture reproducible from any working directory — MAME resolves it against
/// its own, which is not ours.
#[must_use]
pub fn debugscript(trace_file: &str, gtime: Gtime) -> String {
    format!(
        "# Generated by to7-tools. Do not edit.\n\
         #\n\
         # The two commands below are the ones the README documents for typing\n\
         # by hand into `mame to770 -window -debug`. Nothing else may go in\n\
         # here: the monitor has to run untouched for the trace to mean\n\
         # anything.\n\
         #\n\
         # `gtime` rather than `go totalcycles>=...`, which MAME 0.281 will not\n\
         # take: see this generator's doc comment. The capture is identified by\n\
         # the cycle count its last line carries, not by this number.\n\
         trace {trace_file},,noloop,{{tracelog \"%d A=%02X B=%02X X=%04X Y=%04X U=%04X \
         S=%04X DP=%02X CC=%02X | \",totalcycles,a,b,x,y,u,s,dp,cc}}\n\
         gtime {gtime}\n\
         trace off\n\
         quit\n"
    )
}

/// The shell script that runs MAME over the debugscript.
#[must_use]
pub fn runner_script(script: &str, trace_file: &str) -> String {
    format!(
        "#!/bin/sh\n\
         # Generated by to7-tools. Do not edit.\n\
         #\n\
         # Captures MAME's side of the boot comparison. MAME must find the\n\
         # `to770` romset on its rompath, so MAME_HOME should be the directory\n\
         # holding mame.ini.\n\
         set -e\n\
         MAME=${{MAME:-mame}}\n\
         MAME_HOME=${{MAME_HOME:-.}}\n\
         cd \"$MAME_HOME\"\n\
         rm -f {trace_file}\n\
         \"$MAME\" to770 -window -debug -video none -sound none -nothrottle \\\n\
             -debugscript {script}\n\
         test -s {trace_file} || {{ echo \"no trace at {trace_file}\" >&2; exit 1; }}\n\
         wc -l {trace_file}\n"
    )
}
