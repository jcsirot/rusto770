//! The undocumented opcodes that are exact aliases of documented ones.
//!
//! `opcodes::ALIASES` is the list and the argument for it. This file is the
//! proof that each one really is exact: an alias and its documented twin are
//! run from the same state, over every operand byte and every condition code,
//! and must leave the machine identical — registers, flags, cycle count, and
//! the byte they wrote.
//!
//! That is a stronger claim than "the table says they match", which
//! `opcodes`' own tests already make. The table could agree while the
//! dispatcher sent `$01` somewhere else entirely, and nothing but running
//! both would say so.
//!
//! **These tests keep their hex.** Their subject is an opcode byte —
//! `asm6809` has no spelling for `$01`, and inventing one would hide the very
//! thing under test behind the assembler's lookup.

use m6809::opcodes::{ALIASES, AddrMode, lookup};
use m6809::{Ccr, Cpu, Page};

mod common;
use common::load_hex;

/// Where a memory form writes, one address per mode, all three inside the
/// direct page so that `DP = 0` reaches them and the program at `$1000` is
/// nowhere near.
const DIRECT_TARGET: u8 = 0x20;
const INDEXED_TARGET: u16 = 0x0040;
const EXTENDED_TARGET: u16 = 0x0060;

/// The operand bytes that follow an opcode in each form, and the address it
/// ends up working on.
///
/// `$84` is the indexed postbyte for `,X` — no offset, no auto-increment, so
/// the instruction touches exactly one address and X is left alone.
fn operand(mode: AddrMode) -> (Vec<u8>, Option<u16>) {
    match mode {
        AddrMode::Inherent => (vec![], None),
        AddrMode::Direct => (vec![DIRECT_TARGET], Some(u16::from(DIRECT_TARGET))),
        AddrMode::Indexed => (vec![0x84], Some(INDEXED_TARGET)),
        AddrMode::Extended => (
            EXTENDED_TARGET.to_be_bytes().to_vec(),
            Some(EXTENDED_TARGET),
        ),
        other => panic!("no alias uses {other:?}"),
    }
}

/// Runs `opcode` once from a state that depends only on `value` and `cc`, and
/// returns everything the instruction could have changed.
fn run(opcode: u8, value: u8, cc: u8) -> (Cpu, Option<u8>) {
    let mode = lookup(Page::One, opcode).mode;
    let (operands, target) = operand(mode);

    let mut program = vec![opcode];
    program.extend(operands);
    let (mut cpu, mut bus) = load_hex(&program);

    // Every register the alias could touch holds `value`, or points at where
    // the value is; the accumulator forms read A or B, the memory forms read
    // the target.
    cpu.a = value;
    cpu.b = value;
    cpu.x = INDEXED_TARGET;
    cpu.dp = 0x00;
    cpu.cc = Ccr(cc);
    if let Some(addr) = target {
        bus.load(addr, &[value]);
    }

    cpu.step(&mut bus).expect("an alias must not trap");
    let written = target.map(|addr| m6809::Bus::read(&mut bus, addr));
    (cpu, written)
}

/// The payoff: over the whole input space, an alias is indistinguishable from
/// the opcode it aliases.
///
/// 256 operand values times 256 condition codes, for each of the eleven
/// pairs. Exhaustive because it is cheap, and because a difference that only
/// showed for one carry setting is exactly the kind a sampled test misses.
#[test]
fn an_alias_leaves_the_machine_exactly_as_its_documented_twin_does() {
    for (alias, documented) in ALIASES {
        for value in 0..=u8::MAX {
            for cc in 0..=u8::MAX {
                let (aliased, alias_wrote) = run(alias, value, cc);
                let (twin, twin_wrote) = run(documented, value, cc);
                assert_eq!(
                    aliased, twin,
                    "{alias:#04X} and {documented:#04X} differ on value {value:#04X}, cc {cc:#04X}"
                );
                assert_eq!(
                    alias_wrote, twin_wrote,
                    "{alias:#04X} and {documented:#04X} wrote differently on value {value:#04X}"
                );
            }
        }
    }
}

/// The undocumented opcodes that are *not* aliases stay refused, each for a
/// reason of its own. This is the other half of the decision `ALIASES`
/// records: implementing eleven encodings did not open the door to the rest.
#[test]
fn the_undocumented_opcodes_that_are_not_aliases_still_trap() {
    // $02 NEG-or-COM by the carry, $0B DEC with its own carry rule, $4E CLRA
    // sparing the carry, $87 a half-working store, $14 halt-and-catch-fire.
    for opcode in [
        0x02u8, 0x0B, 0x4E, 0x5E, 0x87, 0xC7, 0x8F, 0xCF, 0x14, 0x15, 0x3E,
    ] {
        let (mut cpu, mut bus) = load_hex(&[opcode, 0x00, 0x00]);
        assert!(
            cpu.step(&mut bus).is_err(),
            "{opcode:#04X} is undocumented and is not an alias"
        );
    }
}
