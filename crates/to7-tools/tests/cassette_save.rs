//! The whole cassette chain the other way round, with BASIC 1.0 writing.
//!
//! `cassette_load.rs` proves the machine can read a tape we built. This one
//! proves it can write one: it boots BASIC, types a program, puts the
//! recording head down on a blank tape and types `SAVE`. What comes off the
//! tape afterwards is decoded, parsed as a `.k7`, and then **put back into a
//! second machine, which loads it**.
//!
//! Every link is the real one. The monitor's writer at `$F116` clocks the
//! MC6846's timer for each half-period; `to7-core`'s recording head measures
//! the intervals between the edges that timer drives on `CTO` and decodes
//! them into bits; `to7-files` undoes the framing and parses the blocks. A
//! round trip through our own encoder alone would prove nothing — two
//! matching mistakes cancel — so this checks the tape's own bytes against the
//! memory they came from, halfway along, and the tape that goes back in is
//! rebuilt from the parsed file rather than replayed from the recorded bits.
//!
//! # What a program is, and what is beyond it
//!
//! The comparison is over the program's own length, read from the linked
//! list BASIC stores it as, and not over a fixed window. What lies past a
//! program belongs to nobody: `$FF` on a machine that has just started, and
//! a zero byte on one that has just loaded — `LOAD` terminates what it has
//! copied, and the tape does not carry that byte. The data block's header
//! says so: it records eight bytes for a program that occupies eight.

mod common;

use common::{PROGRAM_START, Session, at_the_prompt};
use to7_core::Tape;
use to7_files::k7;

#[test]
fn a_program_basic_saved_comes_back_when_basic_loads_it() {
    // Start on a blank tape, with the recording head down.
    let Some(mut session) = at_the_prompt(Tape::new()) else {
        return;
    };
    session.system.bus_mut().set_cassette_recording(true);

    // Type a program, then save it under a name.
    session.type_text("10 END\n");
    let written = session.peek_bytes(PROGRAM_START, program_len(&session));
    session.type_text("SAVE\"HI\"\n");
    session.run(40_000_000);

    // Lift the head before taking the tape out: that is what writes the
    // burst in progress. It would otherwise fall to the silence rule, which
    // only fires while the motor still turns — true here, and not something
    // to lean on.
    session.system.bus_mut().set_cassette_recording(false);

    // Take the tape out and read it as a file.
    let tape = session
        .system
        .bus()
        .cassette()
        .expect("a tape")
        .tape()
        .clone();
    let recorded = k7::tape_bytes(&tape);
    let image = k7::trimmed_to_first_block(&recorded.bytes).expect("a block on the tape");
    let k7 = k7::parse(image).expect("what BASIC wrote is a legal image");

    assert_eq!(
        recorded.framing_errors, 0,
        "the monitor's own signal decoded with framing errors"
    );
    assert!(k7.damaged().is_empty(), "a block's checksum does not match");

    let programs = k7.programs();
    assert_eq!(programs.len(), 1);
    assert_eq!(
        (programs[0].name.as_str(), programs[0].extension.as_str()),
        ("HI", "BAS")
    );

    let files = k7.files();
    assert_eq!(files.len(), 1);
    assert!(files[0].ended, "SAVE never wrote its end block");

    let file = &files[0];
    // The data block's header: `$FF`, then the program's length, big-endian.
    let len = written.len() as u16;
    assert_eq!(
        file.data[..3],
        [0xFF, (len >> 8) as u8, len as u8],
        "SAVE recorded a length that is not the program's"
    );
    assert_eq!(
        file.data[3..],
        written[..],
        "the tape does not carry the program that was in memory"
    );

    let Some(mut second) = at_the_prompt(k7.tape()) else {
        return;
    };
    second.type_text("LOAD\n");
    second.run(40_000_000);
    assert_eq!(
        second.peek_bytes(PROGRAM_START, written.len()),
        written,
        "the program did not survive the round trip"
    );
    assert!(
        second.system.bus().cassette().is_some_and(|c| !c.motor()),
        "the loader never finished: the motor is still running"
    );
}

/// How long the program BASIC is holding is, by its own structure.
///
/// A tokenised program is a linked list: each line starts with the absolute
/// address of the one after it, and a link of zero ends the list. So the
/// program runs from [`PROGRAM_START`] to that null link, two bytes included.
///
/// Read rather than assumed, because what lies past a program is whatever was
/// in the RAM before — `$FF` on a machine that has just started, and a byte
/// `LOAD` happens to write on one that has just loaded. Comparing a fixed
/// window would compare that, and it is nobody's.
fn program_len(session: &Session) -> usize {
    let mut at = PROGRAM_START;
    loop {
        let link = u16::from_be_bytes([session.peek(at), session.peek(at + 1)]);
        if link == 0 {
            return (at - PROGRAM_START) as usize + 2;
        }
        at = link;
    }
}
