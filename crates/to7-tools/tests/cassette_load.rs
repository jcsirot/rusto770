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
//! # What this asserts
//!
//! That a tokenised BASIC program recorded the way BASIC's own `SAVE` records
//! one — a twenty-byte start block, then a data block holding `$FF`, the
//! program's length and the program — comes back from `LOAD` byte for byte in
//! the place BASIC keeps its program, and that the loader finishes and gives
//! the prompt back rather than stopping on an I/O error.
//!
//! The layout was read off a recording of `SAVE` on a real TO7/70 ROM set,
//! decoded with `to7-tools wav-to-k7`: nothing in it is guessed.

use std::path::{Path, PathBuf};

use to7_core::{Cartridge, Key, Machine, System};
use to7_files::{k7, romset};

/// Where BASIC 1.0 keeps its program: the start pointer at `$611C` reads
/// `$65F5` on a machine that has just started BASIC, and that is where
/// `LOAD` copies a program to.
const PROGRAM_START: u16 = 0x65F5;

/// BASIC 1.0's token for `PRINT`, as the recording of `SAVE` carries it.
const PRINT: u8 = 0xAB;

/// BASIC 1.0's token for `REM`.
const REM: u8 = 0x8C;

/// A tokenised program laid out at [`PROGRAM_START`]: each line the link to
/// the next, its number and its tokens, then a zero; two more zeros end the
/// program.
///
/// The links are absolute addresses, which is why the program has to be laid
/// out for the place `LOAD` puts it.
fn tokenised(lines: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut program = Vec::new();
    for (number, tokens) in lines {
        let next = PROGRAM_START + (program.len() + 2 + 2 + tokens.len() + 1) as u16;
        program.extend(next.to_be_bytes());
        program.extend(number.to_be_bytes());
        program.extend(tokens);
        program.push(0x00);
    }
    program.extend([0x00, 0x00]);
    program
}

/// `10 PRINT "HI"`, which fits in one block.
fn program() -> Vec<u8> {
    tokenised(&[(10, vec![PRINT, b' ', b'"', b'H', b'I', b'"'])])
}

/// Twelve `REM` lines of forty characters: about 560 bytes, three blocks.
fn long_program() -> Vec<u8> {
    let lines: Vec<(u16, Vec<u8>)> = (1..=12u16)
        .map(|n| {
            let mut tokens = vec![REM, b' '];
            tokens.extend(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ 0123456789 ".iter().copied());
            (n * 10, tokens)
        })
        .collect();
    tokenised(&lines)
}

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

/// A tape carrying one named program, built the way `SAVE` builds one.
///
/// **Ten filler bytes before each block**, which is what `SAVE` writes, and
/// the number matters: BASIC's reader at `$3AAB` demands *five consecutive
/// `$FF` bytes* before it will look for the `$01 $3C` marker, restarting its
/// count at every byte that is not one. A tape with four never synchronises.
fn tape(program: &[u8]) -> to7_core::Tape {
    let mut blocks = vec![(
        k7::Kind::Start,
        k7::start_block_data("HI", "BAS", 0x00, 0x00),
    )];
    blocks.extend(
        k7::basic_program_blocks(program)
            .into_iter()
            .map(|data| (k7::Kind::Data, data)),
    );
    blocks.push((k7::Kind::End, Vec::new()));
    let mut file = Vec::new();
    for (kind, data) in blocks {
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

/// The payoff: `LOAD` typed at BASIC's prompt reads a program off a tape we
/// built, and it lands, byte for byte, where BASIC keeps its program.
#[test]
fn basic_loads_a_program_from_a_tape_we_built() {
    let program = program();
    let Some(mut session) = at_the_prompt(tape(&program)) else {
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

    let loaded: Vec<u8> = (0..program.len())
        .map(|i| session.peek(PROGRAM_START + i as u16))
        .collect();
    assert_eq!(
        loaded, program,
        "the program in memory is not the one on the tape"
    );
    assert!(
        session.system.bus().cassette().is_some_and(|c| !c.motor()),
        "the loader never finished: the motor is still running"
    );
}

/// The same with a program long enough to need three data blocks: the
/// header in the first, the rest of the stream continuing across the others.
#[test]
fn basic_loads_a_program_that_spans_several_blocks() {
    let program = long_program();
    assert!(
        k7::basic_program_blocks(&program).len() >= 3,
        "the test program is meant to need three blocks"
    );
    let Some(mut session) = at_the_prompt(tape(&program)) else {
        return;
    };
    session.type_keys(&[Key::L, Key::O, Key::A, Key::D, Key::Enter]);
    session.run(60_000_000);

    let loaded: Vec<u8> = (0..program.len())
        .map(|i| session.peek(PROGRAM_START + i as u16))
        .collect();
    assert_eq!(
        loaded, program,
        "the program in memory is not the one on the tape"
    );
    assert!(
        session.system.bus().cassette().is_some_and(|c| !c.motor()),
        "the loader never finished: the motor is still running"
    );
}

/// A program BASIC itself saved — recorded, decoded, and committed as a
/// fixture — loads on our machine into exactly the bytes it carries.
///
/// The synthetic tapes above prove the reader against the format as it is
/// understood; this one proves it against the machine's own writer.
#[test]
fn basic_loads_a_program_that_basic_saved() {
    let path = root().join("crates/to7-files/tests/fixtures/essai.k7");
    let k7 = k7::load(&path).unwrap_or_else(|e| panic!("{e}"));
    let stream: Vec<u8> = k7
        .blocks
        .iter()
        .filter(|b| b.kind == k7::Kind::Data)
        .flat_map(|b| b.data.iter().copied())
        .collect();
    let program = stream[3..].to_vec();

    let Some(mut session) = at_the_prompt(k7.tape()) else {
        return;
    };
    session.type_keys(&[Key::L, Key::O, Key::A, Key::D, Key::Enter]);
    session.run(60_000_000);

    let loaded: Vec<u8> = (0..program.len())
        .map(|i| session.peek(PROGRAM_START + i as u16))
        .collect();
    assert_eq!(
        loaded, program,
        "the program in memory is not the one BASIC saved"
    );
    assert!(
        session.system.bus().cassette().is_some_and(|c| !c.motor()),
        "the loader never finished: the motor is still running"
    );
}

/// A file image of one named program, with `filler` in front of each block.
fn image(program: &[u8], filler: &[u8]) -> Vec<u8> {
    let mut blocks = vec![(
        k7::Kind::Start,
        k7::start_block_data("HI", "BAS", 0x00, 0x00),
    )];
    blocks.extend(
        k7::basic_program_blocks(program)
            .into_iter()
            .map(|data| (k7::Kind::Data, data)),
    );
    blocks.push((k7::Kind::End, Vec::new()));
    let mut file = Vec::new();
    for (kind, data) in blocks {
        file.extend(filler);
        file.extend(k7::block_bytes(kind, &data));
    }
    file
}

/// A dump's defects — junk before the leader, and every run of leader
/// starting with a `$DC` — do not reach the machine: the tape carries true
/// `$FF` filler, and the program loads.
#[test]
fn basic_loads_a_dump_with_imperfect_filler() {
    let program = program();
    let mut dump = vec![0x12, 0x34];
    let mut filler = vec![0xDC];
    filler.extend([k7::FILLER; 9]);
    dump.extend(image(&program, &filler));
    let k7 = k7::parse(&dump).expect("a dump's noise is not an error");
    assert!(k7.irregular_filler > 0);

    let Some(mut session) = at_the_prompt(k7.tape()) else {
        return;
    };
    session.type_keys(&[Key::L, Key::O, Key::A, Key::D, Key::Enter]);
    session.run(40_000_000);

    let loaded: Vec<u8> = (0..program.len())
        .map(|i| session.peek(PROGRAM_START + i as u16))
        .collect();
    assert_eq!(loaded, program);
}

/// A block whose checksum does not match is put on the tape as it is, and it
/// is BASIC that refuses it: the loader stops, and the program is not in
/// memory.
#[test]
fn basic_itself_refuses_a_block_whose_checksum_is_wrong() {
    let program = program();
    let mut file = image(&program, &[k7::FILLER; 10]);
    // The data block's checksum: the end block and its filler follow it.
    let at = file.len() - 5 - 10 - 1;
    file[at] ^= 0x01;
    let k7 = k7::parse(&file).expect("a damaged block is not an error");
    assert_eq!(k7.damaged().len(), 1);

    let Some(mut session) = at_the_prompt(k7.tape()) else {
        return;
    };
    session.type_keys(&[Key::L, Key::O, Key::A, Key::D, Key::Enter]);
    session.run(40_000_000);

    let loaded: Vec<u8> = (0..program.len())
        .map(|i| session.peek(PROGRAM_START + i as u16))
        .collect();
    assert_ne!(loaded, program, "BASIC loaded a block with a bad checksum");
    assert!(
        session.system.bus().cassette().is_some_and(|c| !c.motor()),
        "the loader should have stopped on the error"
    );
}

/// A program written from its text — tokenised as typing it would be, saved
/// as `SAVE` would save it — loads, byte for byte where BASIC keeps it.
#[test]
fn basic_loads_a_program_written_from_its_text() {
    let text = "10 CLS\n\
                20 FOR I=1 TO 3:PRINT \"LIGNE\";I:NEXT I\n\
                30 IF I>3 THEN GOSUB 100 ELSE 20\n\
                40 A$=LEFT$(\"TO7/70\",3):PRINT A$;LEN(A$)\n\
                50 END\n\
                100 PRINT \"FIN\":RETURN\n";
    let program = to7_files::basic::tokenise(text).expect("a program BASIC would take");
    let image = to7_files::basic::save("TEXTE", &program);
    let k7 = k7::parse(&image).expect("what save writes is a legal image");

    let Some(mut session) = at_the_prompt(k7.tape()) else {
        return;
    };
    session.type_keys(&[Key::L, Key::O, Key::A, Key::D, Key::Enter]);
    session.run(40_000_000);

    let loaded: Vec<u8> = (0..program.len())
        .map(|i| session.peek(PROGRAM_START + i as u16))
        .collect();
    assert_eq!(loaded, program);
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
