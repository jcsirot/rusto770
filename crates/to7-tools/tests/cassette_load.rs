//! The whole cassette chain, with BASIC 1.0 doing the reading.
//!
//! Every other cassette test stops short of the one thing that matters: that
//! the **ROM's own routine** can read what we produce. This one does not. It
//! boots the machine with the BASIC cartridge in the slot, puts a synthetic
//! tape in the reader, types `LOAD` on the keyboard, and waits.
//!
//! Nothing is simulated on the way: the signal is built from the blocks, the
//! monitor's cassette routine at `$F15C` demodulates it a bit at a time off
//! bit 7 of the MC6846's port, BASIC's block reader at `$3AA7` finds the
//! marker, reads the type and the size, checks the checksum and copies the
//! data into its own buffer. If any one of those is wrong the test fails.
//!
//! # `LOAD`, not `CLOAD`
//!
//! The milestone that asked for this called the command `CLOAD`, which is
//! what Microsoft BASIC calls it elsewhere. **BASIC 1.0 on a TO7/70 does not
//! have it**: its keyword table holds `LOAD`, `SAVE`, `SKIPF` and `MOTOR`,
//! and `CLOAD` typed at the prompt is a syntax error. Checked by searching
//! the cartridge image for the words themselves.
//!
//! # What this asserts, and what it deliberately does not
//!
//! It asserts that the bytes on the tape arrive, unchanged, where BASIC's
//! block reader puts them, and that the loader finishes and gives the prompt
//! back rather than stopping on an I/O error. That is the cassette working.
//!
//! It does **not** assert that a listing appears. What BASIC then does with
//! those bytes depends on the file's own conventions — which mode byte, how
//! long a data block is, what terminates a line — and those are properties of
//! a `.k7` file rather than of the machine reading it. A synthetic tape can
//! prove the tape reader; only a real dump can settle the conventions, and a
//! real dump is not ours to commit.

use std::path::{Path, PathBuf};

use to7_core::{Cartridge, Key, Machine, System};
use to7_files::{k7, romset};

/// Where BASIC's block reader puts a block's data.
///
/// `$3AA8: LDX #$62B2`, the instruction before the loop that waits for the
/// marker. Reading a ROM's internals in a test is worth a word: the
/// alternative is to assert on the screen, and a screen says "something
/// happened" where this says "these bytes, and no others, came off the tape".
const BLOCK_BUFFER: u16 = 0x62B2;

/// How long a key is held, and how long the machine runs after it comes back
/// up. Two hundred thousand cycles is a fifth of a second, which is longer
/// than the monitor's own repeat delay and short enough that a line of typing
/// costs about a second.
const HELD: u64 = 120_000;
const BETWEEN: u64 = 200_000;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the workspace root is two levels up from this crate")
}

/// A tape carrying one named program, built from the block format.
///
/// **Ten filler bytes between blocks and not four**, and that number is not
/// arbitrary: BASIC's reader at `$3AAB` demands *five consecutive `$FF`
/// bytes* before it will look for the `$01 $3C` marker, restarting its count
/// at every byte that is not one. A tape with four never synchronises, and
/// the machine sits in the ROM's byte reader for ever waiting for a block
/// that it is looking straight at. That was found here, by watching it
/// happen.
fn tape(payload: &[u8]) -> to7_core::Tape {
    let mut file = Vec::new();
    for (kind, data) in [
        (
            k7::Kind::Start,
            k7::start_block_data("TEST", "BAS", 0x00, 0x00),
        ),
        (k7::Kind::Data, payload.to_vec()),
        (k7::Kind::End, Vec::new()),
    ] {
        file.extend([k7::FILLER; 10]);
        file.extend(k7::block_bytes(kind, &data));
    }
    k7::parse(&file)
        .expect("the tape this test builds is a legal image")
        .tape()
}

/// The machine, mid-run.
struct Session {
    system: System<Machine>,
}

impl Session {
    fn run(&mut self, cycles: u64) {
        let end = self.system.cpu().cycles + cycles;
        while self.system.cpu().cycles < end {
            if self.system.step().is_err() {
                return;
            }
        }
    }

    /// Types a line, a key at a time.
    fn type_keys(&mut self, keys: &[Key]) {
        for &key in keys {
            self.system.bus_mut().set_key(key, true);
            self.run(HELD);
            self.system.bus_mut().set_key(key, false);
            self.run(BETWEEN);
        }
    }

    fn peek(&self, addr: u16) -> u8 {
        self.system.bus().peek(addr)
    }
}

/// Boots with BASIC in the slot and the tape in the reader, at the prompt.
///
/// `1` is held from the reset because that is the key the monitor's menu
/// wants and a held key needs no timing — the same trick `to7-tools`' video
/// captures use. It types itself a few times before it is let go, so the
/// first thing typed here is an `Enter` to clear the line.
fn at_the_prompt(payload: &[u8]) -> Option<Session> {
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
    machine.insert_cassette(tape(payload));

    let mut session = Session {
        system: System::new(machine),
    };
    session.run(2_600_000);
    session.system.bus_mut().set_key(Key::D1, false);
    session.run(500_000);
    session.type_keys(&[Key::Enter]);
    Some(session)
}

/// The payoff: `LOAD` typed at BASIC's prompt reads our tape, and every byte
/// of it arrives where the ROM puts it.
#[test]
fn basic_reads_a_tape_we_built() {
    let payload = b"10 END\r";
    let Some(mut session) = at_the_prompt(payload) else {
        return;
    };

    assert!(
        session.system.bus().cassette().is_some_and(|c| !c.motor()),
        "the motor must be off until a program asks for it"
    );

    session.type_keys(&[Key::L, Key::O, Key::A, Key::D, Key::Enter]);
    assert!(
        session
            .system
            .bus()
            .cassette()
            .is_some_and(to7_core::Cassette::motor),
        "LOAD did not start the motor"
    );

    // The synchronisation run alone is 1.11 s of tape, and the whole tape is
    // about five. Forty million cycles is long enough for the loader to
    // finish and stop the motor, and short enough to notice that it has not.
    session.run(40_000_000);

    let read_back: Vec<u8> = (0..payload.len())
        .map(|i| session.peek(BLOCK_BUFFER + i as u16))
        .collect();
    assert_eq!(
        read_back, payload,
        "what BASIC read off the tape is not what was recorded on it"
    );

    assert!(
        session.system.bus().cassette().is_some_and(|c| !c.motor()),
        "the loader never finished: the motor is still running"
    );
}

/// The command really is `LOAD`. `CLOAD` is not in the cartridge at all, and
/// a test that typed it would be testing a syntax error.
#[test]
fn basic_has_load_and_not_cload() {
    let cartridge = root().join("roms/basic.m7");
    if !cartridge.exists() {
        eprintln!("skipped: no {} — see roms/README.md", cartridge.display());
        return;
    }
    // A keyword table stores its words with the top bit set on the last
    // character, so the search is over the low seven bits.
    let image: Vec<u8> = std::fs::read(&cartridge)
        .expect("the cartridge reads")
        .iter()
        .map(|b| b & 0x7F)
        .collect();
    let holds = |word: &[u8]| image.windows(word.len()).any(|w| w == word);

    assert!(holds(b"LOAD"), "BASIC 1.0 has LOAD");
    assert!(holds(b"SKIPF"), "and SKIPF, which searches by name");
    assert!(
        holds(b"MOTOR"),
        "and MOTOR, which is the line this milestone wired"
    );
    assert!(
        !holds(b"CLOAD"),
        "and no CLOAD, whatever other Microsoft BASICs call it"
    );
}
