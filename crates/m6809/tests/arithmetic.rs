//! The 8-bit ALU block at the instruction level.
//!
//! The flag arithmetic itself is checked exhaustively in `alu`'s own unit
//! tests, against an independently written reference. What is left to verify
//! here is the wiring: that each opcode reaches the right operation with the
//! right operands, writes back to the right accumulator (or not at all), and
//! charges the right number of cycles.

mod common;

use common::{load_asm, load_hex, run_until, step};
use m6809::{Ccr, Mnemonic, OPCODES};

// -------------------------------------------------------------- ADD and ADC

#[test]
fn adda_immediate_adds_into_a() {
    let (mut cpu, mut bus) = load_hex(&[0x8B, 0x22]);
    cpu.a = 0x20;
    assert_eq!(step(&mut cpu, &mut bus), 2);
    assert_eq!(cpu.a, 0x42);
    assert!(!cpu.cc.carry());
    assert!(!cpu.cc.zero());
}

#[test]
fn adda_sets_the_half_carry_that_daa_will_need() {
    let (mut cpu, mut bus) = load_hex(&[0x8B, 0x01]);
    cpu.a = 0x0F;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.a, 0x10);
    assert!(cpu.cc.contains(Ccr::H));
}

#[test]
fn adca_folds_in_the_incoming_carry() {
    let (mut cpu, mut bus) = load_hex(&[0x89, 0x01]);
    cpu.a = 0x10;
    cpu.cc.set(Ccr::C);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.a, 0x12, "$10 + $01 + C");

    // And the same instruction without the carry.
    let (mut cpu, mut bus) = load_hex(&[0x89, 0x01]);
    cpu.a = 0x10;
    cpu.cc.clear(Ccr::C);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.a, 0x11);
}

#[test]
fn adda_overflowing_past_127_sets_v_not_c() {
    let (mut cpu, mut bus) = load_hex(&[0x8B, 0x01]);
    cpu.a = 0x7F;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.a, 0x80);
    assert!(cpu.cc.overflow(), "signed overflow");
    assert!(!cpu.cc.carry(), "but no unsigned carry");
    assert!(cpu.cc.negative());
}

// -------------------------------------------------------------- SUB and SBC

#[test]
fn suba_borrowing_sets_carry() {
    let (mut cpu, mut bus) = load_hex(&[0x80, 0x01]);
    cpu.a = 0x00;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.a, 0xFF);
    assert!(
        cpu.cc.carry(),
        "on the 6809 C is the borrow, not its inverse"
    );
}

#[test]
fn suba_leaves_the_half_carry_alone() {
    // The datasheet calls H undefined after SUB; the silicon leaves it as it
    // was. Check both directions, so a stray `clear` would be caught.
    let (mut cpu, mut bus) = load_hex(&[0x80, 0x01]);
    cpu.a = 0x10;
    cpu.cc.set(Ccr::H);
    step(&mut cpu, &mut bus);
    assert!(cpu.cc.contains(Ccr::H));

    let (mut cpu, mut bus) = load_hex(&[0x80, 0x01]);
    cpu.a = 0x10;
    cpu.cc.clear(Ccr::H);
    step(&mut cpu, &mut bus);
    assert!(!cpu.cc.contains(Ccr::H));
}

#[test]
fn sbca_folds_in_the_incoming_borrow() {
    let (mut cpu, mut bus) = load_hex(&[0x82, 0x01]);
    cpu.a = 0x10;
    cpu.cc.set(Ccr::C);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.a, 0x0E, "$10 - $01 - 1");
}

// ------------------------------------------------------------ CMP and BIT

#[test]
fn cmpa_sets_flags_without_touching_a() {
    let (mut cpu, mut bus) = load_hex(&[0x81, 0x42]);
    cpu.a = 0x42;
    assert_eq!(step(&mut cpu, &mut bus), 2);
    assert_eq!(cpu.a, 0x42, "CMP must not write back");
    assert!(cpu.cc.zero());
    assert!(!cpu.cc.carry());
}

#[test]
fn cmpa_is_the_unsigned_branch_primitive() {
    // The three outcomes a program actually branches on.
    let cases: &[(u8, u8, bool, bool)] = &[
        // (a, m, expect Z, expect C)
        (0x42, 0x42, true, false),  // equal
        (0x41, 0x42, false, true),  // below: borrow
        (0x43, 0x42, false, false), // above
    ];
    for &(a, m, z, c) in cases {
        let (mut cpu, mut bus) = load_hex(&[0x81, m]);
        cpu.a = a;
        step(&mut cpu, &mut bus);
        assert_eq!(cpu.cc.zero(), z, "Z for {a:#04X} vs {m:#04X}");
        assert_eq!(cpu.cc.carry(), c, "C for {a:#04X} vs {m:#04X}");
    }
}

#[test]
fn cmpa_flags_the_signed_overflow_case_that_n_alone_would_miss() {
    // -128 - 1 does not fit in an i8: the result looks positive but is not.
    // Signed branches read N xor V, and this is why.
    let (mut cpu, mut bus) = load_hex(&[0x81, 0x01]);
    cpu.a = 0x80;
    step(&mut cpu, &mut bus);
    assert!(cpu.cc.overflow());
    assert!(!cpu.cc.negative(), "the result $7F looks positive");
}

#[test]
fn bita_sets_flags_without_touching_a() {
    let (mut cpu, mut bus) = load_hex(&[0x85, 0x0F]);
    cpu.a = 0xF0;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.a, 0xF0, "BIT must not write back");
    assert!(cpu.cc.zero(), "$F0 & $0F is zero");

    let (mut cpu, mut bus) = load_hex(&[0x85, 0x80]);
    cpu.a = 0xF0;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.a, 0xF0);
    assert!(!cpu.cc.zero());
    assert!(cpu.cc.negative());
}

// ----------------------------------------------------------- logic writes

#[test]
fn the_logic_operations_write_back_and_leave_carry_alone() {
    let cases: &[(u8, u8, u8, u8)] = &[
        // (opcode, a, m, expected)
        (0x84, 0xF0, 0x3C, 0x30), // ANDA
        (0x8A, 0xF0, 0x0C, 0xFC), // ORA
        (0x88, 0xFF, 0x0F, 0xF0), // EORA
    ];
    for &(opcode, a, m, expected) in cases {
        let (mut cpu, mut bus) = load_hex(&[opcode, m]);
        cpu.a = a;
        cpu.cc.set(Ccr::C | Ccr::V);
        step(&mut cpu, &mut bus);
        assert_eq!(cpu.a, expected, "opcode {opcode:#04X}");
        assert!(cpu.cc.carry(), "opcode {opcode:#04X} must not touch C");
        assert!(!cpu.cc.overflow(), "opcode {opcode:#04X} must clear V");
    }
}

// ------------------------------------------------------- realistic programs

/// The classic 16-bit-addition idiom, and the reason `ADC` exists: the two
/// operands sit in the direct page, and the sum ends up in D.
const ADD_16: &str = r"
        org   $1000
        ldb   <$01
        addb  <$03
        lda   <$00
        adca  <$02
done:
";

#[test]
fn a_16_bit_addition_built_from_two_8_bit_ones() {
    // $2000 = $12 $34 (first operand), $2002 = $56 $78 (second).
    let (mut cpu, mut bus, program) = load_asm(ADD_16);
    cpu.dp = 0x20;
    bus.load(0x2000, &[0x12, 0x34, 0x56, 0x78]);
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.d(), 0x68AC, "$1234 + $5678");
}

#[test]
fn the_carry_propagates_between_the_two_halves() {
    // $12FF + $0001 = $1300 — only correct if ADDB's carry reaches ADCA.
    let (mut cpu, mut bus, program) = load_asm(ADD_16);
    cpu.dp = 0x20;
    bus.load(0x2000, &[0x12, 0xFF, 0x00, 0x01]);
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.d(), 0x1300);
}

#[test]
fn summing_a_table_with_a_walking_pointer() {
    // The loop unrolled: four ADDA ,X+ in a row, so nothing but the
    // post-increment moves the pointer.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        lda   #$00
        adda  ,x+
        adda  ,x+
        adda  ,x+
        adda  ,x+
done:
",
    );
    cpu.x = 0x2000;
    bus.load(0x2000, &[0x01, 0x02, 0x03, 0x04]);
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.a, 0x0A);
    assert_eq!(cpu.x, 0x2004, "the pointer walked the whole table");
}

// ----------------------------------------------------------- structural

/// Every operation in the block must behave identically on A and B.
#[test]
fn the_b_forms_mirror_the_a_forms() {
    // Immediate opcodes of the block, A side. The B side sits $40 above.
    for a_opcode in [0x80u8, 0x81, 0x82, 0x84, 0x85, 0x88, 0x89, 0x8A, 0x8B] {
        let (mut a_cpu, mut a_bus) = load_hex(&[a_opcode, 0x37]);
        a_cpu.a = 0x5A;
        let a_cycles = step(&mut a_cpu, &mut a_bus);

        let (mut b_cpu, mut b_bus) = load_hex(&[a_opcode + 0x40, 0x37]);
        b_cpu.b = 0x5A;
        let b_cycles = step(&mut b_cpu, &mut b_bus);

        assert_eq!(a_cycles, b_cycles, "opcode {a_opcode:#04X}");
        assert_eq!(a_cpu.a, b_cpu.b, "opcode {a_opcode:#04X}");
        assert_eq!(a_cpu.cc, b_cpu.cc, "opcode {a_opcode:#04X}");
        assert_eq!(b_cpu.a, 0x00, "the B form must not touch A");
    }
}

/// The whole block shares one cycle shape: 2 / 4 / 4+ / 5.
#[test]
fn the_whole_block_shares_the_datasheet_cycle_shape() {
    for column in [0x0u8, 0x1, 0x2, 0x4, 0x5, 0x6, 0x8, 0x9, 0xA, 0xB] {
        for base in [0x80u8, 0xC0] {
            let expected = [2u8, 4, 4, 5];
            for (i, want) in expected.iter().enumerate() {
                let opcode = base + (i as u8) * 0x10 + column;
                let info = OPCODES[opcode as usize];
                assert!(info.is_implemented(), "opcode {opcode:#04X} should exist");
                assert_eq!(info.cycles, *want, "opcode {opcode:#04X}");
            }
        }
    }
}

/// The block is dense: only the store column has a hole in it.
#[test]
fn the_only_hole_in_the_regular_block_is_the_immediate_store() {
    let mut holes = regular_block_holes();
    holes.sort_unstable();
    assert_eq!(holes, vec![0x87, 0xC7]);
}

fn regular_block_holes() -> Vec<u8> {
    let mut holes = Vec::new();
    for column in [0x0u8, 0x1, 0x2, 0x4, 0x5, 0x6, 0x7, 0x8, 0x9, 0xA, 0xB] {
        for base in [0x80u8, 0xC0] {
            for row in 0..4u8 {
                let opcode = base + row * 0x10 + column;
                if OPCODES[opcode as usize].mnemonic == Mnemonic::Illegal {
                    holes.push(opcode);
                }
            }
        }
    }
    holes
}
