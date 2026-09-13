//! Save states through the disk and back into a machine.
//!
//! `savestate.rs`' own tests cover the bytes: the header, every refusal, the
//! pinned layout. These cover the path a frontend takes — a snapshot saved to
//! a file, the file loaded, the machine restored from it — with a tape
//! `BASIC`'s own `SAVE` wrote in the reader.

use std::path::{Path, PathBuf};

use m6809::Bus;
use to7_core::{Clocked, MC6846_ROM_LEN, MONITOR_LEN, Machine, SnapshotError, System};
use to7_files::savestate::{self, SaveState};

const MONITOR: [u8; MONITOR_LEN] = [0x00; MONITOR_LEN];
const MC6846_ROM: [u8; MC6846_ROM_LEN] = [0x00; MC6846_ROM_LEN];

/// A fresh, empty directory of this test's own under Cargo's scratch space.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// A machine with `essai.k7` part-way through the reader, as a save state.
fn state(label: &str) -> SaveState {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/essai.k7");
    let k7 = to7_files::k7::load(&fixture).expect("the fixture parses");

    let mut system = System::new(Machine::new(&MONITOR, &MC6846_ROM));
    let machine = system.bus_mut();
    machine.insert_cassette(k7.tape());
    machine.write(0xE7CA, 0x34); // CRA: CA2 driven low, which turns the motor
    machine.tick(200_000);
    SaveState {
        tape_label: Some(String::from(label)),
        snapshot: system.snapshot(),
    }
}

#[test]
fn a_save_state_survives_the_disk_and_restores_the_machine_it_was_taken_from() {
    let dir = scratch("savestate-round-trip");
    // Two levels that do not exist yet: saving creates them.
    let path = dir.join("saves/nested").join("slot.sav");
    let taken = state("ESSAI.BAS");
    assert!(
        taken.snapshot.cassette().expect("a tape").position_cycles() > 0,
        "the head has moved, so a rewound tape would not pass"
    );

    savestate::save(&path, &taken).expect("saved");
    let loaded = savestate::load(&path).expect("loaded");
    assert_eq!(loaded, taken);

    let restored = System::restore(&MONITOR, &MC6846_ROM, None, loaded.snapshot.clone())
        .expect("the same ROMs");
    assert_eq!(restored.snapshot(), taken.snapshot);

    let mut other = MONITOR;
    other[0x0FFF] = 0x01;
    assert_eq!(
        System::restore(&other, &MC6846_ROM, None, loaded.snapshot).err(),
        Some(SnapshotError::Monitor),
        "and the identity check still stands behind the file"
    );
}

/// Saving into a slot that holds something replaces it, and leaves nothing
/// but the slot behind.
#[test]
fn saving_over_a_slot_replaces_it_and_leaves_no_partial_file() {
    let dir = scratch("savestate-overwrite");
    let path = dir.join("slot.sav");

    savestate::save(&path, &state("FIRST")).expect("saved once");
    savestate::save(&path, &state("SECOND")).expect("saved again");

    assert_eq!(
        savestate::load(&path)
            .expect("loaded")
            .tape_label
            .as_deref(),
        Some("SECOND")
    );
    let names: Vec<_> = std::fs::read_dir(&dir)
        .expect("the directory")
        .map(|entry| entry.expect("an entry").file_name())
        .collect();
    assert_eq!(names, vec![std::ffi::OsString::from("slot.sav")]);
}

#[test]
fn loading_a_missing_or_foreign_file_names_the_path() {
    let dir = scratch("savestate-refusals");
    let missing = dir.join("nothing.sav");
    let error = savestate::load(&missing)
        .expect_err("there is no file")
        .to_string();
    assert!(error.contains("nothing.sav"), "{error}");

    let foreign = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/essai.k7");
    let error = savestate::load(&foreign)
        .expect_err("a tape is not a save state")
        .to_string();
    assert!(error.contains("essai.k7"), "{error}");
    assert!(error.contains("not a rusto770 save state"), "{error}");
}
