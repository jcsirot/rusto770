//! The boot score as a regression test, one score per configuration.
//!
//! The number of instructions of the TO7/70 monitor's boot we execute
//! identically to MAME never goes down: a change that lowers a record fails
//! the build. `boot::RECORDS` keeps the configurations apart, and
//! `config::Fingerprint` refuses a run scored against a capture from the other
//! machine.
//!
//! It needs the ROMs, the cartridge image and MAME's traces, none of which are
//! in the repository; absent any of them it says what is missing and where to
//! put it, and skips. The history of the score is in `docs/to7-dev-tools.md`.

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

/// The empty slot.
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
/// One configuration's score, against the capture that belongs to it.
///
/// A capture shorter than the one the record came from scores lower without
/// anything being wrong, and skips with a message saying so. A real regression
/// is two traces that disagree somewhere, and still fails.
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
    if let Some(path) = &cartridge
        && !path.exists()
    {
        missing.push(format!(
            "  {} : the cartridge image — see roms/README.md",
            path.display()
        ));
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

    // `record.capture_end` is where this capture ends and
    // `record.verified_through` is the cumulative mark, which may never claim
    // less than what a run from reset just proved.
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

    // The two clocks' offset, as measured.
    let (theirs, _) = run.outcome.span.expect("more than one line matched");
    let (ours, _) = run.outcome.ours_span.expect("more than one line matched");
    assert_eq!(
        theirs - ours,
        MAME_RESET_CHARGE,
        "MAME's counter runs {} ahead of ours, not {MAME_RESET_CHARGE}",
        theirs - ours
    );

    // No 6809 instruction costs fewer than two cycles.
    assert_eq!(
        run.outcome.implausible_cycle_rate(),
        None,
        "{:?} cycles per instruction\n\n{}",
        run.outcome.cycles_per_instruction(),
        run.outcome.report()
    );
}
