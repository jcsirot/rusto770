//! Video RAM against MAME's, as a regression test: the sixteen kilobytes our
//! machine computed against the sixteen kilobytes MAME computed, at the same
//! cycle.
//!
//! It needs the ROMs and MAME's dumps, neither of which is in the repository;
//! absent either it says what is missing and where to put it, and skips.
//!
//! A match is a statement about the end state of video RAM and does not raise
//! `boot::VERIFIED_THROUGH_CYCLE`, which means every instruction was compared.
//! The design notes are in `docs/to7-dev-tools.md`.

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

/// The empty slot.
#[test]
fn our_video_ram_matches_the_capture_byte_for_byte() {
    // Its dumps are in `work` itself.
    matches_the_capture(&Configuration::empty());
}

/// BASIC 1.0 in the slot: a capture of its own. It skips without the cartridge
/// image.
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

/// BASIC 1.0 in the slot and `1` held from the reset. The capture is anchored:
/// what is compared is the screen a fixed distance past BASIC's cold start, an
/// event both machines reach, and it is stated as a weaker claim in
/// `README.md`.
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
    // A configuration's dumps live apart from another's.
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
            // Landing on the cycle is itself a check: an instruction is
            // indivisible, so a machine that agreed all the way has an
            // instruction boundary exactly where MAME's debugger stopped. An
            // anchored run makes no such claim.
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

    // The MC6846's port drives both the video page and the border. Not for an
    // anchored capture: the two runs are at different absolute cycles.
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

/// The picture is built from the same bytes the comparison just checked:
/// 320 × 200 of palette indices, encodable as a PNG.
#[test]
fn the_frame_comes_out_of_the_machine_that_was_compared() {
    let romset_path = root().join("roms/to770.zip");
    if !romset_path.exists() {
        eprintln!("skipped: no romset at {}", romset_path.display());
        return;
    }

    let roms = romset::load(&romset_path).expect("the romset is present");
    // Far enough in that the monitor has drawn its startup screen.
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
