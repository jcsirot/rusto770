//! The boot score as a regression test, one score per configuration.
//!
//! **How many instructions of the TO7/70 monitor's boot do we execute
//! identically to MAME?** That number only ever goes up. Each milestone raises
//! the record it belongs to; a change that lowers one fails the build.
//!
//! # A score belongs to a machine
//!
//! Since the cartridge slot has something to put in it, "the boot" is not one
//! program. The monitor hands over to the cartridge, so a run with BASIC in
//! the slot leaves the empty-slot instruction stream almost at once, and the
//! two numbers measure different things. `boot::RECORDS` keeps them apart, and
//! `config::Fingerprint` makes it impossible to score a run against a capture
//! from the other machine — the comparison refuses the pair rather than
//! reporting a divergence that would mean nothing.
//!
//! # Why this skips instead of failing
//!
//! It needs things this repository does not contain and never will: the ROMs
//! and the cartridge image, which are not redistributable, and MAME's traces,
//! which are megabytes and regenerated rather than committed. Absent any of
//! them, the test says what is missing and where to put it. Failing would
//! punish anyone cloning the repository; passing silently would let the score
//! rot unnoticed on the machines that do have them.
//!
//! # Where the numbers come from
//!
//! Milestone 0, a stand-in machine of 64 KB of flat RAM and the two ROMs:
//! **31379** against a capture ending at 512 006 cycles. It stopped where the
//! monitor flipped the video page through the MC6846's port and read back a
//! byte the other page held.
//!
//! Milestone 1, `to7-core`'s memory map with those two video pages:
//! **47335**, same capture. It stopped on a read of `$E7C8`, the system PIA,
//! scanning the keyboard.
//!
//! Milestone 2, the two MC6821s: **312287** against a capture ending at
//! **1 280 008 cycles** — 4.10 cycles per instruction, an ordinary average
//! for a 6809 — and *nothing diverges any more*. The capture ends inside a
//! delay loop at `$F1C3` with 262 iterations still to run, which is as much
//! as the evidence supports: the two traces agree for the whole capture, and
//! what the monitor does after it is not known.
//!
//! Past that point the empty slot's record is kept in cycles rather than
//! instructions, because captures are now **windows** — see
//! `boot::VERIFIED_THROUGH_CYCLE`. The instruction count stays the floor for
//! the run from reset.
//!
//! Milestone 4 adds the second configuration: BASIC 1.0 in the slot, its own
//! capture and its own floor. See `boot::BASIC_RECORD`.

use std::path::{Path, PathBuf};

use to7_dev_tools::boot::{self, MAME_RESET_CHARGE, Record};
use to7_dev_tools::compare::Divergence;
use to7_dev_tools::config::Configuration;

/// The repository root, from this crate's manifest.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the workspace root is two levels up from this crate")
}

/// The empty slot: the machine milestones 0 to 3 measured.
#[test]
fn the_empty_slot_boot_score_does_not_go_backwards() {
    check(&boot::EMPTY_SLOT_RECORD);
}

/// BASIC 1.0 in the slot: a different program, and its own number.
#[test]
fn the_basic_cartridge_boot_score_does_not_go_backwards() {
    check(&boot::BASIC_RECORD);
}

/// One configuration's score, against the capture that belongs to it.
///
/// # Two ways to fall short, and only one of them is a regression
///
/// Since milestone 2 the empty slot's two traces do not diverge at all: the
/// comparison stops because MAME's trace ends, so the score is bounded by how
/// long a capture was taken rather than by anything about the emulator. A
/// shorter capture than the one the record came from therefore scores lower
/// without anything being wrong, and that must not read as a regression — it
/// is a missing input, like a missing ROM, and it skips with a message saying
/// so.
///
/// A real regression looks different and still fails: the two traces disagree
/// somewhere, and the score is the line they disagreed on.
fn check(record: &Record) {
    let romset = root().join("roms/to770.zip");
    let trace = root().join(record.trace);
    let cartridge = record.cartridge.map(|path| root().join(path));

    let mut missing: Vec<String> = Vec::new();
    if !romset.exists() {
        missing.push(format!(
            "  {} : the MAME `to770` romset zip — see roms/README.md",
            romset.display()
        ));
    }
    if !trace.exists() {
        missing.push(format!(
            "  {} : MAME's boot trace for the {} configuration — \
             `cargo run -p to7-dev-tools -- boot-script{}` then the runner it names",
            trace.display(),
            record.configuration,
            record
                .cartridge
                .map_or_else(String::new, |path| format!(" --cartridge {path}")),
        ));
    }
    if let Some(path) = &cartridge {
        if !path.exists() {
            missing.push(format!(
                "  {} : the cartridge image — see roms/README.md",
                path.display()
            ));
        }
    }
    if !missing.is_empty() {
        eprintln!(
            "skipped: the {} boot score needs files this repository does not ship.\n{}",
            record.configuration,
            missing.join("\n")
        );
        return;
    }

    let configuration = Configuration::from_cartridge(cartridge.as_deref())
        .expect("the image is present and legal");
    let run = boot::compare_against(&romset, &trace, &configuration)
        .expect("every input is present, and the capture is from this configuration");
    let short_reference = matches!(run.outcome.divergence, Divergence::ReferenceExhausted);

    if run.outcome.matched < record.min_score && short_reference {
        eprintln!(
            "skipped: the two {} traces never disagreed, and MAME's ran out after {} \n\
             instructions — fewer than the {} this record was written against.\n  \
             capture a longer one: cargo run -p to7-dev-tools -- boot-script",
            record.configuration, run.outcome.matched, record.min_score,
        );
        return;
    }

    assert!(
        run.outcome.matched >= record.min_score,
        "the {} boot score went backwards: {} instructions, was at least {}\n\n{}",
        record.configuration,
        run.outcome.matched,
        record.min_score,
        run.outcome.report()
    );

    // The record has two halves and they must not contradict each other. This
    // capture ends at `record.capture_end`; `record.verified_through` is the
    // cumulative mark, which windows carry further and which therefore may
    // never claim *less* than what a run from reset just proved.
    let (_, last) = run.outcome.span.expect("more than one line matched");
    assert!(
        last >= record.capture_end,
        "the {} score run ends at cycle {last}, before the {} this record \
         was written against",
        record.configuration,
        record.capture_end
    );
    assert!(
        record.verified_through >= last,
        "the {} high-water mark claims {}, and a run from reset just verified \
         through {last}",
        record.configuration,
        record.verified_through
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
