//! Helpers shared by the tests that drive a real machine through BASIC.
//!
//! What lives here is what pilots **a machine**: booting it with the BASIC
//! cartridge in the slot, typing at its keyboard, reading its memory. What
//! builds a *tape* does not — a test that reads one and a test that writes
//! one have nothing to share there, and `cassette_load.rs` keeps its own
//! block builders.
//!
//! Each test file declares `mod common;` and takes what it needs, so most of
//! this module is unused in any one of them — hence the `dead_code`
//! allowance, which is per-module and not a licence to leave dead helpers
//! here.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use to7_core::{Cartridge, Key, Machine, System, Tape};
use to7_files::romset;

/// Where BASIC 1.0 keeps its program: the start pointer at `$611C` reads
/// `$65F5` on a machine that has just started BASIC, and that is where `LOAD`
/// copies a program to.
pub const PROGRAM_START: u16 = 0x65F5;

/// How long a key is held, and how long the machine runs after it comes back
/// up. Two hundred thousand cycles is a fifth of a second, which is longer
/// than the monitor's own repeat delay and short enough that a line of typing
/// costs about a second.
pub const HELD: u64 = 120_000;
pub const BETWEEN: u64 = 200_000;

/// The repository root, from this crate's manifest.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the workspace root is two levels up from this crate")
}

/// Where a character is on the Thomson keyboard: the key, and whether the
/// legend needs `Shift`.
///
/// The letters and the digits come from the machine's own table rather than
/// from a second copy of it; only the punctuation, whose entries are named
/// after the key and not after the character, is spelled out. The shifted
/// legends are `to7-desktop`'s keymap: `Shift` and `1` to `9` give `!"#$%&'()`.
#[must_use]
pub fn key_for(c: char) -> Option<(Key, bool)> {
    let pair = match c {
        '\n' => (Key::Enter, false),
        ' ' => (Key::Space, false),
        '@' => (Key::At, false),
        '*' => (Key::Star, false),
        '+' => (Key::Plus, false),
        '-' => (Key::Minus, false),
        '.' => (Key::Period, false),
        ',' => (Key::Comma, false),
        '/' => (Key::Slash, false),
        ':' => (Key::Star, true),
        ';' => (Key::Plus, true),
        '=' => (Key::Minus, true),
        '>' => (Key::Period, true),
        '<' => (Key::Comma, true),
        '?' => (Key::Slash, true),
        '!' => (Key::D1, true),
        '"' => (Key::D2, true),
        '(' => (Key::D8, true),
        ')' => (Key::D9, true),
        _ => {
            let name = c.to_ascii_lowercase().to_string();
            let entry = to7_core::keyboard::KEYS.iter().find(|e| e.name == name)?;
            (entry.key, false)
        }
    };
    Some(pair)
}

/// The machine, mid-run.
pub struct Session {
    pub system: System<Machine>,
}

impl Session {
    /// Runs for `cycles`, or until the CPU refuses an instruction.
    pub fn run(&mut self, cycles: u64) {
        let end = self.system.cpu().cycles + cycles;
        while self.system.cpu().cycles < end {
            if self.system.step().is_err() {
                return;
            }
        }
    }

    /// Types `text`, a key at a time, holding `Shift` where the legend needs
    /// it. A newline is `Enter`.
    ///
    /// The keyboard is a matrix and the machine sees keys, not characters:
    /// a shifted legend is two keys down at once, which is why `Shift` is
    /// pressed around the key rather than before it.
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let (key, shift) =
                key_for(c).unwrap_or_else(|| panic!("{c:?} is not on this keyboard"));
            if shift {
                self.system.bus_mut().set_key(Key::Shift, true);
                self.run(BETWEEN);
            }
            self.system.bus_mut().set_key(key, true);
            self.run(HELD);
            self.system.bus_mut().set_key(key, false);
            self.run(BETWEEN);
            if shift {
                self.system.bus_mut().set_key(Key::Shift, false);
                self.run(BETWEEN);
            }
        }
    }

    /// One byte of the machine's memory, without disturbing it.
    #[must_use]
    pub fn peek(&self, addr: u16) -> u8 {
        self.system.bus().peek(addr)
    }

    /// `len` bytes from `addr`.
    #[must_use]
    pub fn peek_bytes(&self, addr: u16, len: usize) -> Vec<u8> {
        (0..len).map(|i| self.peek(addr + i as u16)).collect()
    }
}

/// Boots with BASIC in the slot and `tape` in the reader, at the prompt.
///
/// `None` when the ROMs this needs are not in the working copy, with a
/// message saying which: they are not redistributable and are not in the
/// repository, so every test that wants one skips rather than fails.
///
/// `1` is held from the reset because that is the key the monitor's menu
/// wants and a held key needs no timing — the same trick `to7-dev-tools`' video
/// captures use. It types itself a few times before it is let go, so the
/// first thing typed here is an `Enter` to clear the line.
pub fn at_the_prompt(tape: Tape) -> Option<Session> {
    let romset = root().join("roms/to770.zip");
    let cartridge = root().join("roms/basic.m7");
    if !romset.exists() || !cartridge.exists() {
        eprintln!(
            "skipped: needs {} and {} — see roms/README.md",
            romset.display(),
            cartridge.display()
        );
        return None;
    }
    let roms = romset::load(&romset).expect("the romset loads");
    let image = std::fs::read(&cartridge).expect("the cartridge reads");
    let cartridge = Cartridge::load(&image).expect("the cartridge is a legal image");

    let mut machine = Machine::with_cartridge(&roms.monitor, &roms.mc6846, Some(cartridge));
    machine.set_key(Key::D1, true);
    machine.insert_cassette(tape);

    let mut session = Session {
        system: System::new(machine),
    };
    session.run(2_600_000);
    session.system.bus_mut().set_key(Key::D1, false);
    session.run(500_000);
    session.type_text("\n");
    Some(session)
}
