//! Video RAM against MAME's, as a regression test.
//!
//! **Do the sixteen kilobytes our machine computed equal the sixteen
//! kilobytes MAME computed, at the same cycle?** Every byte in there is the
//! product of the memory map, the page switching, the MC6846's port, both PIAs
//! and every instruction that ran, so this is a dense check on all of it — and
//! it reaches past the cycle the instruction-by-instruction comparison has
//! ever covered.
//!
//! # Why this skips instead of failing
//!
//! Same reason as `boot_score.rs`: it needs the ROMs, which are not
//! redistributable, and MAME's dumps, which are regenerated rather than
//! committed. Absent either, it says what is missing and where to put it.
//!
//! # What it does *not* claim
//!
//! Matching here is not the same as the high-water mark
//! [`boot::VERIFIED_THROUGH_CYCLE`] carries. That mark means every instruction
//! was compared, one by one, against MAME's trace. This means the *end state*
//! of video RAM agrees after a stretch nobody walked line by line — much
//! cheaper, much wider, and weaker. The two are kept apart deliberately:
//! `boot::VERIFIED_THROUGH_CYCLE` is not raised by anything in this file.

use std::path::{Path, PathBuf};

use to7_dev_tools::config::{Configuration, Fingerprint};
use to7_dev_tools::{boot, video};
use to7_files::romset;

/// How far our machine may run looking for the anchor before giving up.
const ANCHOR_SEARCH_LIMIT: u64 = 20_000_000;

/// The repository root, from this crate's manifest.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the workspace root is two levels up from this crate")
}

/// The empty slot: the screen milestone 3 measured.
#[test]
fn our_video_ram_matches_the_capture_byte_for_byte() {
    // Its dumps are in `work` itself, where every capture taken before there
    // was anything to put in the slot went.
    matches_the_capture(&Configuration::empty());
}

/// BASIC 1.0 in the slot: a different screen, from a capture of its own.
///
/// The cartridge image is not redistributable, so this skips without it —
/// like the ROMs, and for the same reason.
#[test]
fn our_video_ram_matches_the_basic_capture_byte_for_byte() {
    let image = root().join("roms/basic.m7");
    if !image.exists() {
        eprintln!(
            "skipped: no cartridge image at {} — see roms/README.md",
            image.display()
        );
        return;
    }
    let configuration =
        Configuration::from_cartridge(Some(&image)).expect("the image is present and legal");
    matches_the_capture(&configuration);
}

/// BASIC 1.0 in the slot and `1` held from the reset: the screen the keyboard
/// milestone produced.
///
/// **This one is anchored, and that is the point.** The other two captures are
/// taken at an absolute cycle, which two machines can share because nothing
/// outside them decides anything. Here a human decided when the key went down
/// on MAME's side, so the cycle counts cannot line up — MAME reached BASIC's
/// cold start well over a million cycles after we did. What is compared is the
/// screen a fixed distance past that shared event, and it agrees byte for
/// byte, which is a weaker claim than the passive captures make and is stated
/// as one in `README.md`.
#[test]
fn our_video_ram_matches_the_capture_with_a_key_held() {
    let image = root().join("roms/basic.m7");
    if !image.exists() {
        eprintln!(
            "skipped: no cartridge image at {} — see roms/README.md",
            image.display()
        );
        return;
    }
    let configuration = Configuration::of(Some(&image), &["1".to_owned()])
        .expect("the image is present and legal, and `1` is a key");
    matches_the_capture(&configuration);
}

/// Every byte of video RAM agrees with MAME's, at the cycle MAME recorded.
fn matches_the_capture(configuration: &Configuration) {
    let romset_path = root().join("roms/to770.zip");
    // A configuration's dumps live apart from another's, and the sidecar
    // beside them is what refuses a mixed pair.
    let dumps = video::dumps_dir(&root().join("work"), configuration);

    let mut missing: Vec<String> = Vec::new();
    if !romset_path.exists() {
        missing.push(format!(
            "  {} : the MAME `to770` romset zip — see roms/README.md",
            romset_path.display()
        ));
    }
    for artefact in video::artefacts(&dumps) {
        if !artefact.exists() {
            missing.push(format!(
                "  {} : MAME's video RAM for the {} configuration — \
                 `cargo run -p to7-dev-tools -- video-script` then the runner it names",
                artefact.display(),
                configuration.name()
            ));
        }
    }
    if !missing.is_empty() {
        eprintln!(
            "skipped: the video RAM comparison needs files this repository does not ship.\n{}",
            missing.join("\n")
        );
        return;
    }

    let roms = romset::load(&romset_path).expect("the romset is present");
    Fingerprint::check(
        &dumps,
        &Fingerprint::sidecar_in(&dumps, video::CAPTURE_STEM),
        configuration,
    )
    .expect("these dumps were taken from this configuration");
    let capture = video::read_capture(&dumps).expect("the dumps are present");
    let anchor = video::read_anchor_pc(&dumps).expect("the anchor is an address if it is there");

    let ran = match (anchor, capture.anchor) {
        (Some(pc), Some(theirs)) => {
            let anchored = video::run_to_anchor(
                &roms,
                configuration.cartridge(),
                configuration.held(),
                pc,
                capture.cycle - theirs,
                ANCHOR_SEARCH_LIMIT,
            );
            assert!(
                anchored.anchor.is_some(),
                "our machine never reached the anchor ${pc:04X}: whatever the held \
                 key was supposed to make happen did not happen here"
            );
            anchored.ran
        }
        (None, None) => {
            let ran = video::run_to_cycle(
                &roms,
                configuration.cartridge(),
                configuration.held(),
                capture.cycle,
            );
            // Landing on the cycle rather than past it is itself a check: an
            // instruction is indivisible, so a machine that agreed all the way
            // has an instruction boundary exactly where MAME's debugger
            // stopped. An anchored run makes no such claim — its two sides are
            // at different absolute cycles on purpose.
            assert_eq!(
                ran.cycles, capture.cycle,
                "we ran to cycle {} and MAME stopped at {}: no instruction boundary \
                 of ours falls where one of theirs does",
                ran.cycles, capture.cycle
            );
            ran
        }
        (a, b) => panic!(
            "half an anchored capture: the address is {a:?} and the cycle is {b:?}. \
             Recapture with `video-script --anchor`."
        ),
    };
    assert_eq!(
        ran.trap, None,
        "our machine trapped before the capture point"
    );

    let comparison = video::compare(&ran.machine, &capture);
    assert!(
        comparison.agrees(),
        "video RAM diverged from MAME's\n\n{}",
        comparison.report()
    );

    // The MC6846's port drives both the video page and the border, so a
    // disagreement here would explain a wrong screen that video RAM alone
    // cannot account for. Not for an anchored capture: its timer counts from
    // the reset and the two runs are at different absolute cycles by
    // construction, so this register file is not comparable there.
    if anchor.is_some() {
        return;
    }
    if let Some(theirs) = &capture.mc6846 {
        let ours: Vec<u8> = (0..8u16)
            .map(|reg| ran.machine.peek(0xE7C0 + reg))
            .collect();
        assert_eq!(&ours, theirs, "the MC6846's registers at the capture point");
    }
}

/// The picture is built from the same bytes the comparison just checked, and
/// it is a picture: 320 × 200 of palette indices, encodable as a PNG.
///
/// The encoding itself is `to7-core`'s business and is tested there. What this
/// pins is that the two halves meet — a machine that compared its video RAM
/// and then rendered from somewhere else would pass every other test here.
#[test]
fn the_frame_comes_out_of_the_machine_that_was_compared() {
    let romset_path = root().join("roms/to770.zip");
    if !romset_path.exists() {
        eprintln!("skipped: no romset at {}", romset_path.display());
        return;
    }

    let roms = romset::load(&romset_path).expect("the romset is present");
    // Far enough in that the monitor has drawn its startup screen: video RAM
    // settles well before this, and the boot capture reaches it.
    let ran = video::run_to_cycle(&roms, None, &[], boot::BOOT_CAPTURE_END_CYCLE);
    let frame = ran.machine.frame();

    assert_eq!(frame.pixels().len(), to7_core::WIDTH * to7_core::HEIGHT);
    assert!(
        frame.pixels().iter().any(|&p| p != frame.pixels()[0]),
        "the startup screen is not one flat colour"
    );

    let png = to7_files::screenshot::png(&frame);
    assert_eq!(&png[1..4], b"PNG", "and it encodes");
}
