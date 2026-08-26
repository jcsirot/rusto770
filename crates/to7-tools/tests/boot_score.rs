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

use to7_tools::boot;

/// The score to beat, as measured on the day this test was written.
///
/// Milestone 0, a stand-in machine of 64 KB of flat RAM and the two ROMs:
/// **31379**. It stopped where the monitor flipped the video bank through the
/// MC6846's port and read back a byte the other page held.
///
/// Milestone 1, `to7-core`'s memory map with those two video pages:
/// **47335**. It stops on a read of `$E7C8`, the system PIA — which is what
/// milestone 2 is for.
///
/// **Raise this whenever the score rises.** It is the progress meter.
const MIN_SCORE: usize = 47335;

/// The repository root, from this crate's manifest.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the workspace root is two levels up from this crate")
}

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
    assert!(
        run.outcome.matched >= MIN_SCORE,
        "the boot score went backwards: {} instructions, was at least {MIN_SCORE}\n\n{}",
        run.outcome.matched,
        run.outcome.report()
    );
}
