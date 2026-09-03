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

use crate::compare::{self, Outcome, WindowOutcome};
use crate::config::{Configuration, Fingerprint};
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

/// What MAME's cycle counter reads when ours reads zero.
///
/// MAME charges the reset sequence and [`Cpu::reset`] charges nothing, so the
/// two counters are offset by this for ever. Deltas are what the comparison
/// uses, which is why the offset went unnoticed for three milestones; a window
/// needs it, because a window has to say *where* it sits.
///
/// **Four, not the six on MAME's first traced line.** That six is these four
/// plus the two cycles of the `LDB #$60` at the reset vector, which MAME does
/// not trace and we do not emit either. `boot_score.rs` measures the
/// difference and asserts it, so this cannot drift.
pub const MAME_RESET_CHARGE: u64 = 4;

/// What is known about one **configuration** of the machine.
///
/// # Why the record has this dimension
///
/// A cartridge boot is a different program: the monitor hands over to the
/// slot, so the instruction stream leaves the cartridge-less one almost at
/// once. A score therefore belongs to a machine, not to the emulator, and the
/// two must not be mixed — comparing a cartridge run against the empty-slot
/// trace would produce a divergence that means nothing, and writing its number
/// into the empty slot's high-water mark would destroy a real measurement.
///
/// `config::Fingerprint` is what makes the mixing impossible in practice; this
/// is what keeps the numbers apart.
#[derive(Debug, Clone, Copy)]
pub struct Record {
    /// As `config::Configuration::name` produces it.
    pub configuration: &'static str,
    /// The cartridge image, from the repository root, or `None` for the empty
    /// slot.
    pub cartridge: Option<&'static str>,
    /// MAME's trace of this configuration's boot, from the repository root.
    pub trace: &'static str,
    /// The cycle through which every instruction has been compared.
    pub verified_through: u64,
    /// Where the capture from reset ends.
    pub capture_end: u64,
    /// How many instructions of it agreed. Never goes down.
    pub min_score: usize,
}

/// Every configuration measured so far.
///
/// `boot_score.rs` walks this, skipping the ones whose inputs are not present.
pub const RECORDS: [Record; 2] = [EMPTY_SLOT_RECORD, BASIC_RECORD];

/// The machine with nothing in the slot: milestones 0 to 3.
pub const EMPTY_SLOT_RECORD: Record = Record {
    configuration: crate::config::EMPTY_SLOT,
    cartridge: None,
    trace: "work/boot.tr",
    verified_through: VERIFIED_THROUGH_CYCLE,
    capture_end: BOOT_CAPTURE_END_CYCLE,
    min_score: 312_287,
};

/// The machine with BASIC 1.0 in the slot.
///
/// A different program from the first instruction the monitor hands over on,
/// and therefore its own trace, its own capture and its own score. The numbers
/// come from the run recorded in `README.md`.
pub const BASIC_RECORD: Record = Record {
    configuration: "basic",
    cartridge: Some("roms/basic.m7"),
    trace: "work/boot-basic.tr",
    verified_through: BASIC_VERIFIED_THROUGH_CYCLE,
    capture_end: BASIC_CAPTURE_END_CYCLE,
    min_score: BASIC_MIN_SCORE,
};

/// The cycle, on our clock read in MAME's units, through which we are known to
/// agree **with an empty slot**.
///
/// **The committed high-water mark**, and the honest form of the score:
/// *verified from reset through cycle N*. A window starting past it would
/// leave a stretch nobody ever checked, so [`compare_window_against`] refuses
/// one; it moves forward when a window agrees all the way through.
///
/// | | how | through |
/// |---|---|---|
/// | milestone 2 | a capture from reset, 312 287 instructions | 1 280 008 |
/// | first window | 64 153 instructions from a save state | **1 536 009** |
pub const VERIFIED_THROUGH_CYCLE: u64 = 1_536_009;

/// Where the capture from reset ends — the part of the record a window does
/// not extend.
///
/// [`VERIFIED_THROUGH_CYCLE`] runs past it, because windows carry on from
/// there; this is what `boot_score.rs` replays.
pub const BOOT_CAPTURE_END_CYCLE: u64 = 1_280_008;

/// The same three numbers for the machine with BASIC 1.0 in the slot.
///
/// Measured the same way and on the same clock, against a capture of its own —
/// `gtime 500`, as the empty slot's was. They are separate constants rather
/// than a second value of the same one because nothing may ever compute one
/// from the other.
///
/// Milestone 4: **311 963 instructions**, the whole capture, nothing
/// diverging.
///
/// Milestone 5 took the first window of this configuration — 256 611
/// instructions from cycle 1 177 007, still nothing diverging — and it was
/// taken to answer a question rather than to raise a number: **what does the
/// monitor wait on once the menu is up?** It runs past the menu, which is
/// drawn by cycle 2 048 009, and the answer is *nothing observable*. The
/// monitor never reads the beam counters at `$E7E4-$E7E7`, never arms the
/// timer at `$E7C5-$E7C7`, writes `CRA` exactly once — `$3C`, with `CA1`'s
/// interrupt bit clear — and spends the window scanning the keyboard through
/// the system PIA inside a software delay loop, with `F` and `I` both masked.
///
/// | | how | through |
/// |---|---|---|
/// | milestone 4 | a capture from reset, 311 963 instructions | 1 280 006 |
/// | first window | 256 611 instructions from a save state | **2 201 007** |
pub const BASIC_VERIFIED_THROUGH_CYCLE: u64 = 2_201_007;
/// Where the BASIC capture from reset ends.
pub const BASIC_CAPTURE_END_CYCLE: u64 = 1_280_006;
/// How many instructions of the BASIC boot agreed.
pub const BASIC_MIN_SCORE: usize = 311_963;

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
    configuration: &Configuration,
) -> Result<BootRun, Box<dyn std::error::Error>> {
    Fingerprint::check(
        trace_file,
        &Fingerprint::sidecar_of(trace_file),
        configuration,
    )?;

    let text = std::fs::read_to_string(trace_file)
        .map_err(|e| format!("{}: {e}", trace_file.display()))?;
    // A boot trace logs no scratch window: comparing a boot is about
    // registers, and a memory error reaches a register quickly enough.
    let reference = trace::parse(&text, 0)?;

    let roms = romset::load(romset)?;
    let mut bus = Watched::new(to7_core::Machine::with_cartridge(
        &roms.monitor,
        &roms.mc6846,
        configuration.cartridge(),
    ));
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

/// The name of the save state a window starts from, without its extension.
///
/// MAME writes it under its own state directory, `sta/to770/<name>.sta`, and
/// nothing here is committed.
pub const STATE_NAME: &str = "boot-window";

/// The two debugger scripts a window needs: save the starting point, then
/// trace forward from it.
///
/// # Why a save state rather than a breakpoint
///
/// A capture from reset does not scale: the monitor spends its time in
/// two-instruction delay loops, `noloop` is mandatory, and every repetition
/// goes to disk. So a capture should start where the last one stopped — and
/// there is no way to say that to MAME directly:
///
/// * `go` takes an **address**, not a condition, so there is no cycle-bounded
///   run command;
/// * `totalcycles` in a breakpoint condition counts in some unit of its own:
///   `bp F1C3,totalcycles>1280008` armed at CPU cycle 19 400 119, some fifteen
///   times past its threshold. An unpinned unit is exactly what this project
///   refuses to build on;
/// * an unconditional breakpoint cannot reach the mark either. The last 85% of
///   milestone 2's capture visits **fifty distinct addresses**, every one of
///   them first executed by cycle 228 118: the monitor is going round a loop,
///   and no address ahead is new.
///
/// A save state has none of those problems. The first run reaches the point
/// once, saves it, and writes no trace at all; the second reloads it and
/// traces from there. The starting point becomes exactly reproducible, and it
/// composes — a window's end can be saved as the next window's start.
///
/// Two things about it are worth knowing. MAME's cycle counter **survives the
/// reload**, so a window's cycles read on the same timeline as the capture it
/// continues; and MAME does not exit after a state command, whatever the
/// script says, so the runner bounds it with `-seconds_to_run`.
#[must_use]
pub fn window_scripts(trace_file: &str, start: Gtime, length: Gtime) -> (String, String) {
    let save = format!(
        "# Generated by to7-tools. Do not edit.\n\
         #\n\
         # Run to the window's starting point and save it. No trace: this run\n\
         # covers ground already verified, and writing it to disk is the cost\n\
         # windowing exists to avoid.\n\
         gtime {start}\n\
         statesave {STATE_NAME}\n\
         quit\n"
    );

    let trace = format!(
        "# Generated by to7-tools. Do not edit.\n\
         #\n\
         # Reload the starting point and trace forward from it. The cycle\n\
         # counter survives the reload, so these lines carry the same clock as\n\
         # the capture this window continues.\n\
         stateload {STATE_NAME}\n\
         trace {trace_file},,noloop,{{tracelog \"%d A=%02X B=%02X X=%04X Y=%04X U=%04X \
         S=%04X DP=%02X CC=%02X | \",totalcycles,a,b,x,y,u,s,dp,cc}}\n\
         gtime {length}\n\
         trace off\n\
         traceflush\n\
         quit\n"
    );

    (save, trace)
}

/// The shell script that runs both halves of a window capture.
///
/// # Why it kills MAME rather than letting it quit
///
/// **MAME does not exit after a state command.** The script's `quit` is
/// ignored, the machine sits stopped at the debugger prompt, and because
/// emulated time no longer advances, `-seconds_to_run` can never fire either.
/// Both were tried.
///
/// So each run is stopped once it has produced what it was for: the state file
/// for the first, a trace that has stopped growing for the second. Neither
/// affects what is captured — `gtime` and `trace off` decide that, and
/// `traceflush` has written it before the process is touched.
///
/// The kill goes to the process *group*: `$MAME` is usually a shell wrapper,
/// and killing the wrapper leaves the emulator running at full tilt. That
/// happened, went unnoticed for eleven minutes, and made every measurement
/// taken meanwhile slower than it should have been.
#[must_use]
pub fn window_runner(
    save_script: &str,
    trace_script: &str,
    trace_file: &str,
    cartridge: Option<&str>,
) -> String {
    let cart = crate::config::mame_cart_argument(cartridge);
    format!(
        "#!/bin/sh\n\
         # Generated by to7-tools. Do not edit.\n\
         #\n\
         # Captures a window of MAME's boot, in two runs: one to reach the\n\
         # starting point and save it, one to trace forward from there.\n\
         #\n\
         # MAME must find the `to770` romset on its rompath, so MAME_HOME\n\
         # should be the directory holding mame.ini. The state file lands in\n\
         # MAME's own state directory and is not committed.\n\
         #\n\
         # MAME will not exit after a state command, so each run is stopped\n\
         # once it has produced what it was for. See `boot::window_runner`.\n\
         set -e\n\
         set -m\n\
         MAME=${{MAME:-mame}}\n\
         MAME_HOME=${{MAME_HOME:-.}}\n\
         PATIENCE=${{PATIENCE:-900}}\n\
         cd \"$MAME_HOME\"\n\
         STATE=\"sta/to770/{STATE_NAME}.sta\"\n\n\
         stop() {{ kill -- -\"$1\" 2>/dev/null || kill \"$1\" 2>/dev/null || true; wait \"$1\" 2>/dev/null || true; }}\n\n\
         rm -f \"$STATE\"\n\
         echo \"run 1/2: reaching the window's start (no trace)\"\n\
         \"$MAME\" to770{cart} -window -debug -video none -sound none -nothrottle \\\n\
             -debugscript {save_script} &\n\
         mame=$!\n\
         waited=0\n\
         while [ ! -s \"$STATE\" ]; do\n\
             sleep 1\n\
             waited=$((waited + 1))\n\
             if [ \"$waited\" -ge \"$PATIENCE\" ]; then\n\
                 stop \"$mame\"\n\
                 echo \"no state at $STATE after $PATIENCE seconds\" >&2\n\
                 exit 1\n\
             fi\n\
         done\n\
         sleep 2\n\
         stop \"$mame\"\n\n\
         rm -f {trace_file}\n\
         echo \"run 2/2: tracing the window\"\n\
         \"$MAME\" to770{cart} -window -debug -video none -sound none -nothrottle \\\n\
             -debugscript {trace_script} &\n\
         mame=$!\n\
         waited=0\n\
         size=-1\n\
         while :; do\n\
             sleep 3\n\
             now=$(wc -c < {trace_file} 2>/dev/null || echo 0)\n\
             # The trace grows while it is being written and stops for good at\n\
             # `trace off`, so a quiet file is a finished one.\n\
             if [ \"$now\" -gt 0 ] && [ \"$now\" = \"$size\" ]; then break; fi\n\
             size=$now\n\
             waited=$((waited + 3))\n\
             if [ \"$waited\" -ge \"$PATIENCE\" ]; then\n\
                 stop \"$mame\"\n\
                 echo \"the trace never settled after $PATIENCE seconds\" >&2\n\
                 exit 1\n\
             fi\n\
         done\n\
         stop \"$mame\"\n\
         test -s {trace_file} || {{ echo \"no trace at {trace_file}\" >&2; exit 1; }}\n\
         wc -l {trace_file}\n"
    )
}

/// A window compared, and how our machine ended it.
#[derive(Debug)]
pub struct WindowRun {
    pub window: WindowOutcome,
    pub trap: Option<Trap>,
    pub stalled: bool,
}

/// Runs our machine from reset, lines it up with a window of MAME's trace, and
/// compares from there.
///
/// # Errors
///
/// If the romset or the trace cannot be read, if a line does not parse, if the
/// window cannot be aligned, or if it starts past
/// [`VERIFIED_THROUGH_CYCLE`] — see [`compare::compare_window`].
pub fn compare_window_against(
    romset: &Path,
    trace_file: &Path,
    verified_through: u64,
    configuration: &Configuration,
) -> Result<WindowRun, Box<dyn std::error::Error>> {
    Fingerprint::check(
        trace_file,
        &Fingerprint::sidecar_of(trace_file),
        configuration,
    )?;

    let text = std::fs::read_to_string(trace_file)
        .map_err(|e| format!("{}: {e}", trace_file.display()))?;
    let window = trace::parse(&text, 0)?;

    let roms = romset::load(romset)?;
    let mut bus = Watched::new(to7_core::Machine::with_cartridge(
        &roms.monitor,
        &roms.mc6846,
        configuration.cartridge(),
    ));
    let mut cpu = Cpu::new();
    cpu.reset(&mut bus);

    // Reaching the mark cannot take more instructions than it has cycles to
    // spare, because no 6809 instruction costs fewer than two — and then the
    // window's own length on top.
    let limit = (verified_through / 2) as usize + window.len() + FIRST_UNTRACED;
    let mut ours = Trace::new(&mut cpu, &mut bus, limit);
    let compared = compare::compare_window(
        ours.by_ref().skip(FIRST_UNTRACED),
        window,
        verified_through,
        MAME_RESET_CHARGE,
        compare::ALIGNMENT_TOLERANCE,
    );
    let trap = ours.trap();
    let stalled = ours.stalled();

    Ok(WindowRun {
        window: compared?,
        trap,
        stalled,
    })
}

/// The shell script that runs MAME over the debugscript.
#[must_use]
pub fn runner_script(script: &str, trace_file: &str, cartridge: Option<&str>) -> String {
    let cart = crate::config::mame_cart_argument(cartridge);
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
         \"$MAME\" to770{cart} -window -debug -video none -sound none -nothrottle \\\n\
             -debugscript {script}\n\
         test -s {trace_file} || {{ echo \"no trace at {trace_file}\" >&2; exit 1; }}\n\
         wc -l {trace_file}\n"
    )
}
