//! The first vertical slice: `NOP`, `LDA`, `LDB`, `STA`, `STB`.
//!
//! These tests pin down the plumbing — dispatch, operand fetching, cycle
//! accounting, PC advance — using instructions whose flag rules are not open to
//! interpretation. Arithmetic comes later, on top of a base that is known good.

mod common;

use common::{load_asm, load_hex, step};
use m6809::{Bus, Ccr, Cpu, FlatBus, Mnemonic, Page, Trap, lookup};

/// The trap an unimplemented page 1 opcode produces.
fn illegal(opcode: u8) -> Trap {
    Trap::IllegalOpcode {
        page: Page::One,
        opcode,
    }
}

/// Assembles `line` alone at `$1000`, and says where the instruction after it
/// would start — which is where `PC` must be once it has run.
fn one(line: &str) -> (Cpu, FlatBus, u16) {
    let (cpu, bus, program) = load_asm(&format!("        org   $1000\n        {line}\nnext:\n"));
    let next = program.symbol("next").expect("the label after the line");
    (cpu, bus, next)
}

// ---------------------------------------------------------------------- NOP

#[test]
fn nop_advances_pc_and_burns_two_cycles() {
    let (mut cpu, mut bus, next) = one("nop");
    let before = cpu;
    assert_eq!(step(&mut cpu, &mut bus), 2);
    assert_eq!(cpu.pc, next);
    assert_eq!(cpu.cycles, 2);
    // Nothing else moved.
    assert_eq!(cpu.a, before.a);
    assert_eq!(cpu.b, before.b);
    assert_eq!(cpu.cc, before.cc);
}

// ------------------------------------------------------ LDA addressing modes

#[test]
fn lda_immediate() {
    let (mut cpu, mut bus, next) = one("lda   #$42");
    assert_eq!(step(&mut cpu, &mut bus), 2);
    assert_eq!(cpu.a, 0x42);
    assert_eq!(cpu.pc, next);
}

#[test]
fn lda_direct_uses_dp_as_the_high_byte() {
    let (mut cpu, mut bus, next) = one("lda   <$34");
    cpu.dp = 0x12;
    bus.load(0x1234, &[0x42]);
    assert_eq!(step(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.a, 0x42);
    assert_eq!(cpu.pc, next);
}

#[test]
fn lda_extended() {
    let (mut cpu, mut bus, next) = one("lda   $2000");
    bus.load(0x2000, &[0x42]);
    assert_eq!(step(&mut cpu, &mut bus), 5);
    assert_eq!(cpu.a, 0x42);
    assert_eq!(cpu.pc, next);
}

#[test]
fn lda_indexed_adds_the_postbyte_cycles() {
    // Base 4, plus 0 for the no-offset postbyte.
    let (mut cpu, mut bus, _) = one("lda   ,x");
    cpu.x = 0x2000;
    bus.load(0x2000, &[0x42]);
    assert_eq!(step(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.a, 0x42);

    // Base 4, plus 7 for a 16-bit indirect offset.
    let (mut cpu, mut bus, next) = one("lda   [$1000,x]");
    cpu.x = 0x2000;
    bus.load(0x3000, &[0x40, 0x00]);
    bus.load(0x4000, &[0x42]);
    assert_eq!(step(&mut cpu, &mut bus), 11);
    assert_eq!(cpu.a, 0x42);
    assert_eq!(cpu.pc, next);
}

#[test]
fn lda_indexed_applies_the_postbyte_side_effect() {
    let (mut cpu, mut bus, _) = one("lda   ,x+");
    cpu.x = 0x2000;
    bus.load(0x2000, &[0x42]);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.a, 0x42);
    assert_eq!(cpu.x, 0x2001, "X was left incremented");
}

// -------------------------------------------------------------- LDA flags

#[test]
fn lda_sets_negative_from_bit_7() {
    let (mut cpu, mut bus, _) = one("lda   #$80");
    step(&mut cpu, &mut bus);
    assert!(cpu.cc.negative());
    assert!(!cpu.cc.zero());

    let (mut cpu, mut bus, _) = one("lda   #$7F");
    step(&mut cpu, &mut bus);
    assert!(!cpu.cc.negative());
}

#[test]
fn lda_sets_zero_only_for_zero() {
    let (mut cpu, mut bus, _) = one("lda   #$00");
    step(&mut cpu, &mut bus);
    assert!(cpu.cc.zero());
    assert!(!cpu.cc.negative());

    let (mut cpu, mut bus, _) = one("lda   #$01");
    step(&mut cpu, &mut bus);
    assert!(!cpu.cc.zero());
}

#[test]
fn lda_always_clears_overflow() {
    for value in [0x00u8, 0x7F, 0x80, 0xFF] {
        let (mut cpu, mut bus, _) = one(&format!("lda   #${value:02X}"));
        cpu.cc.set(Ccr::V);
        step(&mut cpu, &mut bus);
        assert!(!cpu.cc.overflow(), "value {value:#04X}");
    }
}

#[test]
fn lda_leaves_carry_and_half_carry_alone() {
    for value in [0x00u8, 0xFF] {
        let line = format!("lda   #${value:02X}");

        let (mut cpu, mut bus, _) = one(&line);
        cpu.cc.set(Ccr::C | Ccr::H);
        step(&mut cpu, &mut bus);
        assert!(cpu.cc.carry(), "value {value:#04X}");
        assert!(cpu.cc.contains(Ccr::H), "value {value:#04X}");

        let (mut cpu, mut bus, _) = one(&line);
        cpu.cc.clear(Ccr::C | Ccr::H);
        step(&mut cpu, &mut bus);
        assert!(!cpu.cc.carry(), "value {value:#04X}");
        assert!(!cpu.cc.contains(Ccr::H), "value {value:#04X}");
    }
}

// ------------------------------------------------------------------- LDB

#[test]
fn ldb_targets_b_and_leaves_a_alone() {
    let (mut cpu, mut bus, _) = one("ldb   #$42");
    cpu.a = 0x99;
    assert_eq!(step(&mut cpu, &mut bus), 2);
    assert_eq!(cpu.b, 0x42);
    assert_eq!(cpu.a, 0x99);
}

#[test]
fn ldb_mirrors_lda_across_every_mode() {
    // The B forms must behave exactly like the A forms, in every mode.
    for operand in ["#$42", "<$34", ",x", "$2000"] {
        let run = |mnemonic: &str| {
            let (mut cpu, mut bus, _) = one(&format!("{mnemonic}   {operand}"));
            cpu.dp = 0x12;
            cpu.x = 0x2000;
            bus.load(0x1234, &[0x42]);
            bus.load(0x2000, &[0x42]);
            let cycles = step(&mut cpu, &mut bus);
            (cpu, cycles)
        };
        let (a_cpu, a_cycles) = run("lda");
        let (b_cpu, b_cycles) = run("ldb");

        assert_eq!(a_cycles, b_cycles, "{operand}");
        assert_eq!(a_cpu.a, b_cpu.b, "{operand}");
        assert_eq!(a_cpu.pc, b_cpu.pc, "{operand}");
        assert_eq!(a_cpu.cc, b_cpu.cc, "{operand}");
    }
}

// ------------------------------------------------------------------ STA/STB

#[test]
fn sta_direct_writes_memory() {
    let (mut cpu, mut bus, _) = one("sta   <$34");
    cpu.dp = 0x12;
    cpu.a = 0x42;
    assert_eq!(step(&mut cpu, &mut bus), 4);
    assert_eq!(bus.read(0x1234), 0x42);
    assert_eq!(cpu.a, 0x42, "the register is unchanged");
}

#[test]
fn sta_extended_writes_memory() {
    let (mut cpu, mut bus, _) = one("sta   $2000");
    cpu.a = 0x42;
    assert_eq!(step(&mut cpu, &mut bus), 5);
    assert_eq!(bus.read(0x2000), 0x42);
}

#[test]
fn stb_indexed_applies_the_postbyte_side_effect() {
    // The classic write-and-walk.
    let (mut cpu, mut bus, _) = one("stb   ,x+");
    cpu.x = 0x2000;
    cpu.b = 0x42;
    assert_eq!(step(&mut cpu, &mut bus), 6, "base 4, plus 2 for ,R+");
    assert_eq!(bus.read(0x2000), 0x42);
    assert_eq!(cpu.x, 0x2001);
}

#[test]
fn sta_sets_flags_from_the_stored_value() {
    let (mut cpu, mut bus, _) = one("sta   <$00");
    cpu.a = 0x00;
    cpu.cc.set(Ccr::V);
    step(&mut cpu, &mut bus);
    assert!(cpu.cc.zero());
    assert!(!cpu.cc.negative());
    assert!(!cpu.cc.overflow());

    let (mut cpu, mut bus, _) = one("sta   <$00");
    cpu.a = 0x80;
    step(&mut cpu, &mut bus);
    assert!(cpu.cc.negative());
    assert!(!cpu.cc.zero());
}

// -------------------------------------------------------------------- traps
//
// From here on the bytes are the subject — an opcode no instruction has, a
// prefix, every one of the 256 — so they stay bytes.

#[test]
fn an_unimplemented_opcode_traps_with_its_own_byte() {
    // $02 is an undocumented hole in the read-modify-write block: a NEG or a
    // COM depending on the carry, which is an instruction of its own and not
    // an alias, so it stays refused. See `m6809::opcodes::ALIASES`.
    let (mut cpu, mut bus) = load_hex(&[0x02]);
    assert_eq!(cpu.step(&mut bus), Err(illegal(0x02)));
    // PC has already moved past the opcode: the trap is a report, not a rewind.
    assert_eq!(cpu.pc, 0x1001);
}

#[test]
fn an_unimplemented_opcode_names_the_page_it_came_from() {
    // The same byte means three different things depending on the prefix, so
    // a trap that only reported the byte would be ambiguous.
    for (program, page) in [
        (&[0x02u8, 0x00][..], Page::One),
        (&[0x10, 0x02][..], Page::Two),
        (&[0x11, 0x02][..], Page::Three),
    ] {
        let (mut cpu, mut bus) = load_hex(program);
        assert_eq!(
            cpu.step(&mut bus),
            Err(Trap::IllegalOpcode { page, opcode: 0x02 }),
            "program {program:02X?}"
        );
    }
}

// ------------------------------------------------ table / dispatcher coherence

/// The test that keeps the opcode table honest.
///
/// The table and the dispatcher are written by hand in two different files.
/// Adding an instruction to one and forgetting the other is the obvious
/// mistake, and this catches it for every one of the 256 opcodes.
#[test]
fn the_table_and_the_dispatcher_agree_on_every_opcode() {
    for opcode in 0x00u8..=0xFF {
        let info = lookup(Page::One, opcode);
        if info.mnemonic == Mnemonic::Prefix {
            // A prefix on its own is not an instruction; the byte after it
            // decides, and that is what the page 2 loop below covers.
            continue;
        }
        let (mut cpu, mut bus) = load_hex(&[opcode, 0x00, 0x00, 0x00]);
        let dispatched = cpu.step(&mut bus).is_ok();
        let in_table = info.mnemonic != Mnemonic::Illegal;
        assert_eq!(
            dispatched, in_table,
            "page 1 opcode {opcode:#04X}: dispatcher says {dispatched}, table says {in_table}"
        );
    }
}

#[test]
fn the_table_and_the_dispatcher_agree_on_the_prefixed_pages() {
    for (prefix, page) in [(0x10u8, Page::Two), (0x11, Page::Three)] {
        for opcode in 0x00u8..=0xFF {
            let (mut cpu, mut bus) = load_hex(&[prefix, opcode, 0x00, 0x00]);
            let dispatched = cpu.step(&mut bus).is_ok();
            let in_table = lookup(page, opcode).mnemonic != Mnemonic::Illegal;
            assert_eq!(
                dispatched, in_table,
                "{page:?} opcode {opcode:#04X}: dispatcher {dispatched}, table {in_table}"
            );
        }
    }
}

/// Every implemented opcode must charge exactly the cycles the table promises,
/// plus whatever the addressing mode adds — never less.
#[test]
fn no_implemented_opcode_undercharges_cycles() {
    for opcode in 0x00u8..=0xFF {
        let info = lookup(Page::One, opcode);
        if !info.is_implemented() || info.mnemonic == Mnemonic::Prefix {
            continue;
        }
        let (mut cpu, mut bus) = load_hex(&[opcode, 0x00, 0x00, 0x00]);
        let cycles = step(&mut cpu, &mut bus);
        assert!(
            cycles >= info.cycles,
            "opcode {opcode:#04X}: charged {cycles}, table says {}",
            info.cycles
        );
    }
}
