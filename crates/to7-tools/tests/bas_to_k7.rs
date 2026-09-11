//! `to7-tools bas-to-k7`, run for real.
//!
//! The tokenising and the blocks are `to7_files::basic`'s and tested there;
//! this runs the command — its arguments, the name it gives the program, the
//! file it writes — and holds the result against the two recordings of
//! BASIC's own `SAVE`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../to7-files/tests/fixtures")
}

/// A directory of its own for one test, emptied first.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("to7-bas-to-k7-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    dir
}

fn tool(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_to7-tools"))
        .args(args)
        .output()
        .expect("the tool runs")
}

/// Each source, written with no options but its name, is the recording `SAVE`
/// made of it: the name on the tape comes from the file's name.
#[test]
fn each_source_is_written_as_save_wrote_it() {
    let dir = scratch("fixtures");
    for name in ["hello", "essai"] {
        let source = dir.join(format!("{name}.bas"));
        std::fs::copy(fixtures().join(format!("{name}.bas")), &source).expect("the source copies");

        let out = tool(&["bas-to-k7".as_ref(), source.as_os_str()]);
        assert!(
            out.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );

        let written =
            std::fs::read(dir.join(format!("{name}.k7"))).expect("written beside the source");
        let recorded =
            std::fs::read(fixtures().join(format!("{name}.k7"))).expect("the recording reads");
        assert_eq!(written, recorded, "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--name` is the name on the tape, and `-o` the file.
#[test]
fn the_name_and_the_output_can_be_given() {
    let dir = scratch("named");
    let output = dir.join("out.k7");
    let out = tool(&[
        "bas-to-k7".as_ref(),
        fixtures().join("hello.bas").as_os_str(),
        "-o".as_ref(),
        output.as_os_str(),
        "--name".as_ref(),
        "HELLO".as_ref(),
    ]);
    assert!(out.status.success());
    assert_eq!(
        std::fs::read(&output).expect("written where asked"),
        std::fs::read(fixtures().join("hello.k7")).expect("the recording reads")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Written, then listed: the text comes back.
#[test]
fn a_program_written_and_listed_comes_back() {
    let dir = scratch("round-trip");
    let source = dir.join("prog.bas");
    let text = "10 CLS\n20 FOR I=1 TO 3:PRINT \"LIGNE\";I:NEXT I\n30 IF I>3 THEN END ELSE 20\n";
    std::fs::write(&source, text).expect("the source writes");
    let tape = dir.join("prog.k7");
    let listed = dir.join("listed.bas");

    assert!(
        tool(&["bas-to-k7".as_ref(), source.as_os_str()])
            .status
            .success()
    );
    assert!(
        tool(&[
            "k7-to-bas".as_ref(),
            tape.as_os_str(),
            "-o".as_ref(),
            listed.as_os_str()
        ])
        .status
        .success()
    );
    assert_eq!(std::fs::read_to_string(&listed).expect("listed"), text);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A line the machine could not have taken is refused, naming the line, and
/// nothing is written.
#[test]
fn a_line_without_a_number_is_refused_and_nothing_written() {
    let dir = scratch("refused");
    let source = dir.join("bad.bas");
    std::fs::write(&source, "10 CLS\nPRINT\n").expect("the source writes");

    let out = tool(&["bas-to-k7".as_ref(), source.as_os_str()]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("line 2"));
    assert!(!dir.join("bad.k7").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
