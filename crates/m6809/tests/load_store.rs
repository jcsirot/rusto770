//! The first vertical slice: `NOP`, `LDA`, `LDB`, `STA`, `STB`.
//!
//! These tests pin down the plumbing — dispatch, operand fetching, cycle
//! accounting, PC advance — using instructions whose flag rules are not open to
//! interpretation. Arithmetic comes later, on top of a base that is known good.

mod common;

use common::{load_asm, load_hex, step};
use m6809::{Bus, Ccr, Mnemonic, Page, Trap, lookup};

/// The trap an unimplemented page 1 opcode produces.
fn illegal(opcode: u8) -> Trap {
    Trap::IllegalOpcode {
        page: Page::One,
        opcode,
    }
}

// ---------------------------------------------------------------------- NOP

#[test]
fn nop_advances_pc_and_burns_two_cycles() {
    let (mut cpu, mut bus) = load_hex(&[0x12]);
    let before = cpu;
    assert_eq!(step(&mut cpu, &mut bus), 2);
    assert_eq!(cpu.pc, 0x1001);
    assert_eq!(cpu.cycles, 2);
    // Nothing else moved.
    assert_eq!(cpu.a, before.a);
    assert_eq!(cpu.b, before.b);
    assert_eq!(cpu.cc, before.cc);
}

// ------------------------------------------------------ LDA addressing modes

#[test]
fn lda_immediate() {
    let (mut cpu, mut bus) = load_hex(&[0x86, 0x42]);
    assert_eq!(step(&mut cpu, &mut bus), 2);
    assert_eq!(cpu.a, 0x42);
    assert_eq!(cpu.pc, 0x1002);
}

#[test]
fn lda_direct_uses_dp_as_the_high_byte() {
    let (mut cpu, mut bus) = load_hex(&[0x96, 0x34]);
    cpu.dp = 0x12;
    bus.load(0x1234, &[0x42]);
    assert_eq!(step(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.a, 0x42);
    assert_eq!(cpu.pc, 0x1002);
}

#[test]
fn lda_extended() {
    let (mut cpu, mut bus) = load_hex(&[0xB6, 0x20, 0x00]);
    bus.load(0x2000, &[0x42]);
    assert_eq!(step(&mut cpu, &mut bus), 5);
    assert_eq!(cpu.a, 0x42);
    assert_eq!(cpu.pc, 0x1003);
}

#[test]
fn lda_indexed_adds_the_postbyte_cycles() {
    // LDA ,X — base 4, plus 0 for the no-offset postbyte.
    let (mut cpu, mut bus) = load_hex(&[0xA6, 0x84]);
    cpu.x = 0x2000;
    bus.load(0x2000, &[0x42]);
    assert_eq!(step(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.a, 0x42);

    // LDA [$1000,X] — base 4, plus 7 for a 16-bit indirect offset.
    let (mut cpu, mut bus) = load_hex(&[0xA6, 0x99, 0x10, 0x00]);
    cpu.x = 0x2000;
    bus.load(0x3000, &[0x40, 0x00]);
    bus.load(0x4000, &[0x42]);
    assert_eq!(step(&mut cpu, &mut bus), 11);
    assert_eq!(cpu.a, 0x42);
    assert_eq!(cpu.pc, 0x1004);
}

#[test]
fn lda_indexed_applies_the_postbyte_side_effect() {
    // LDA ,X+ must leave X incremented.
    let (mut cpu, mut bus) = load_hex(&[0xA6, 0x80]);
    cpu.x = 0x2000;
    bus.load(0x2000, &[0x42]);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.a, 0x42);
    assert_eq!(cpu.x, 0x2001);
}

// -------------------------------------------------------------- LDA flags

#[test]
fn lda_sets_negative_from_bit_7() {
    let (mut cpu, mut bus) = load_hex(&[0x86, 0x80]);
    step(&mut cpu, &mut bus);
    assert!(cpu.cc.negative());
    assert!(!cpu.cc.zero());

    let (mut cpu, mut bus) = load_hex(&[0x86, 0x7F]);
    step(&mut cpu, &mut bus);
    assert!(!cpu.cc.negative());
}

#[test]
fn lda_sets_zero_only_for_zero() {
    let (mut cpu, mut bus) = load_hex(&[0x86, 0x00]);
    step(&mut cpu, &mut bus);
    assert!(cpu.cc.zero());
    assert!(!cpu.cc.negative());

    let (mut cpu, mut bus) = load_hex(&[0x86, 0x01]);
    step(&mut cpu, &mut bus);
    assert!(!cpu.cc.zero());
}

#[test]
fn lda_always_clears_overflow() {
    for value in [0x00u8, 0x7F, 0x80, 0xFF] {
        let (mut cpu, mut bus) = load_hex(&[0x86, value]);
        cpu.cc.set(Ccr::V);
        step(&mut cpu, &mut bus);
        assert!(!cpu.cc.overflow(), "value {value:#04X}");
    }
}

#[test]
fn lda_leaves_carry_and_half_carry_alone() {
    for value in [0x00u8, 0xFF] {
        let (mut cpu, mut bus) = load_hex(&[0x86, value]);
        cpu.cc.set(Ccr::C | Ccr::H);
        step(&mut cpu, &mut bus);
        assert!(cpu.cc.carry(), "value {value:#04X}");
        assert!(cpu.cc.contains(Ccr::H), "value {value:#04X}");

        let (mut cpu, mut bus) = load_hex(&[0x86, value]);
        cpu.cc.clear(Ccr::C | Ccr::H);
        step(&mut cpu, &mut bus);
        assert!(!cpu.cc.carry(), "value {value:#04X}");
        assert!(!cpu.cc.contains(Ccr::H), "value {value:#04X}");
    }
}

// ------------------------------------------------------------------- LDB

#[test]
fn ldb_targets_b_and_leaves_a_alone() {
    let (mut cpu, mut bus) = load_hex(&[0xC6, 0x42]);
    cpu.a = 0x99;
    assert_eq!(step(&mut cpu, &mut bus), 2);
    assert_eq!(cpu.b, 0x42);
    assert_eq!(cpu.a, 0x99);
}

#[test]
fn ldb_mirrors_lda_across_every_mode() {
    // The B forms sit $40 above the A forms and must behave identically.
    let programs: &[(&[u8], &[u8])] = &[
        (&[0x86, 0x42], &[0xC6, 0x42]),
        (&[0x96, 0x34], &[0xD6, 0x34]),
        (&[0xA6, 0x84], &[0xE6, 0x84]),
        (&[0xB6, 0x20, 0x00], &[0xF6, 0x20, 0x00]),
    ];
    for (a_prog, b_prog) in programs {
        let (mut a_cpu, mut a_bus) = load_hex(a_prog);
        a_cpu.dp = 0x12;
        a_cpu.x = 0x2000;
        a_bus.load(0x1234, &[0x42]);
        a_bus.load(0x2000, &[0x42]);
        let a_cycles = step(&mut a_cpu, &mut a_bus);

        let (mut b_cpu, mut b_bus) = load_hex(b_prog);
        b_cpu.dp = 0x12;
        b_cpu.x = 0x2000;
        b_bus.load(0x1234, &[0x42]);
        b_bus.load(0x2000, &[0x42]);
        let b_cycles = step(&mut b_cpu, &mut b_bus);

        assert_eq!(a_cycles, b_cycles, "program {a_prog:02X?}");
        assert_eq!(a_cpu.a, b_cpu.b, "program {a_prog:02X?}");
        assert_eq!(a_cpu.pc, b_cpu.pc, "program {a_prog:02X?}");
        assert_eq!(a_cpu.cc, b_cpu.cc, "program {a_prog:02X?}");
    }
}

// ------------------------------------------------------------------ STA/STB

#[test]
fn sta_direct_writes_memory() {
    let (mut cpu, mut bus) = load_hex(&[0x97, 0x34]);
    cpu.dp = 0x12;
    cpu.a = 0x42;
    assert_eq!(step(&mut cpu, &mut bus), 4);
    assert_eq!(bus.read(0x1234), 0x42);
    assert_eq!(cpu.a, 0x42); // the register is unchanged
}

#[test]
fn sta_extended_writes_memory() {
    let (mut cpu, mut bus) = load_hex(&[0xB7, 0x20, 0x00]);
    cpu.a = 0x42;
    assert_eq!(step(&mut cpu, &mut bus), 5);
    assert_eq!(bus.read(0x2000), 0x42);
}

#[test]
fn stb_indexed_applies_the_postbyte_side_effect() {
    // STB ,X+ — the classic write-and-walk.
    let (mut cpu, mut bus) = load_hex(&[0xE7, 0x80]);
    cpu.x = 0x2000;
    cpu.b = 0x42;
    assert_eq!(step(&mut cpu, &mut bus), 6); // base 4 + 2 for ,R+
    assert_eq!(bus.read(0x2000), 0x42);
    assert_eq!(cpu.x, 0x2001);
}

#[test]
fn sta_sets_flags_from_the_stored_value() {
    let (mut cpu, mut bus) = load_hex(&[0x97, 0x00]);
    cpu.a = 0x00;
    cpu.cc.set(Ccr::V);
    step(&mut cpu, &mut bus);
    assert!(cpu.cc.zero());
    assert!(!cpu.cc.negative());
    assert!(!cpu.cc.overflow());

    let (mut cpu, mut bus) = load_hex(&[0x97, 0x00]);
    cpu.a = 0x80;
    step(&mut cpu, &mut bus);
    assert!(cpu.cc.negative());
    assert!(!cpu.cc.zero());
}

#[test]
fn store_has_no_immediate_form() {
    // $87 would be "STA immediate" if the regular pattern held. It does not.
    let (mut cpu, mut bus) = load_hex(&[0x87, 0x42]);
    assert_eq!(cpu.step(&mut bus), Err(illegal(0x87)));

    let (mut cpu, mut bus) = load_hex(&[0xC7, 0x42]);
    assert_eq!(cpu.step(&mut bus), Err(illegal(0xC7)));
}

// -------------------------------------------------------- round trip & traps

#[test]
fn a_load_followed_by_a_store_round_trips() {
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        lda   #$42
        sta   $2000
done:
",
    );
    step(&mut cpu, &mut bus);
    step(&mut cpu, &mut bus);
    assert_eq!(bus.read(0x2000), 0x42);
    assert_eq!(cpu.pc, program.symbol("done").unwrap());
    assert_eq!(cpu.cycles, 7); // 2 + 5
}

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
