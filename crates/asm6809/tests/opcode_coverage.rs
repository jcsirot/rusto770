//! Every opcode the emulator implements must assemble.
//!
//! This is the test that keeps the assembler honest as instructions are added.
//! It walks the three opcode tables, builds a source line for each entry out of
//! its mnemonic and a canonical operand for its addressing mode, and checks the
//! bytes that come back start with that very opcode. Nothing is hand-listed, so
//! nothing can be forgotten.
//!
//! The exception is an alias. `m6809::opcodes::ALIASES` holds eleven
//! undocumented encodings of instructions the table already has — `$01` is
//! `NEG` direct just as `$00` is — and an assembler that emitted one would be
//! writing a program no datasheet describes. They are skipped here because
//! they are skipped in `asm6809`'s reverse index, which is the decision; this
//! file only declines to contradict it.

use asm6809::assemble;
use m6809::opcodes::ALIASES;
use m6809::{AddrMode, OPCODES, OPCODES_PAGE2, OPCODES_PAGE3, OpInfo, Page, transfer};

/// An operand of the right shape for a mode, chosen so it is always in range.
///
/// The relative forms take `$0000` while the instruction sits at `$0000`: the
/// displacement is then the instruction's own length, negated, which fits
/// every relative form there is.
fn canonical_operand(mode: AddrMode) -> &'static str {
    match mode {
        AddrMode::Inherent => "",
        AddrMode::Immediate => "#$12",
        AddrMode::Direct => "<$34",
        AddrMode::Indexed => ",x",
        AddrMode::Extended => "$1234",
        AddrMode::Relative8 | AddrMode::Relative16 => "$0000",
        // `a,b` reads as a two-register list for PSHS and as a legal 8-bit
        // pair for TFR and EXG. Which one it is comes from the instruction.
        AddrMode::RegisterList | AddrMode::RegisterPair => "a,b",
    }
}

/// Whether a mnemonic's immediate operand is a word rather than a byte.
///
/// This is the rule stated, not a copy of the assembler's list: an immediate
/// operand is as wide as the register it feeds, and the 16-bit registers are
/// D, X, Y, U and S. `LDA` takes a byte, `LDD` takes a word, and the test
/// would notice if the assembler ever decided otherwise.
fn immediate_is_a_word(name: &str) -> bool {
    let (operation, register) = name.split_at(name.len() - 1);
    matches!(operation, "LD" | "ST" | "CMP" | "ADD" | "SUB")
        && matches!(register, "D" | "X" | "Y" | "U" | "S")
}

fn expected_opcode_bytes(page: Page, opcode: u8) -> Vec<u8> {
    match page {
        Page::One => vec![opcode],
        Page::Two => vec![0x10, opcode],
        Page::Three => vec![0x11, opcode],
    }
}

fn implemented() -> Vec<(Page, u8, OpInfo)> {
    let pages = [
        (Page::One, &OPCODES),
        (Page::Two, &OPCODES_PAGE2),
        (Page::Three, &OPCODES_PAGE3),
    ];
    let mut found = Vec::new();
    for (page, table) in pages {
        for (opcode, info) in table.iter().enumerate() {
            let opcode = opcode as u8;
            let aliased = page == Page::One && ALIASES.iter().any(|&(a, _)| a == opcode);
            if info.mnemonic.name().is_some() && !aliased {
                found.push((page, opcode, *info));
            }
        }
    }
    found
}

#[test]
fn every_implemented_opcode_assembles_to_itself() {
    for (page, opcode, info) in implemented() {
        let name = info.mnemonic.name().unwrap();
        let source = format!("{name} {}", canonical_operand(info.mode));
        let assembled = assemble(&source)
            .unwrap_or_else(|e| panic!("{source:?} ({page:?} {opcode:#04X}): {e}"));
        let bytes = assembled.bytes();
        let want = expected_opcode_bytes(page, opcode);
        assert_eq!(
            &bytes[..want.len()],
            &want[..],
            "{source:?} assembled to {bytes:02X?}"
        );
    }
}

#[test]
fn a_lowercase_mnemonic_assembles_the_same_as_an_uppercase_one() {
    for (page, opcode, info) in implemented() {
        let name = info.mnemonic.name().unwrap();
        let operand = canonical_operand(info.mode);
        let upper = assemble(&format!("{name} {operand}")).unwrap();
        let lower = assemble(&format!("{} {operand}", name.to_lowercase())).unwrap();
        assert_eq!(
            upper.bytes(),
            lower.bytes(),
            "{name} ({page:?} {opcode:#04X})"
        );
    }
}

#[test]
fn an_instruction_is_exactly_as_long_as_its_mode_says() {
    for (page, _, info) in implemented() {
        let name = info.mnemonic.name().unwrap();
        let source = format!("{name} {}", canonical_operand(info.mode));
        let len = assemble(&source).unwrap().bytes().len();
        // Pages 2 and 3 are reached through a prefix byte, which counts.
        let opcode_len = match page {
            Page::One => 1,
            Page::Two | Page::Three => 2,
        };
        // `,x` is a bare postbyte with nothing after it, hence indexed's 1.
        let operand_len = match info.mode {
            AddrMode::Inherent => 0,
            AddrMode::Immediate => {
                if immediate_is_a_word(name) {
                    2
                } else {
                    1
                }
            }
            AddrMode::Direct
            | AddrMode::Indexed
            | AddrMode::Relative8
            | AddrMode::RegisterList
            | AddrMode::RegisterPair => 1,
            AddrMode::Extended | AddrMode::Relative16 => 2,
        };
        assert_eq!(len, opcode_len + operand_len, "{source:?}");
    }
}

#[test]
fn the_coverage_is_not_accidentally_empty() {
    // 268 opcodes across the three pages today, which is the whole instruction
    // set. The number is allowed to grow; what would be a bug is the loops
    // above quietly iterating over nothing.
    assert!(implemented().len() >= 268, "{}", implemented().len());
}

#[test]
fn every_postbyte_the_emulator_accepts_can_be_written() {
    // The two halves of the register-pair rule, confronted. Assembling every
    // pair of register names and seeing exactly the 52 postbytes `m6809`
    // accepts come back proves neither side invented a code of its own.
    let names = ["D", "X", "Y", "U", "S", "PC", "A", "B", "CC", "DP"];
    let mut assembled = Vec::new();
    for source in names {
        for destination in names {
            let text = format!("tfr {source},{destination}");
            match assemble(&text) {
                Ok(program) => {
                    let bytes = program.bytes();
                    assert_eq!(bytes[0], 0x1F, "{text}");
                    assert_eq!(bytes.len(), 2, "{text}");
                    assert!(
                        transfer::decode(bytes[1]).is_ok(),
                        "{text} assembled to a postbyte the emulator refuses"
                    );
                    assembled.push(bytes[1]);
                }
                Err(e) => assert!(
                    e.message.contains("mixes widths"),
                    "{text} was refused for the wrong reason: {e}"
                ),
            }
        }
    }
    assembled.sort_unstable();

    let accepted: Vec<u8> = (0x00u8..=0xFF)
        .filter(|p| transfer::decode(*p).is_ok())
        .collect();
    assert_eq!(assembled, accepted);
}

#[test]
fn an_instruction_the_emulator_lacks_is_an_unknown_mnemonic() {
    // The reverse lookup is the whole vocabulary, so the assembler cannot
    // produce bytes that would trap at run time. `MUL` used to be the example
    // here; now that the instruction set is complete, the ones left are the
    // 6309's — `TFM` block moves and the rest, which this CPU does not have.
    let error = assemble("tfm x+,y+").unwrap_err();
    assert_eq!(error.message, "unknown mnemonic `TFM`");
}
