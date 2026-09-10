//! `to7-tools k7-to-bas`, run for real on the two recorded fixtures.
//!
//! The listing rules are `to7_files::basic`'s and tested there; this runs
//! the command itself — argument parsing, the file it chooses, the bytes it
//! writes — and holds what comes out against the `.bas` each tape was typed
//! from.

use std::path::{Path, PathBuf};
use std::process::Command;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../to7-files/tests/fixtures")
}

/// A directory of its own for one test, emptied first.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("to7-k7-to-bas-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    dir
}

#[test]
fn each_fixture_lists_into_its_own_source() {
    let dir = scratch("fixtures");
    for name in ["hello", "essai"] {
        let output = dir.join(format!("{name}.bas"));
        let status = Command::new(env!("CARGO_BIN_EXE_to7-tools"))
            .arg("k7-to-bas")
            .arg(fixtures().join(format!("{name}.k7")))
            .arg("-o")
            .arg(&output)
            .status()
            .expect("the tool runs");
        assert!(status.success(), "{name}: {status}");

        let written = std::fs::read(&output).expect("the listing was written");
        let source =
            std::fs::read(fixtures().join(format!("{name}.bas"))).expect("the source reads");
        assert_eq!(written, source, "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Without `-o` the listing lands beside the tape, under the tape's name.
#[test]
fn without_an_output_the_listing_goes_beside_the_tape() {
    let dir = scratch("beside");
    let tape = dir.join("tape.k7");
    std::fs::copy(fixtures().join("hello.k7"), &tape).expect("the fixture copies");

    let status = Command::new(env!("CARGO_BIN_EXE_to7-tools"))
        .arg("k7-to-bas")
        .arg(&tape)
        .status()
        .expect("the tool runs");
    assert!(status.success());
    assert_eq!(
        std::fs::read_to_string(dir.join("tape.bas")).expect("written beside the tape"),
        "10 PRINT \"HELLO, WORLD\"\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
