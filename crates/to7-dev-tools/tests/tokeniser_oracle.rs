//! `to7_files::basic::tokenise_line` against the routine it transcribes.
//!
//! The tokeniser was written by reading BASIC 1.0's own, at `$29A7`, and its
//! unit tests check it against that reading. This checks it against the
//! routine itself: BASIC is booted on our machine, and each line is handed to
//! `$29A7` directly — the text placed in free RAM, BASIC's text pointer set
//! to it, the routine called with a return address that lands on a spin —
//! and what the routine stores is compared, byte for byte, with what ours
//! does.
//!
//! What it covers: every keyword of both tables, the cases the rules single
//! out, and a few hundred lines drawn at random from letters, digits,
//! symbols and fragments of keywords. What it does not: the input loop at
//! `$0403`, which reads the line number and drops a space before calling the
//! tokeniser — that part is checked by the recorded fixtures.
//!
//! It needs the ROMs and the BASIC cartridge, and skips without them.

use std::path::{Path, PathBuf};

use m6809::{Bus, Ccr, Cpu};
use to7_core::{Cartridge, Key, Machine, System};
use to7_dev_tools::rng::SplitMix64;
use to7_files::basic::{FUNCTIONS, STATEMENTS, tokenise_line};
use to7_files::romset;

/// The tokeniser's entry point: it reads from the address in BASIC's text
/// pointer and writes to [`OUTPUT`].
const TOKENISE: u16 = 0x29A7;

/// Where the tokeniser writes a line, and ends it with a zero.
const OUTPUT: u16 = 0x6444;

/// BASIC's direct page, and the text pointer in it (`<$B9`).
const BASIC_DP: u8 = 0x61;
const TEXT_POINTER: u16 = 0x61B9;

/// Free RAM, as a freshly started BASIC leaves it: `$7000-$9BFF` still holds
/// the `$FF` it powered on with. The text goes here, the spin after it, and a
/// stack of our own below the top.
const TEXT: u16 = 0x8000;
const SPIN: u16 = 0x8800;
const STACK: u16 = 0x8F00;

/// A ceiling on one call, in cycles: far beyond what a line needs, and short
/// enough that a routine that never returns fails the test rather than
/// hanging it.
const CEILING: u64 = 20_000_000;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the workspace root is two levels up from this crate")
}

/// A machine that has started BASIC and is sitting at its prompt, or `None`
/// without the ROMs.
fn basic() -> Option<Machine> {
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
    let cartridge = Cartridge::load(&image).expect("a legal image");

    let mut machine = Machine::with_cartridge(&roms.monitor, &roms.mc6846, Some(cartridge));
    machine.set_key(Key::D1, true);
    let mut system = System::new(machine);
    let run = |system: &mut System<Machine>, cycles: u64| {
        let end = system.cpu().cycles + cycles;
        while system.cpu().cycles < end {
            system.step().expect("BASIC starts without trapping");
        }
    };
    run(&mut system, 2_600_000);
    system.bus_mut().set_key(Key::D1, false);
    run(&mut system, 1_000_000);
    let (_, mut machine) = system.into_parts();
    machine.write(SPIN, 0x20); // BRA *
    machine.write(SPIN + 1, 0xFE);
    Some(machine)
}

/// What BASIC's own tokeniser stores for `text`.
fn rom_tokenise(machine: Machine, text: &[u8]) -> (Machine, Vec<u8>) {
    let mut machine = machine;
    for (i, &byte) in text.iter().chain(&[0]).enumerate() {
        machine.write(TEXT + i as u16, byte);
    }
    let [high, low] = TEXT.to_be_bytes();
    machine.write(TEXT_POINTER, high);
    machine.write(TEXT_POINTER + 1, low);
    let [high, low] = SPIN.to_be_bytes();
    machine.write(STACK - 2, high);
    machine.write(STACK - 1, low);

    let mut cpu = Cpu::new();
    cpu.pc = TOKENISE;
    cpu.s = STACK - 2;
    cpu.dp = BASIC_DP;
    // Both interrupts masked: the monitor's 50 Hz handler has nothing to do
    // with the routine, and would only move the cursor.
    cpu.cc = Ccr(0x50);
    let mut system = System::with_cpu(cpu, machine);
    while system.cpu().pc != SPIN {
        system.step().expect("the tokeniser does not trap");
        assert!(
            system.cpu().cycles < CEILING,
            "the tokeniser never returned for {text:?}"
        );
    }

    let (_, machine) = system.into_parts();
    // A tokenised line never outgrows the 256 bytes of the buffer.
    let stored = (OUTPUT..OUTPUT + 256)
        .map(|a| machine.peek(a))
        .take_while(|&b| b != 0)
        .collect();
    (machine, stored)
}

/// Every line in `lines` through both tokenisers; the ones that differ, with
/// what each stored.
fn disagreements(lines: &[Vec<u8>]) -> Option<Vec<String>> {
    let mut machine = basic()?;
    let mut found = Vec::new();
    for line in lines {
        let (back, rom) = rom_tokenise(machine, line);
        machine = back;
        let ours = tokenise_line(line);
        if rom != ours {
            found.push(format!(
                "{:?}\n    ROM  {rom:02X?}\n    ours {ours:02X?}",
                String::from_utf8_lossy(line)
            ));
        }
    }
    Some(found)
}

fn assert_agree(what: &str, lines: &[Vec<u8>]) {
    let Some(found) = disagreements(lines) else {
        return;
    };
    assert!(
        found.is_empty(),
        "{what}: {} of {} lines differ from the ROM:\n{}",
        found.len(),
        lines.len(),
        found
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// The instrument, before it is trusted: the ROM, called this way, stores a
/// line the way the recordings of `SAVE` show it stored — written out by
/// hand here, not by the tokeniser under test. A harness that returned
/// nothing, or returned its input, would agree with nobody and fail here.
#[test]
fn the_harness_really_runs_the_roms_tokeniser() {
    let Some(machine) = basic() else {
        return;
    };
    let (machine, stored) = rom_tokenise(machine, b"PRINT X");
    assert_eq!(
        stored,
        [0xAB, b' ', b'X'],
        "PRINT is $AB, the rest as typed"
    );
    let (_, stored) = rom_tokenise(machine, b"x=len(a$)");
    assert_eq!(
        stored,
        [b'X', 0xD4, 0xFF, 0x8B, b'(', b'A', b'$', b')'],
        "a name upper-cased, = as $D4, LEN as $FF $8B"
    );
}

/// Every keyword of both tables, where a line would have it.
#[test]
fn every_keyword_is_stored_as_the_rom_stores_it() {
    let mut lines: Vec<Vec<u8>> = Vec::new();
    for word in STATEMENTS {
        lines.push(word.as_bytes().to_vec());
        lines.push(format!("{word} 1").into_bytes());
        lines.push(word.to_ascii_lowercase().into_bytes());
    }
    for word in FUNCTIONS {
        lines.push(format!("X={word}(1)").into_bytes());
        lines.push(format!("x={}(a)", word.to_ascii_lowercase()).into_bytes());
    }
    assert_agree("keywords", &lines);
}

/// The cases the rules single out: first match in table order, the two
/// tables' order, names, case, `?`, `'`, `ELSE`, `REM`, `DATA` and quotes.
#[test]
fn the_rules_edge_cases_are_stored_as_the_rom_stores_them() {
    let lines: Vec<Vec<u8>> = [
        "AFOR=1",
        "FORMAT",
        "TOTAL",
        "PRINTX",
        "FORI=1TO10STEP2",
        "IFA>BTHENC",
        "NEXTI",
        "GO TO 10",
        "GOTO 10",
        "GOSUB 10",
        "Print x",
        "abc=1:ABC=2",
        "?X;Y",
        "X=1'hello there",
        "'only a comment",
        "REM for print",
        "rem lower case",
        "DATA a,b:PRINT x",
        "DATA \"a:b\",c:PRINT x",
        "DATA print,to",
        "PRINT \"print TO\"",
        "PRINT \"unterminated",
        "DEFSTR A",
        "DEFINT I-N",
        "DEF FN A(X)=X*X",
        "DEFFNB(Y)",
        "ERR",
        "ERROR 5",
        "ERL",
        "INPUT A",
        "INPUT$",
        "IF A THEN 1 ELSE 2",
        "IF A THEN 1:ELSE 2",
        "1E5;2:3",
        "A1B$=X",
        "X=LEFT$(A$,2)+RIGHT$(B$,1)",
        "A\tB",
        "!#%&.@^",
        "INPEN",
        "PEN",
        "TO7",
        "ON ERROR GOTO 100",
        "SPC(3)",
        "TAB(3)",
        "X=Y MOD 2",
        "A=NOT B AND C OR D XOR E",
        "PRINT USING \"##\";X",
        "LOCATE 1,2:COLOR 3",
        "",
        " ",
        "  PRINT",
    ]
    .iter()
    .map(|s| s.as_bytes().to_vec())
    .collect();
    assert_agree("edge cases", &lines);
}

/// Lines drawn at random: letters in both cases, digits, spaces, symbols and
/// whole keywords, in any order. The draw is seeded, so a failure is a
/// failure every time.
#[test]
fn random_lines_are_stored_as_the_rom_stores_them() {
    const PIECES: &[&str] = &[
        "A", "B", "F", "I", "N", "O", "R", "T", "X", "Z", "a", "e", "o", "0", "1", "5", "9", " ",
        " ", "\"", "$", "(", ")", ",", ":", ";", "=", "+", "-", "*", "/", "<", ">", "'", "?", ".",
        "^", "@", "&", "%", "!", "#",
    ];
    let mut rng = SplitMix64::new(0x7070_7070);
    let lines: Vec<Vec<u8>> = (0..300)
        .map(|_| {
            let mut line = String::new();
            for _ in 0..=rng.below(8) {
                match rng.below(4) {
                    0 => line.push_str(STATEMENTS[rng.below(STATEMENTS.len() as u32) as usize]),
                    1 => line.push_str(FUNCTIONS[rng.below(FUNCTIONS.len() as u32) as usize]),
                    _ => line.push_str(PIECES[rng.below(PIECES.len() as u32) as usize]),
                }
            }
            line.into_bytes()
        })
        .collect();
    assert_agree("random lines", &lines);
}
