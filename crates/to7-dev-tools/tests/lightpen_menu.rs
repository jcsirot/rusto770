//! The monitor's own light pen routine, run against our pen.
//!
//! # Why this test is worth its three seconds
//!
//! Everything else about the pen is checked against arithmetic we wrote from
//! MAME's sources. This is the only check that goes through **code nobody
//! here wrote**: the TO7/70 monitor's light pen calibration, in the ROM,
//! reading our gate array and coming to its own conclusion.
//!
//! The conclusion is a number, and it is one MAME happens to name.
//! `thomson.cpp` defines `TO7_LIGHTPEN_DECAL` as 17 and comments it
//! "horizontal lightpen shift, **stored in $60D2**". So: boot with BASIC in
//! the slot, point the pen at the menu's second entry, let the routine draw
//! its target, point at the target, and read `$60D2`. If the geometry is right
//! the monitor writes 17 there — the same 17, arrived at from the other side.
//!
//! An off-by-one anywhere in the pen's arithmetic moves that number by one,
//! and the sweep in `to7_core::lightpen`'s own tests cannot see it: they check
//! our formula against itself, and this checks it against the machine it was
//! written for.
//!
//! # Why it skips instead of failing
//!
//! Same reason as `boot_score.rs`: it needs the ROMs and the BASIC cartridge
//! image, neither of which is redistributable and neither of which is in this
//! repository. Failing would punish anyone cloning it.
//!
//! # Nothing here is compared against MAME
//!
//! MAME never ran. The 17 is a constant read out of its source and confirmed
//! by a ROM, which is a different and weaker thing than a byte-for-byte
//! comparison of two running machines — and the milestone's summary says so.

use std::path::{Path, PathBuf};

use to7_core::frame::Point;
use to7_dev_tools::config::Configuration;
use to7_dev_tools::pen::{self, DECAL_BYTE, Move};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the workspace root is two levels up from this crate")
}

/// Where the menu's second entry has its box, found by looking at the picture:
/// eight pixels square at the left margin, on the lines the entry occupies.
const ENTRY_TWO: (u16, u16) = (4, 107);

/// Where the calibration routine draws its target: two pixels by eight at the
/// middle of the screen, and the pen goes on its left-hand pixel.
const TARGET: (u16, u16) = (158, 100);

/// What the monitor writes at [`DECAL_BYTE`] when it is satisfied, and what
/// `TO7_LIGHTPEN_DECAL` is.
const EXPECTED_DECAL: u8 = 17;

/// How far to boot before the menu is up, on MAME's counter. The same cycle
/// the video captures are taken at.
const BOOT: u64 = 2_048_011;

#[test]
fn the_monitors_calibration_routine_measures_our_pen_at_seventeen() {
    let romset = root().join("roms/to770.zip");
    let cartridge = root().join("roms/basic.m7");

    let missing: Vec<String> = [
        (&romset, "the MAME `to770` romset zip"),
        (&cartridge, "the BASIC 1.0 cartridge image"),
    ]
    .into_iter()
    .filter(|(path, _)| !path.exists())
    .map(|(path, what)| format!("  {} : {what} — see roms/README.md", path.display()))
    .collect();
    if !missing.is_empty() {
        eprintln!(
            "skipped: the light pen menu test needs files this repository does \
             not ship.\n{}",
            missing.join("\n")
        );
        return;
    }

    let roms = to7_files::romset::load(&romset).expect("the romset is present and legal");
    let configuration =
        Configuration::from_cartridge(Some(&cartridge)).expect("the image is present and legal");

    let moves = [
        // On the entry's box, which is what chooses it.
        Move {
            at: Point::new(ENTRY_TWO.0, ENTRY_TWO.1),
            contact: true,
            cycles: 600_000,
        },
        // Then on the target the routine draws.
        Move {
            at: Point::new(TARGET.0, TARGET.1),
            contact: true,
            cycles: 900_000,
        },
    ];
    let pointed = pen::point(&roms, configuration.cartridge(), BOOT, &moves);

    assert!(
        pointed.trap.is_none(),
        "the CPU trapped: {:?}",
        pointed.trap
    );
    assert!(
        !pointed.arms.is_empty(),
        "the monitor never wrote $E7E4, so it never armed the pen at all"
    );
    assert!(
        pointed.changed > 0,
        "the pen changed nothing on the screen: the routine never ran"
    );
    assert_eq!(
        pointed.decal,
        EXPECTED_DECAL,
        "the monitor's calibration came to ${:02X} at ${DECAL_BYTE:04X}, not the \
         ${EXPECTED_DECAL:02X} that is MAME's TO7_LIGHTPEN_DECAL — the pen's \
         horizontal geometry is off by {} pixels",
        pointed.decal,
        i32::from(pointed.decal) - i32::from(EXPECTED_DECAL)
    );
}
