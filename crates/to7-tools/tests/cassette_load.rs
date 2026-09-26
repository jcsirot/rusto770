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

use to7_files::k7;

mod common;

use common::{PROGRAM_START, at_the_prompt, root};

/// BASIC 1.0's token for `PRINT`, as the recording of `SAVE` carries it.
const PRINT: u8 = 0xAB;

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

/// A file image of one named program, built the way `SAVE` builds one.
///
/// **Ten filler bytes before each block**, which is what `SAVE` writes, and
/// the number matters: BASIC's reader at `$3AAB` demands *five consecutive
/// `$FF` bytes* before it will look for the `$01 $3C` marker, restarting its
/// count at every byte that is not one. A tape with four never synchronises.
fn image(program: &[u8]) -> Vec<u8> {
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
    file
}

/// The same program, as the signal the reader plays.
fn tape(program: &[u8]) -> to7_core::Tape {
    k7::parse(&image(program))
        .expect("the tape this test builds is a legal image")
        .tape()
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

    session.type_text("LOAD\n");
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

    let loaded = session.peek_bytes(PROGRAM_START, program.len());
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
    session.type_text("LOAD\n");
    session.run(60_000_000);

    let loaded = session.peek_bytes(PROGRAM_START, program.len());
    assert_eq!(
        loaded, program,
        "the program in memory is not the one BASIC saved"
    );
    assert!(
        session.system.bus().cassette().is_some_and(|c| !c.motor()),
        "the loader never finished: the motor is still running"
    );
}

/// A block whose checksum does not match is put on the tape as it is, and it
/// is BASIC that refuses it: the loader stops, and the program is not in
/// memory.
#[test]
fn basic_itself_refuses_a_block_whose_checksum_is_wrong() {
    let program = program();
    let mut file = image(&program);
    // The data block's checksum: the end block and its filler follow it.
    let at = file.len() - 5 - 10 - 1;
    file[at] ^= 0x01;
    let k7 = k7::parse(&file).expect("a damaged block is not an error");
    assert_eq!(k7.damaged().len(), 1);

    let Some(mut session) = at_the_prompt(k7.tape()) else {
        return;
    };
    session.type_text("LOAD\n");
    session.run(40_000_000);

    let loaded = session.peek_bytes(PROGRAM_START, program.len());
    assert_ne!(loaded, program, "BASIC loaded a block with a bad checksum");
    assert!(
        session.system.bus().cassette().is_some_and(|c| !c.motor()),
        "the loader should have stopped on the error"
    );
}
