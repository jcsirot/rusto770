//! Reading a romset, against archives made here rather than MAME's own.
//!
//! The real romset is not redistributable and is not in the repository, so
//! nothing else in the suite opens one: the boot comparator does, and it is
//! skipped without it. These archives hold made-up bytes under MAME's entry
//! names, stored rather than deflated — what is under test is finding the
//! entries and checking their sizes, not the inflate, which is `zip`'s.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use to7_core::{MC6846_ROM_LEN, MONITOR_LEN};
use to7_files::romset::{self, MC6846_ENTRY, MONITOR_ENTRY};
use zip::write::SimpleFileOptions;

/// A zip at a path of this test's own, holding `entries`.
fn archive(test: &str, entries: &[(&str, Vec<u8>)]) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{test}.zip"));
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).expect("create the zip"));
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in entries {
        zip.start_file(*name, stored).expect("start an entry");
        zip.write_all(bytes).expect("write an entry");
    }
    zip.finish().expect("finish the zip");
    path
}

#[test]
fn both_roms_come_out_byte_for_byte() {
    let monitor: Vec<u8> = (0..MONITOR_LEN).map(|i| i as u8).collect();
    let mc6846: Vec<u8> = (0..MC6846_ROM_LEN).map(|i| (i * 7) as u8).collect();
    let path = archive(
        "both_roms",
        &[
            (MONITOR_ENTRY, monitor.clone()),
            (MC6846_ENTRY, mc6846.clone()),
        ],
    );
    let roms = romset::load(&path).expect("a romset holding both entries");
    assert_eq!(roms.monitor.as_slice(), monitor.as_slice());
    assert_eq!(roms.mc6846.as_slice(), mc6846.as_slice());
}

/// The message names the missing entry and lists what the archive holds
/// instead, which is what tells someone they have the wrong machine's set.
#[test]
fn a_missing_entry_is_named_along_with_what_is_there() {
    let path = archive(
        "missing_entry",
        &[
            (MONITOR_ENTRY, vec![0; MONITOR_LEN]),
            ("to7.i29", vec![0; 16]),
        ],
    );
    let message = romset::load(&path).expect_err("no MC6846 ROM").to_string();
    assert!(
        message.contains(&format!("no `{MC6846_ENTRY}`")),
        "{message}"
    );
    assert!(message.contains(MONITOR_ENTRY), "{message}");
    assert!(message.contains("to7.i29"), "{message}");
}

#[test]
fn an_entry_of_the_wrong_size_is_refused() {
    let path = archive(
        "wrong_size",
        &[
            (MONITOR_ENTRY, vec![0; MONITOR_LEN - 1]),
            (MC6846_ENTRY, vec![0; MC6846_ROM_LEN]),
        ],
    );
    let message = romset::load(&path)
        .expect_err("a short monitor")
        .to_string();
    assert!(
        message.contains(&format!(
            "is {} bytes, expected {MONITOR_LEN}",
            MONITOR_LEN - 1
        )),
        "{message}"
    );
}
