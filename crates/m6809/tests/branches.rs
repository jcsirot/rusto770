//! Branches, short and long, and the first real loops.
//!
//! Up to now every test has been a straight line of instructions. With
//! branches the emulator can run programs that decide things, so this file
//! ends with a couple that do.

use m6809::{Bus, Ccr, Cpu, FlatBus, Page, Trap};

fn setup(program: &[u8]) -> (Cpu, FlatBus) {
    let mut bus = FlatBus::new();
    bus.load(0x1000, program);
    let mut cpu = Cpu::new();
    cpu.pc = 0x1000;
    (cpu, bus)
}

fn step(cpu: &mut Cpu, bus: &mut FlatBus) -> u8 {
    cpu.step(bus).expect("should not trap")
}

// ------------------------------------------------------------------- reach

#[test]
fn bra_jumps_relative_to_the_following_instruction() {
    // BRA +$10 at $1000-$1001. The reference is $1002, not $1000.
    let (mut cpu, mut bus) = setup(&[0x20, 0x10]);
    assert_eq!(step(&mut cpu, &mut bus), 3);
    assert_eq!(cpu.pc, 0x1012);
}

#[test]
fn bra_jumps_backwards_with_a_negative_offset() {
    let (mut cpu, mut bus) = setup(&[0x20, 0xFE]); // -2: back onto itself
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, 0x1000, "the classic one-instruction spin");
}

#[test]
fn brn_is_a_two_byte_nop() {
    // "Branch never" still reads its offset — it is part of the instruction.
    let (mut cpu, mut bus) = setup(&[0x21, 0x10]);
    assert_eq!(step(&mut cpu, &mut bus), 3);
    assert_eq!(cpu.pc, 0x1002);
}

#[test]
fn short_branches_reach_127_forwards_and_128_backwards() {
    let (mut cpu, mut bus) = setup(&[0x20, 0x7F]);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, 0x1081);

    let (mut cpu, mut bus) = setup(&[0x20, 0x80]);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, 0x0F82);
}

#[test]
fn lbra_reaches_across_the_whole_address_space() {
    let (mut cpu, mut bus) = setup(&[0x16, 0x40, 0x00]); // LBRA +$4000
    assert_eq!(step(&mut cpu, &mut bus), 5);
    assert_eq!(cpu.pc, 0x5003);

    let (mut cpu, mut bus) = setup(&[0x16, 0xF0, 0x00]); // LBRA -$1000
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, 0x0003);
}

#[test]
fn a_branch_offset_wraps_at_the_top_of_memory() {
    let mut bus = FlatBus::new();
    bus.load(0xFFF0, &[0x20, 0x7F]); // BRA +$7F from $FFF0
    let mut cpu = Cpu::new();
    cpu.pc = 0xFFF0;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, 0x0071, "$FFF2 + $7F wraps");
}

// ------------------------------------------------------------------ cycles

#[test]
fn short_branches_cost_three_cycles_either_way() {
    // BEQ, once with Z set and once without.
    for (z, expect_pc) in [(true, 0x1012u16), (false, 0x1002)] {
        let (mut cpu, mut bus) = setup(&[0x27, 0x10]);
        cpu.cc.set_to(Ccr::Z, z);
        assert_eq!(step(&mut cpu, &mut bus), 3, "Z = {z}");
        assert_eq!(cpu.pc, expect_pc, "Z = {z}");
    }
}

#[test]
fn long_conditional_branches_cost_one_more_when_taken() {
    // LBEQ: 5 cycles not taken, 6 taken. The datasheet writes it "5(6)".
    let (mut cpu, mut bus) = setup(&[0x10, 0x27, 0x40, 0x00]);
    cpu.cc.clear(Ccr::Z);
    assert_eq!(step(&mut cpu, &mut bus), 5);
    assert_eq!(cpu.pc, 0x1004);

    let (mut cpu, mut bus) = setup(&[0x10, 0x27, 0x40, 0x00]);
    cpu.cc.set(Ccr::Z);
    assert_eq!(step(&mut cpu, &mut bus), 6);
    assert_eq!(cpu.pc, 0x5004);
}

#[test]
fn lbrn_never_pays_the_extra_cycle() {
    let (mut cpu, mut bus) = setup(&[0x10, 0x21, 0x40, 0x00]);
    assert_eq!(step(&mut cpu, &mut bus), 5);
    assert_eq!(cpu.pc, 0x1004);
}

#[test]
fn the_prefix_is_not_charged_twice() {
    // Page 2 counts already include the `$10` fetch, so an LBEQ that is not
    // taken costs 5 in total, not 5 plus something for the prefix.
    let (mut cpu, mut bus) = setup(&[0x10, 0x27, 0x00, 0x00]);
    cpu.cc.clear(Ccr::Z);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.cycles, 5);
}

#[test]
fn the_unconditional_long_branch_does_not_exist_on_page_2() {
    // LBRA is $16 on page 1; $10 $20 is nothing at all.
    let (mut cpu, mut bus) = setup(&[0x10, 0x20, 0x00, 0x00]);
    assert_eq!(
        cpu.step(&mut bus),
        Err(Trap::IllegalOpcode {
            page: Page::Two,
            opcode: 0x20,
        })
    );
}

// --------------------------------------------------- conditions, exhaustively

/// A branch condition's meaning, written as a comparison of the two operands.
type Oracle<T> = fn(T, T) -> bool;

/// Runs `CMPA #m` with A = `a`, then the branch at `opcode`, and reports
/// whether it was taken.
fn compare_and_branch(cpu: &mut Cpu, bus: &mut FlatBus, opcode: u8, a: u8, m: u8) -> bool {
    // $1000: CMPA #m   $1002: Bcc +$10   $1004: next
    bus.load(0x1000, &[0x81, m, opcode, 0x10]);
    *cpu = Cpu::new();
    cpu.pc = 0x1000;
    cpu.a = a;
    step(cpu, bus);
    step(cpu, bus);
    cpu.pc == 0x1014
}

/// Every unsigned condition, over every pair of bytes.
///
/// The expectation is not a second copy of the flag formula: it is what the
/// comparison *means*, written with Rust's own `u8` ordering. If the ALU sets a
/// flag wrongly, or a condition reads the wrong one, these disagree.
#[test]
fn the_unsigned_conditions_match_unsigned_comparison() {
    let mut bus = FlatBus::new();
    let mut cpu = Cpu::new();

    let cases: &[(u8, Oracle<u8>)] = &[
        (0x22, |a, m| a > m),  // BHI
        (0x23, |a, m| a <= m), // BLS
        (0x24, |a, m| a >= m), // BCC, also spelled BHS
        (0x25, |a, m| a < m),  // BCS, also spelled BLO
        (0x26, |a, m| a != m), // BNE
        (0x27, |a, m| a == m), // BEQ
    ];

    for &(opcode, expected) in cases {
        for a in 0..=u8::MAX {
            for m in 0..=u8::MAX {
                let taken = compare_and_branch(&mut cpu, &mut bus, opcode, a, m);
                assert_eq!(
                    taken,
                    expected(a, m),
                    "opcode {opcode:#04X} with A = {a:#04X}, M = {m:#04X}"
                );
            }
        }
    }
}

/// Every signed condition, over every pair of bytes.
///
/// This is where `V` earns its keep: `$80 - $01` overflows, so the result looks
/// positive while the true comparison says otherwise. A `BGE` that read `N`
/// alone would pass most of these and fail exactly there.
#[test]
fn the_signed_conditions_match_signed_comparison() {
    let mut bus = FlatBus::new();
    let mut cpu = Cpu::new();

    let cases: &[(u8, Oracle<i8>)] = &[
        (0x2C, |a, m| a >= m), // BGE
        (0x2D, |a, m| a < m),  // BLT
        (0x2E, |a, m| a > m),  // BGT
        (0x2F, |a, m| a <= m), // BLE
    ];

    for &(opcode, expected) in cases {
        for a in 0..=u8::MAX {
            for m in 0..=u8::MAX {
                let taken = compare_and_branch(&mut cpu, &mut bus, opcode, a, m);
                assert_eq!(
                    taken,
                    expected(a as i8, m as i8),
                    "opcode {opcode:#04X} with A = {a:#04X}, M = {m:#04X}"
                );
            }
        }
    }
}

#[test]
fn signed_and_unsigned_disagree_where_they_should() {
    // $80 vs $01 is the case that separates them: 128 > 1 unsigned, but
    // -128 < 1 signed. Both answers are correct; the program picks which one
    // it meant by choosing BHI or BGT.
    let mut bus = FlatBus::new();
    let mut cpu = Cpu::new();
    assert!(
        compare_and_branch(&mut cpu, &mut bus, 0x22, 0x80, 0x01),
        "BHI"
    );
    assert!(
        !compare_and_branch(&mut cpu, &mut bus, 0x2E, 0x80, 0x01),
        "BGT"
    );
}

#[test]
fn the_flag_only_conditions_read_their_flag() {
    let cases: &[(u8, u8, bool)] = &[
        // (opcode, flag, taken when the flag is set)
        (0x28, Ccr::V, false), // BVC
        (0x29, Ccr::V, true),  // BVS
        (0x2A, Ccr::N, false), // BPL
        (0x2B, Ccr::N, true),  // BMI
    ];
    for &(opcode, flag, taken_when_set) in cases {
        for set in [false, true] {
            let (mut cpu, mut bus) = setup(&[opcode, 0x10]);
            cpu.cc.set_to(flag, set);
            step(&mut cpu, &mut bus);
            let taken = cpu.pc == 0x1012;
            assert_eq!(
                taken,
                set == taken_when_set,
                "opcode {opcode:#04X} with flag set = {set}"
            );
        }
    }
}

// ------------------------------------------------------------ actual loops

/// Runs until PC reaches `until`, or panics if it takes too long.
fn run_until(cpu: &mut Cpu, bus: &mut FlatBus, until: u16) {
    for _ in 0..1000 {
        if cpu.pc == until {
            return;
        }
        step(cpu, bus);
    }
    panic!("the program never reached {until:#06X}");
}

#[test]
fn a_counted_loop_sums_a_table() {
    // The first program in this project that loops.
    //
    //          LDA  #$00        86 00
    //          LDB  #$04        C6 04
    //   loop:  ADDA ,X+         AB 80
    //          SUBB #$01        C0 01
    //          BNE  loop        26 FA
    //   done:
    let (mut cpu, mut bus) = setup(&[
        0x86, 0x00, // LDA #$00
        0xC6, 0x04, // LDB #$04
        0xAB, 0x80, // loop: ADDA ,X+
        0xC0, 0x01, //       SUBB #$01
        0x26, 0xFA, //       BNE loop
    ]);
    cpu.x = 0x2000;
    bus.load(0x2000, &[0x10, 0x20, 0x30, 0x40]);

    run_until(&mut cpu, &mut bus, 0x100A);

    assert_eq!(cpu.a, 0xA0, "$10 + $20 + $30 + $40");
    assert_eq!(cpu.b, 0x00, "the counter ran out");
    assert_eq!(cpu.x, 0x2004, "the pointer walked the table exactly once");
}

#[test]
fn a_loop_fills_a_buffer() {
    //          LDA  #$FF        86 FF
    //          LDB  #$08        C6 08
    //   loop:  STA  ,X+         A7 80
    //          SUBB #$01        C0 01
    //          BNE  loop        26 FA
    let (mut cpu, mut bus) = setup(&[
        0x86, 0xFF, // LDA #$FF
        0xC6, 0x08, // LDB #$08
        0xA7, 0x80, // loop: STA ,X+
        0xC0, 0x01, //       SUBB #$01
        0x26, 0xFA, //       BNE loop
    ]);
    cpu.x = 0x3000;

    run_until(&mut cpu, &mut bus, 0x100A);

    for addr in 0x3000..0x3008u16 {
        assert_eq!(bus.read(addr), 0xFF, "at {addr:#06X}");
    }
    assert_eq!(bus.read(0x3008), 0x00, "and not one byte further");
}

#[test]
fn a_forward_branch_skips_over_an_instruction() {
    // The "keep the larger value" idiom, the shape every max/min loop is
    // built from:
    //
    //   $1000  CMPA ,X       A1 84
    //   $1002  BHS  +2       24 02
    //   $1004  LDA  ,X       A6 84   <- skipped when A is already the larger
    //   $1006
    let program = &[0xA1, 0x84, 0x24, 0x02, 0xA6, 0x84];

    // A below the byte: the branch falls through and A picks it up.
    let (mut cpu, mut bus) = setup(program);
    cpu.x = 0x2000;
    bus.load(0x2000, &[0x42]);
    cpu.a = 0x10;
    step(&mut cpu, &mut bus);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, 0x1004, "BHS not taken");
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.a, 0x42);

    // A above it: the branch jumps over the load and A keeps its value.
    let (mut cpu, mut bus) = setup(program);
    cpu.x = 0x2000;
    bus.load(0x2000, &[0x42]);
    cpu.a = 0x99;
    step(&mut cpu, &mut bus);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, 0x1006, "BHS taken, jumping over the load");
    assert_eq!(cpu.a, 0x99);
}
