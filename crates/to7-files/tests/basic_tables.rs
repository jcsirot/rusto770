//! The keyword tables in `to7_files::basic` against the cartridge they were
//! transcribed from.
//!
//! The tables are written into the code so that listing a program needs no
//! ROM. That makes them a copy, and a copy can drift or be mistyped; this is
//! the check, whenever the cartridge is there to check against. It skips,
//! saying so, when it is not — see `roms/README.md`.

use std::path::{Path, PathBuf};

use to7_files::basic::{FUNCTIONS, STATEMENTS};

/// Where BASIC keeps the descriptors of its keyword tables before copying
/// them to RAM: per table, a count, the address of the words, and the
/// address of the handlers.
const DESCRIPTORS: usize = 0x38A9;

fn cartridge() -> Option<Vec<u8>> {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../roms/basic.m7");
    let bytes = std::fs::read(&path).ok();
    if bytes.is_none() {
        eprintln!("skipped: no {} — see roms/README.md", path.display());
    }
    bytes
}

/// The words of the table whose descriptor is at `at`: each word ends at the
/// byte with its top bit set.
fn table(rom: &[u8], at: usize) -> Vec<String> {
    let count = usize::from(rom[at]);
    let mut words = Vec::with_capacity(count);
    let mut i = usize::from(u16::from_be_bytes([rom[at + 1], rom[at + 2]]));
    for _ in 0..count {
        let mut word = String::new();
        loop {
            let byte = rom[i];
            i += 1;
            word.push(char::from(byte & 0x7F));
            if byte & 0x80 != 0 {
                break;
            }
        }
        words.push(word);
    }
    words
}

#[test]
fn the_statement_table_is_the_cartridges() {
    let Some(rom) = cartridge() else { return };
    assert_eq!(table(&rom, DESCRIPTORS), STATEMENTS);
}

#[test]
fn the_function_table_is_the_cartridges() {
    let Some(rom) = cartridge() else { return };
    assert_eq!(table(&rom, DESCRIPTORS + 5), FUNCTIONS);
}
