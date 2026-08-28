//! The boot score as a regression test.
//!
//! **How many instructions of the TO7/70 monitor's boot do we execute
//! identically to MAME?** That number only ever goes up. Each milestone raises
//! [`MIN_SCORE`]; a change that lowers it fails the build.
//!
//! # Why this skips instead of failing
//!
//! It needs two things this repository does not contain and never will: the
//! ROMs, which are not redistributable, and MAME's trace, which is nine
//! megabytes and regenerated rather than committed. Absent either, the test
//! says what is missing and where to put it. Failing would punish anyone
//! cloning the repository; passing silently would let the score rot unnoticed
//! on the machines that do have both.

use std::path::{Path, PathBuf};

use to7_tools::boot::{self, BOOT_CAPTURE_END_CYCLE, MAME_RESET_CHARGE, VERIFIED_THROUGH_CYCLE};
use to7_tools::compare::Divergence;

/// The score to beat, as measured on the day this test was written.
///
/// A capture is identified by **the cycle count its last line carries**, not
/// by the number handed to MAME's `gtime`, whose unit this project does not
/// interpret. See `boot::debugscript`.
///
/// Milestone 0, a stand-in machine of 64 KB of flat RAM and the two ROMs:
/// **31379** against a capture ending at 512 006 cycles. It stopped where the
/// monitor flipped the video page through the MC6846's port and read back a
/// byte the other page held.
///
/// Milestone 1, `to7-core`'s memory map with those two video pages:
/// **47335**, same capture. It stopped on a read of `$E7C8`, the system PIA,
/// scanning the keyboard.
///
/// Milestone 2, the two MC6821s: **312287** against a capture ending at
/// **1 280 008 cycles** — 4.10 cycles per instruction, an ordinary average
/// for a 6809 — and *nothing diverges any more*. The capture ends inside a
/// delay loop at `$F1C3` with 262 iterations still to run, which is as much
/// as the evidence supports: the two traces agree for the whole capture, and
/// what the monitor does after it is not known.
///
/// Past that point the record is kept in cycles rather than instructions,
/// because captures are now **windows** — see `boot::VERIFIED_THROUGH_CYCLE`.
/// This number stays the floor for the run from reset.
///
/// Because nothing diverges, this number now says how much of MAME's trace
/// was captured rather than how far the emulator gets. See
/// [`the_boot_score_does_not_go_backwards`] for what that changes.
///
/// **Raise this whenever the score rises.** It is the progress meter.
const MIN_SCORE: usize = 312_287;

/// The repository root, from this crate's manifest.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the workspace root is two levels up from this crate")
}

/// The score never goes backwards.
///
/// # Two ways to fall short, and only one of them is a regression
///
/// Since milestone 2 the two traces do not diverge at all: the comparison
/// stops because MAME's trace ends, so the score is bounded by how long a
/// capture was taken rather than by anything about the emulator. A shorter
/// capture than the one [`MIN_SCORE`] came from therefore scores lower without
/// anything being wrong, and that must not read as a regression — it is a
/// missing input, like a missing ROM, and it skips with a message saying so.
///
/// A real regression looks different and still fails: the two traces disagree
/// somewhere, and the score is the line they disagreed on.
#[test]
fn the_boot_score_does_not_go_backwards() {
    let romset = root().join("roms/to770.zip");
    let trace = root().join("work/boot.tr");

    let missing: Vec<String> = [
        (&romset, "the MAME `to770` romset zip — see roms/README.md"),
        (
            &trace,
            "MAME's boot trace — `cargo run -p to7-tools -- boot-script` then work/run-boot.sh",
        ),
    ]
    .into_iter()
    .filter(|(path, _)| !path.exists())
    .map(|(path, how)| format!("  {} : {how}", path.display()))
    .collect();

    if !missing.is_empty() {
        eprintln!(
            "skipped: the boot score needs files this repository does not ship.\n{}",
            missing.join("\n")
        );
        return;
    }

    let run = boot::compare_against(&romset, &trace).expect("both inputs are present");
    let short_reference = matches!(run.outcome.divergence, Divergence::ReferenceExhausted);

    if run.outcome.matched < MIN_SCORE && short_reference {
        eprintln!(
            "skipped: the two traces never disagreed, and MAME's ran out after {} \n\
             instructions — fewer than the {MIN_SCORE} this test was written against.\n  \
             capture a longer one: cargo run -p to7-tools -- boot-script",
            run.outcome.matched
        );
        return;
    }

    assert!(
        run.outcome.matched >= MIN_SCORE,
        "the boot score went backwards: {} instructions, was at least {MIN_SCORE}\n\n{}",
        run.outcome.matched,
        run.outcome.report()
    );

    // The record has two halves and they must not contradict each other. This
    // capture ends at `BOOT_CAPTURE_END_CYCLE`; `VERIFIED_THROUGH_CYCLE` is
    // the cumulative mark, which windows carry further and which therefore may
    // never claim *less* than what a run from reset just proved.
    let (_, last) = run.outcome.span.expect("more than one line matched");
    assert!(
        last >= BOOT_CAPTURE_END_CYCLE,
        "the score run ends at cycle {last}, before the {BOOT_CAPTURE_END_CYCLE} \
         this test was written against"
    );
    assert!(
        VERIFIED_THROUGH_CYCLE >= last,
        "the high-water mark claims {VERIFIED_THROUGH_CYCLE}, and a run from reset \
         just verified through {last}"
    );

    // The two clocks' offset, measured rather than assumed. Nothing in the
    // comparison itself would notice it being wrong — it compares deltas — but
    // a window is placed on the timeline with it, and a window placed wrong is
    // a score that means nothing.
    let (theirs, _) = run.outcome.span.expect("more than one line matched");
    let (ours, _) = run.outcome.ours_span.expect("more than one line matched");
    assert_eq!(
        theirs - ours,
        MAME_RESET_CHARGE,
        "MAME's counter runs {} ahead of ours, not {MAME_RESET_CHARGE}",
        theirs - ours
    );

    // The arithmetic that caught a wrong unit in this very file's doc comment.
    // No 6809 instruction costs fewer than two cycles, so a lower mean is not
    // a fast machine — it is a trace that is not one line per instruction, or
    // a cycle field read from the wrong place.
    assert_eq!(
        run.outcome.implausible_cycle_rate(),
        None,
        "{:?} cycles per instruction\n\n{}",
        run.outcome.cycles_per_instruction(),
        run.outcome.report()
    );
}
