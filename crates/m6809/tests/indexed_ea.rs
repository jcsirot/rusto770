//! Indexed mode evaluation: effective addresses and side effects.
//!
//! The `indexed` module tests postbyte *decoding*. This file tests what happens
//! next: computing the address, modifying the index registers, indirection and
//! cycle counting.

use m6809::{Cpu, FlatBus, IndexReg};

/// Sets up a CPU with a program at `$1000` and PC pointing at it.
fn setup(program: &[u8]) -> (Cpu, FlatBus) {
    let mut bus = FlatBus::new();
    bus.load(0x1000, program);
    let mut cpu = Cpu::new();
    cpu.pc = 0x1000;
    (cpu, bus)
}

/// Runs an indexed mode and returns the effective address.
fn ea(cpu: &mut Cpu, bus: &mut FlatBus) -> u16 {
    cpu.ea_indexed(bus)
}

// ------------------------------------------------------------------- offsets

#[test]
fn offset_5_bit_positive_and_negative() {
    let (mut cpu, mut bus) = setup(&[0x05]); // +5,X
    cpu.x = 0x2000;
    assert_eq!(ea(&mut cpu, &mut bus), 0x2005);

    let (mut cpu, mut bus) = setup(&[0x1F]); // -1,X
    cpu.x = 0x2000;
    assert_eq!(ea(&mut cpu, &mut bus), 0x1FFF);
}

#[test]
fn offset_8_bit_is_signed() {
    let (mut cpu, mut bus) = setup(&[0x88, 0x80]); // -128,X
    cpu.x = 0x2000;
    assert_eq!(ea(&mut cpu, &mut bus), 0x1F80);

    let (mut cpu, mut bus) = setup(&[0x88, 0x7F]); // +127,X
    cpu.x = 0x2000;
    assert_eq!(ea(&mut cpu, &mut bus), 0x207F);
}

#[test]
fn offset_16_bit_is_big_endian() {
    let (mut cpu, mut bus) = setup(&[0x89, 0x12, 0x34]); // $1234,X
    cpu.x = 0x1000;
    assert_eq!(ea(&mut cpu, &mut bus), 0x2234);
}

#[test]
fn no_offset() {
    let (mut cpu, mut bus) = setup(&[0xA4]); // ,Y
    cpu.y = 0x3456;
    assert_eq!(ea(&mut cpu, &mut bus), 0x3456);
}

// ------------------------------------------------------- accumulator offsets

#[test]
fn offset_by_a_is_sign_extended() {
    let (mut cpu, mut bus) = setup(&[0x86]); // A,X
    cpu.x = 0x1000;
    cpu.a = 0xFF; // -1, not +255
    assert_eq!(ea(&mut cpu, &mut bus), 0x0FFF);
}

#[test]
fn offset_by_b_is_sign_extended() {
    let (mut cpu, mut bus) = setup(&[0x85]); // B,X
    cpu.x = 0x1000;
    cpu.b = 0x80; // -128
    assert_eq!(ea(&mut cpu, &mut bus), 0x0F80);
}

#[test]
fn offset_by_d_is_a_full_word() {
    let (mut cpu, mut bus) = setup(&[0x8B]); // D,X
    cpu.x = 0x1000;
    cpu.a = 0x12;
    cpu.b = 0x34;
    assert_eq!(ea(&mut cpu, &mut bus), 0x2234);
}

// ------------------------------------------------ auto-increment / decrement

#[test]
fn post_increment_returns_the_address_from_before() {
    let (mut cpu, mut bus) = setup(&[0x80]); // ,X+
    cpu.x = 0x2000;
    assert_eq!(ea(&mut cpu, &mut bus), 0x2000);
    assert_eq!(cpu.x, 0x2001);

    let (mut cpu, mut bus) = setup(&[0x81]); // ,X++
    cpu.x = 0x2000;
    assert_eq!(ea(&mut cpu, &mut bus), 0x2000);
    assert_eq!(cpu.x, 0x2002);
}

#[test]
fn pre_decrement_returns_the_address_from_after() {
    let (mut cpu, mut bus) = setup(&[0x82]); // ,-X
    cpu.x = 0x2000;
    assert_eq!(ea(&mut cpu, &mut bus), 0x1FFF);
    assert_eq!(cpu.x, 0x1FFF);

    let (mut cpu, mut bus) = setup(&[0x83]); // ,--X
    cpu.x = 0x2000;
    assert_eq!(ea(&mut cpu, &mut bus), 0x1FFE);
    assert_eq!(cpu.x, 0x1FFE);
}

#[test]
fn all_four_registers_are_updated_correctly() {
    // `,R++` on each of the four base registers.
    let cases = [
        (0x81u8, IndexReg::X),
        (0xA1, IndexReg::Y),
        (0xC1, IndexReg::U),
        (0xE1, IndexReg::S),
    ];
    for (postbyte, reg) in cases {
        let (mut cpu, mut bus) = setup(&[postbyte]);
        cpu.set_index_reg(reg, 0x4000);
        assert_eq!(ea(&mut cpu, &mut bus), 0x4000, "postbyte {postbyte:#04X}");
        assert_eq!(cpu.index_reg(reg), 0x4002, "postbyte {postbyte:#04X}");
        // And the other three registers have not moved.
        for other in [IndexReg::X, IndexReg::Y, IndexReg::U, IndexReg::S] {
            if other != reg {
                assert_eq!(cpu.index_reg(other), 0, "postbyte {postbyte:#04X}");
            }
        }
    }
}

#[test]
fn registers_wrap_at_16_bits() {
    let (mut cpu, mut bus) = setup(&[0x81]); // ,X++
    cpu.x = 0xFFFF;
    assert_eq!(ea(&mut cpu, &mut bus), 0xFFFF);
    assert_eq!(cpu.x, 0x0001);

    let (mut cpu, mut bus) = setup(&[0x83]); // ,--X
    cpu.x = 0x0001;
    assert_eq!(ea(&mut cpu, &mut bus), 0xFFFF);
    assert_eq!(cpu.x, 0xFFFF);
}

// --------------------------------------------------------------- PC-relative

#[test]
fn pcr_is_computed_after_the_complete_instruction() {
    // The postbyte is at $1000, the offset at $1001. At evaluation time PC is
    // $1002: that is the reference, not $1000.
    let (mut cpu, mut bus) = setup(&[0x8C, 0x05]); // 5,PCR
    assert_eq!(ea(&mut cpu, &mut bus), 0x1007);
    assert_eq!(cpu.pc, 0x1002);
}

#[test]
fn pcr_accepts_a_negative_offset() {
    let (mut cpu, mut bus) = setup(&[0x8C, 0xFE]); // -2,PCR
    assert_eq!(ea(&mut cpu, &mut bus), 0x1000); // back onto the postbyte
}

#[test]
fn pcr_16_bit() {
    // Postbyte at $1000, offset at $1001-$1002, so PC = $1003.
    let (mut cpu, mut bus) = setup(&[0x8D, 0x10, 0x00]); // $1000,PCR
    assert_eq!(ea(&mut cpu, &mut bus), 0x2003);
}

#[test]
fn pcr_ignores_the_register_field() {
    // $8C, $AC, $CC, $EC all encode "8-bit PC-relative".
    for postbyte in [0x8Cu8, 0xAC, 0xCC, 0xEC] {
        let (mut cpu, mut bus) = setup(&[postbyte, 0x10]);
        cpu.x = 0xDEAD;
        cpu.y = 0xDEAD;
        cpu.u = 0xDEAD;
        cpu.s = 0xDEAD;
        assert_eq!(ea(&mut cpu, &mut bus), 0x1012, "postbyte {postbyte:#04X}");
    }
}

// --------------------------------------------------------------- indirection

#[test]
fn simple_indirection() {
    let (mut cpu, mut bus) = setup(&[0x94]); // [,X]
    cpu.x = 0x2000;
    bus.load(0x2000, &[0xAB, 0xCD]);
    assert_eq!(ea(&mut cpu, &mut bus), 0xABCD);
}

#[test]
fn indirection_with_offset() {
    let (mut cpu, mut bus) = setup(&[0x98, 0x10]); // [$10,X]
    cpu.x = 0x2000;
    bus.load(0x2010, &[0x12, 0x34]);
    assert_eq!(ea(&mut cpu, &mut bus), 0x1234);
}

#[test]
fn indirection_with_auto_increment() {
    // [,X++]: the increment happens, then the indirect read is done at the
    // address from before the increment.
    let (mut cpu, mut bus) = setup(&[0x91]);
    cpu.x = 0x2000;
    bus.load(0x2000, &[0x30, 0x00]);
    assert_eq!(ea(&mut cpu, &mut bus), 0x3000);
    assert_eq!(cpu.x, 0x2002);
}

#[test]
fn indirect_extended_address() {
    let (mut cpu, mut bus) = setup(&[0x9F, 0x30, 0x00]); // [$3000]
    bus.load(0x3000, &[0x12, 0x34]);
    assert_eq!(ea(&mut cpu, &mut bus), 0x1234);
    assert_eq!(cpu.pc, 0x1003);
}

#[test]
fn indirection_at_the_end_of_memory() {
    // The indirect word read at $FFFF wraps onto $0000.
    let (mut cpu, mut bus) = setup(&[0x94]); // [,X]
    cpu.x = 0xFFFF;
    bus.load(0xFFFF, &[0xAA]);
    bus.load(0x0000, &[0x55]);
    assert_eq!(ea(&mut cpu, &mut bus), 0xAA55);
}

// ---------------------------------------------------------------- PC advance

#[test]
fn pc_advances_by_the_right_number_of_bytes() {
    let cases: &[(&[u8], u16)] = &[
        (&[0x00], 1),             // 5-bit offset
        (&[0x84], 1),             // ,X
        (&[0x88, 0x00], 2),       // 8-bit offset
        (&[0x89, 0x00, 0x00], 3), // 16-bit offset
        (&[0x8C, 0x00], 2),       // 8-bit PCR
        (&[0x8D, 0x00, 0x00], 3), // 16-bit PCR
        (&[0x9F, 0x00, 0x00], 3), // indirect extended address
    ];
    for (program, advance) in cases {
        let (mut cpu, mut bus) = setup(program);
        ea(&mut cpu, &mut bus);
        assert_eq!(cpu.pc, 0x1000 + advance, "program {program:02X?}");
    }
}

// -------------------------------------------------------------------- cycles

#[test]
fn extra_cycles_are_counted() {
    let cases: &[(&[u8], u64)] = &[
        (&[0x84], 0),             // ,X
        (&[0x94], 3),             // [,X]
        (&[0x00], 1),             // 5-bit
        (&[0x8B], 4),             // D,X
        (&[0x9B], 7),             // [D,X]
        (&[0x8D, 0x00, 0x00], 5), // 16-bit PCR
        (&[0x9F, 0x00, 0x00], 5), // [$nnnn]
    ];
    for (program, cycles) in cases {
        let (mut cpu, mut bus) = setup(program);
        ea(&mut cpu, &mut bus);
        assert_eq!(cpu.cycles, *cycles, "program {program:02X?}");
    }
}

// ---------------------------------------------------------------- robustness

#[test]
fn no_postbyte_makes_evaluation_panic() {
    for postbyte in 0x00u8..=0xFF {
        let (mut cpu, mut bus) = setup(&[postbyte, 0xAA, 0x55]);
        cpu.x = 0x1234;
        cpu.y = 0x5678;
        cpu.u = 0x9ABC;
        cpu.s = 0xDEF0;
        cpu.a = 0xFF;
        cpu.b = 0x80;
        let _ = ea(&mut cpu, &mut bus);
    }
}
