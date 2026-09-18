//! Two programs as BASIC 1.0's `SAVE` really wrote them.
//!
//! Every other `.k7` in the tests is built from the format as it is
//! understood; these two were written by the machine, recorded, and decoded
//! — see `tests/fixtures/README.md`. So they are the check that the
//! understanding is right: the parser has to accept them, and the layout the
//! synthetic tapes follow has to be the one they have.

use std::path::{Path, PathBuf};

use to7_files::k7::{self, K7, Kind};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn load(name: &str) -> K7 {
    k7::load(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The data blocks, joined: the stream `SAVE` wrote.
fn stream(k7: &K7) -> Vec<u8> {
    k7.blocks
        .iter()
        .filter(|b| b.kind == Kind::Data)
        .flat_map(|b| b.data.iter().copied())
        .collect()
}

/// Both files parse, checksums and all, and each is one program: a start
/// block, its data, an end block, with ten filler bytes before each.
#[test]
fn both_recordings_parse_as_one_program_each() {
    for (name, program) in [("hello.k7", "HELLO"), ("essai.k7", "ESSAI")] {
        let k7 = load(name);
        let programs = k7.programs();
        assert_eq!(programs.len(), 1, "{name}");
        assert_eq!(programs[0].name, program, "{name}");
        assert_eq!(programs[0].extension, "BAS", "{name}");
        assert_eq!(
            (programs[0].file_type, programs[0].mode),
            (0x00, 0x00),
            "{name}"
        );

        assert_eq!(
            k7.blocks.first().map(|b| b.kind),
            Some(Kind::Start),
            "{name}"
        );
        assert_eq!(k7.blocks.last().map(|b| b.kind), Some(Kind::End), "{name}");
        assert!(
            k7.blocks.iter().all(|b| b.filler == 10),
            "{name}: ten fillers"
        );
        assert!(k7.raw.is_empty(), "{name}");
    }
}

/// The start block is twenty bytes, laid out the way `start_block_data`
/// lays it out — which is how the synthetic tapes are built.
#[test]
fn the_start_block_is_the_layout_the_builder_writes() {
    let k7 = load("hello.k7");
    assert_eq!(
        k7.blocks[0].data,
        k7::start_block_data("HELLO", "BAS", 0x00, 0x00)
    );
}

/// The data blocks carry `$FF`, the length and the program, cut into blocks
/// of 255 — exactly what `basic_program_blocks` produces from the program
/// alone.
#[test]
fn the_data_blocks_are_the_layout_the_builder_writes() {
    for (name, length, sizes) in [
        ("hello.k7", 23, vec![26]),
        ("essai.k7", 390, vec![255, 138]),
    ] {
        let k7 = load(name);
        let stream = stream(&k7);
        assert_eq!(stream[0], 0xFF, "{name}");
        assert_eq!(
            (usize::from(stream[1]) << 8) | usize::from(stream[2]),
            length,
            "{name}"
        );
        let program = &stream[3..];
        assert_eq!(program.len(), length, "{name}");

        let blocks: Vec<Vec<u8>> = k7
            .blocks
            .iter()
            .filter(|b| b.kind == Kind::Data)
            .map(|b| b.data.clone())
            .collect();
        assert_eq!(
            blocks.iter().map(Vec::len).collect::<Vec<_>>(),
            sizes,
            "{name}"
        );
        assert_eq!(k7::basic_program_blocks(program), blocks, "{name}");
    }
}

/// The program ends where a tokenised program ends: a line's zero, then a
/// zero link.
#[test]
fn each_program_ends_with_a_zero_link() {
    for name in ["hello.k7", "essai.k7"] {
        let stream = stream(&load(name));
        assert_eq!(stream[stream.len() - 3..], [0x00, 0x00, 0x00], "{name}");
    }
}

/// The listing of each recording is its `.bas`, exactly: every character,
/// every space as typed, and the two typing mistakes.
#[test]
fn each_recording_lists_as_its_source() {
    for name in ["hello", "essai"] {
        let k7 = load(&format!("{name}.k7"));
        let files = k7.files();
        assert_eq!(files.len(), 1, "{name}");
        let listing =
            to7_files::basic::listing(&files[0]).unwrap_or_else(|e| panic!("{name}: {e}"));
        let source =
            std::fs::read_to_string(fixture(&format!("{name}.bas"))).expect("the source reads");
        assert_eq!(listing, source, "{name}");
    }
}

/// Each `.bas`, stored the way typing it would store it, is the program its
/// recording carries: the same bytes, links and all.
#[test]
fn each_source_tokenises_into_its_recording() {
    for name in ["hello", "essai"] {
        let source =
            std::fs::read_to_string(fixture(&format!("{name}.bas"))).expect("the source reads");
        let stored = to7_files::basic::tokenise(&source).unwrap_or_else(|e| panic!("{name}: {e}"));
        let recorded = stream(&load(&format!("{name}.k7")))[3..].to_vec();
        assert_eq!(stored, recorded, "{name}");
    }
}

/// And the whole way: each `.bas`, tokenised and saved, is its recording, byte
/// for byte — the filler, the start block, every data block and its
/// checksum, the end block.
#[test]
fn each_source_saves_into_its_recording_byte_for_byte() {
    for (name, tape_name) in [("hello", "HELLO"), ("essai", "ESSAI")] {
        let source =
            std::fs::read_to_string(fixture(&format!("{name}.bas"))).expect("the source reads");
        let program = to7_files::basic::tokenise(&source).unwrap_or_else(|e| panic!("{name}: {e}"));
        let saved = to7_files::basic::save(tape_name, &program);
        let recorded = std::fs::read(fixture(&format!("{name}.k7"))).expect("the recording reads");
        assert_eq!(saved, recorded, "{name}");
    }
}
