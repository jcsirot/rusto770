//! A picture drawn on the real machine, from a tape this crate wrote.
//!
//! `img_to_k7`'s own tests stop at the bytes: they check that the tape names a
//! binary file, that the segment says where it loads, and that the two pages
//! sit where the loader will read them. None of that says the loader **works**
//! — that its read-modify-write of the MC6846's port picks the right page,
//! that its copy loop moves the right 8000 bytes, or that `LOADM` accepts a
//! sixteen-kilobyte file at all.
//!
//! So this test does what a person does: it boots the machine with the BASIC
//! cartridge, puts the tape in the reader, types `LOADM`, waits for the tape
//! to go by, types `EXEC` at the loader's address, and then reads video RAM
//! and compares it with the pages the encoder produced.
//!
//! # Why `LOADM` and `EXEC` rather than `LOADM"NAME",,R`
//!
//! `,,R` is what a user types and it is what the tool prints. It needs a
//! quoted name, and a quote needs the shift key, which is more keyboard
//! plumbing than this test is worth. `LOADM` with no name takes the next file
//! on the tape, which is the only one here, and `EXEC` with the address in
//! decimal does the rest. Both are BASIC 1.0 keywords; `EXEC`'s jump was
//! checked against a witness program before this test was written.
//!
//! # What it costs
//!
//! Sixteen kilobytes at the speed of a real cassette is about 225 million
//! cycles, near four minutes of machine time. The test runs them in some
//! thirty seconds in a debug build and a few in a release one, which is the
//! whole argument for having it: nobody is going to sit through four minutes
//! by hand twice, and this is the only test that can fail on the loader
//! itself.

use std::path::{Path, PathBuf};

use to7_core::{Cartridge, Key, Machine, System};
use to7_files::{k7, romset};

use to7_tools::img_to_k7;

/// How long a key is held, and how long the machine runs after it comes back
/// up. The same numbers as `cassette_load`, for the same reason: longer than
/// the monitor's repeat delay, short enough that a typed line costs about a
/// second.
const HELD: u64 = 120_000;
const BETWEEN: u64 = 200_000;

/// Long enough for the whole tape: the load takes about 225 million cycles,
/// and this leaves room for the leader and the prompt.
const TAPE_CYCLES: u64 = 280_000_000;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the workspace root is two levels up from this crate")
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
}

/// Boots with BASIC in the slot and `tape` in the reader, at the prompt.
///
/// `1` is held from the reset because that is the key the monitor's menu
/// wants, the same trick `cassette_load` uses. `None` when the ROMs are not
/// there, which is a skip rather than a failure: they are not in this
/// repository.
fn at_the_prompt(tape: to7_core::Tape) -> Option<Session> {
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
    session.type_keys(&[Key::Enter]);
    Some(session)
}

/// A picture whose every group of eight pixels differs from its neighbours,
/// so that a page copied to the wrong place, or one byte out, shows.
///
/// The colours are the palette's own, so the encoder can reproduce the
/// picture exactly and the comparison is against what was asked for rather
/// than against whatever was the nearest colour.
fn picture() -> Vec<[u8; 3]> {
    let palette = to7_core::video::palette();
    let mut pixels = Vec::with_capacity(to7_core::video::WIDTH * to7_core::video::HEIGHT);
    for group in 0..to7_core::video::SCANNED_PER_PAGE {
        let foreground = palette[group % 16];
        let background = palette[(group / 7) % 16];
        let pattern = (group * 37) as u8;
        for bit in 0..8 {
            pixels.push(if pattern & (0x80 >> bit) != 0 {
                foreground
            } else {
                background
            });
        }
    }
    pixels
}

/// The digits of `address`, as keys, so that `EXEC` can be given it in
/// decimal — BASIC 1.0's hexadecimal notation is not what this test is here
/// to establish.
fn digits(address: u16) -> Vec<Key> {
    let keys = [
        Key::D0,
        Key::D1,
        Key::D2,
        Key::D3,
        Key::D4,
        Key::D5,
        Key::D6,
        Key::D7,
        Key::D8,
        Key::D9,
    ];
    address
        .to_string()
        .chars()
        .map(|c| keys[c.to_digit(10).expect("a decimal digit") as usize])
        .collect()
}

/// The payoff: a tape `img-to-k7` wrote, read by `LOADM` and run by `EXEC`,
/// puts the encoder's own two pages in video RAM.
#[test]
fn a_tape_we_wrote_draws_its_picture_on_the_machine() {
    let pages = img_to_k7::encode_picture(&picture());
    let image = img_to_k7::tape("PICTURE", &pages);
    let tape = k7::parse(&image)
        .expect("the tape this test writes is a legal image")
        .tape();

    let Some(mut session) = at_the_prompt(tape) else {
        return;
    };

    // LOADM, with no name: the next file on the tape.
    session.type_keys(&[Key::L, Key::O, Key::A, Key::D, Key::M, Key::Enter]);
    session.run(TAPE_CYCLES);
    // RAM is $FF at power-on, so this says the tape arrived at all — and it
    // fails first, and clearly, if the load never happened.
    assert_ne!(
        session.system.bus().peek(img_to_k7::LOAD),
        0xFF,
        "nothing was loaded at ${:04X}",
        img_to_k7::LOAD
    );

    let mut keys = vec![Key::E, Key::X, Key::E, Key::C, Key::Space];
    keys.extend(digits(img_to_k7::LOAD));
    keys.push(Key::Enter);
    session.type_keys(&keys);
    session.run(5_000_000);

    let video = session.system.bus().video_ram();
    let (forme, couleur) = video.split_at(video.len() / 2);
    assert_eq!(
        &forme[..pages.forme.len()],
        &pages.forme[..],
        "the forme page the loader copied"
    );
    assert_eq!(
        &couleur[..pages.couleur.len()],
        &pages.couleur[..],
        "the couleur page the loader copied"
    );
}
