//! Group D: the register transfers, the CC masks, and the odd ones.
//!
//! `TFR`, `EXG`, `ANDCC`, `ORCC`, `ABX`, `MUL`, `SEX` and `DAA`. Eight opcodes
//! and, between them, four of the traps the 6809 is known for: `ABX` adds B
//! unsigned where `LEAX B,X` sign-extends it, `MUL`'s carry is bit 7 of the
//! product's low byte, `SEX` leaves V alone against the datasheet, and `DAA`
//! is the reason H exists at all.

mod common;

use common::{LOAD_ADDR, load_asm, load_hex, run_until, step};
use m6809::{Bus, Ccr, Cpu, FlatBus, PairError, TransferReg, Trap, transfer};

// ------------------------------------------------------------ TFR and EXG

const TFR: u8 = 0x1F;
const EXG: u8 = 0x1E;

/// Loads `program` on a CPU whose every register holds a different value, so
/// that a transfer which moved the wrong one is visible rather than lucky.
fn seeded(program: &[u8]) -> (Cpu, FlatBus) {
    let (mut cpu, bus) = load_hex(program);
    cpu.a = 0x12;
    cpu.b = 0x34;
    cpu.x = 0x1111;
    cpu.y = 0x2222;
    cpu.u = 0x3333;
    cpu.s = 0x4444;
    cpu.dp = 0x78;
    cpu.cc = Ccr(0b1010_0101);
    (cpu, bus)
}

/// Reads a register by its transfer code, independently of how `exec` does.
fn read(cpu: &Cpu, reg: TransferReg) -> u16 {
    match reg {
        TransferReg::D => cpu.d(),
        TransferReg::X => cpu.x,
        TransferReg::Y => cpu.y,
        TransferReg::U => cpu.u,
        TransferReg::S => cpu.s,
        TransferReg::Pc => cpu.pc,
        TransferReg::A => u16::from(cpu.a),
        TransferReg::B => u16::from(cpu.b),
        TransferReg::Cc => u16::from(cpu.cc.bits()),
        TransferReg::Dp => u16::from(cpu.dp),
    }
}

fn write(cpu: &mut Cpu, reg: TransferReg, value: u16) {
    match reg {
        TransferReg::D => cpu.set_d(value),
        TransferReg::X => cpu.x = value,
        TransferReg::Y => cpu.y = value,
        TransferReg::U => cpu.u = value,
        TransferReg::S => cpu.s = value,
        TransferReg::Pc => cpu.pc = value,
        TransferReg::A => cpu.a = value as u8,
        TransferReg::B => cpu.b = value as u8,
        TransferReg::Cc => cpu.cc = Ccr(value as u8),
        TransferReg::Dp => cpu.dp = value as u8,
    }
}

/// Every legal pair, 8-bit and 16-bit alike, as `(postbyte, source, dest)`.
fn legal_pairs() -> Vec<(u8, TransferReg, TransferReg)> {
    (0x00u8..=0xFF)
        .filter_map(|postbyte| {
            transfer::decode(postbyte)
                .ok()
                .map(|(s, d)| (postbyte, s, d))
        })
        .collect()
}

#[test]
fn tfr_copies_the_source_and_moves_nothing_else() {
    // The whole CPU state is compared against a state built by hand, so
    // "nothing else moved" is asserted rather than sampled.
    for (postbyte, source, destination) in legal_pairs() {
        let (mut cpu, mut bus) = seeded(&[TFR, postbyte]);
        let before = cpu;

        let cycles = step(&mut cpu, &mut bus);

        let mut expected = before;
        // PC is past the opcode and the postbyte before anything is moved,
        // which is what `TFR PC,X` copies.
        expected.pc = LOAD_ADDR + 2;
        let value = read(&expected, source);
        write(&mut expected, destination, value);
        expected.cycles = before.cycles + 6;

        assert_eq!(cycles, 6, "TFR {source},{destination}");
        assert_eq!(
            cpu, expected,
            "TFR {source},{destination} ({postbyte:#04X})"
        );
    }
}

#[test]
fn exg_swaps_the_pair_and_moves_nothing_else() {
    for (postbyte, source, destination) in legal_pairs() {
        let (mut cpu, mut bus) = seeded(&[EXG, postbyte]);
        let before = cpu;

        let cycles = step(&mut cpu, &mut bus);

        let mut expected = before;
        expected.pc = LOAD_ADDR + 2;
        let from_source = read(&expected, source);
        let from_destination = read(&expected, destination);
        write(&mut expected, destination, from_source);
        write(&mut expected, source, from_destination);
        expected.cycles = before.cycles + 8;

        assert_eq!(cycles, 8, "EXG {source},{destination}");
        assert_eq!(
            cpu, expected,
            "EXG {source},{destination} ({postbyte:#04X})"
        );
    }
}

#[test]
fn exg_twice_is_the_identity() {
    // Except where PC is one of the two: exchanging with PC jumps, and the
    // second instruction is then somewhere else entirely.
    for (postbyte, source, destination) in legal_pairs() {
        if source == TransferReg::Pc || destination == TransferReg::Pc {
            continue;
        }
        let (mut cpu, mut bus) = seeded(&[EXG, postbyte, EXG, postbyte]);
        let before = cpu;

        step(&mut cpu, &mut bus);
        step(&mut cpu, &mut bus);

        let mut expected = before;
        expected.pc = LOAD_ADDR + 4;
        expected.cycles = before.cycles + 16;
        assert_eq!(cpu, expected, "EXG {source},{destination} twice");
    }
}

#[test]
fn tfr_and_exg_differ_by_what_becomes_of_the_source() {
    // The same postbyte, the same registers, two instructions: TFR $12 into B
    // and leaves A alone, EXG puts $34 back into A.
    for (opcode, expected_a) in [(TFR, 0x12u8), (EXG, 0x34)] {
        // Postbyte $89: source A, destination B.
        let (mut cpu, mut bus) = load_hex(&[opcode, 0x89]);
        cpu.a = 0x12;
        cpu.b = 0x34;
        step(&mut cpu, &mut bus);
        assert_eq!(cpu.b, 0x12, "the destination takes the source either way");
        assert_eq!(cpu.a, expected_a);
    }
}

#[test]
fn tfr_to_pc_is_a_jump() {
    let (mut cpu, mut bus) = load_hex(&[TFR, 0x15]); // TFR X,PC
    cpu.x = 0x4321;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, 0x4321);
    assert_eq!(cpu.x, 0x4321);
}

#[test]
fn neither_tfr_nor_exg_touches_cc_unless_cc_is_named() {
    for (postbyte, source, destination) in legal_pairs() {
        if source == TransferReg::Cc || destination == TransferReg::Cc {
            continue;
        }
        for opcode in [TFR, EXG] {
            let (mut cpu, mut bus) = load_hex(&[opcode, postbyte]);
            cpu.cc = Ccr(0b1010_0101);
            step(&mut cpu, &mut bus);
            assert_eq!(
                cpu.cc,
                Ccr(0b1010_0101),
                "{opcode:#04X} {source},{destination} disturbed CC"
            );
        }
    }
}

#[test]
fn cc_as_a_destination_is_written_wholesale() {
    // The exception to "transfers do not affect CC": CC is a register like
    // any other, and writing it writes all eight bits, flags included.
    let (mut cpu, mut bus) = load_hex(&[TFR, 0x8A]); // TFR A,CC
    cpu.a = 0b0101_1010;
    cpu.cc = Ccr(0b1010_0101);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.cc, Ccr(0b0101_1010));
    assert_eq!(cpu.a, 0b0101_1010, "TFR leaves the source alone");

    let (mut cpu, mut bus) = load_hex(&[EXG, 0xA9]); // EXG CC,B
    cpu.cc = Ccr(0b1010_0101);
    cpu.b = 0b0101_1010;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.cc, Ccr(0b0101_1010));
    assert_eq!(cpu.b, 0b1010_0101, "and EXG puts the old CC in B");
}

#[test]
fn exactly_the_same_width_postbytes_are_accepted() {
    // A loop over all 256 postbytes, for both opcodes: which ones run and
    // which ones trap is decided here and nowhere else.
    for postbyte in 0x00u8..=0xFF {
        let expected = transfer::decode(postbyte);
        for opcode in [TFR, EXG] {
            let (mut cpu, mut bus) = load_hex(&[opcode, postbyte]);
            let result = cpu.step(&mut bus);
            match expected {
                Ok(_) => assert!(result.is_ok(), "{opcode:#04X} {postbyte:#04X} should run"),
                Err(reason) => assert_eq!(
                    result,
                    Err(Trap::IllegalRegisterPair {
                        opcode,
                        postbyte,
                        reason
                    }),
                    "{opcode:#04X} {postbyte:#04X}"
                ),
            }
        }
    }
}

#[test]
fn a_mixed_width_transfer_traps_rather_than_guessing() {
    // Deliberate: real silicon does something for TFR A,X, it is undocumented,
    // and this project refuses undocumented behaviour. See `m6809::transfer`.
    let (mut cpu, mut bus) = load_hex(&[TFR, 0x81]); // TFR A,X
    cpu.a = 0x12;
    cpu.x = 0x1111;
    assert_eq!(
        cpu.step(&mut bus),
        Err(Trap::IllegalRegisterPair {
            opcode: TFR,
            postbyte: 0x81,
            reason: PairError::MixedWidth {
                source: TransferReg::A,
                destination: TransferReg::X,
            },
        })
    );
    assert_eq!(cpu.a, 0x12, "a refused transfer moves nothing");
    assert_eq!(cpu.x, 0x1111);
    assert_eq!(cpu.pc, LOAD_ADDR + 2, "PC is past the postbyte either way");
}

#[test]
fn an_undefined_register_code_traps_too() {
    // $6, $7 and $C..$F name nothing on an MC6809. The 6309 defines some of
    // them; this is not a 6309.
    let (mut cpu, mut bus) = load_hex(&[EXG, 0x66]);
    assert_eq!(
        cpu.step(&mut bus),
        Err(Trap::IllegalRegisterPair {
            opcode: EXG,
            postbyte: 0x66,
            reason: PairError::UndefinedCode(0x6),
        })
    );
}

// ------------------------------------------------------- ANDCC and ORCC

#[test]
fn orcc_and_andcc_mask_the_whole_register() {
    // The point of these two is the byte, not any one flag, so the assertion
    // is on the byte. `orcc #$50` masks both interrupts and `andcc #$AF`
    // unmasks them again — the idiom around a critical section.
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        orcc  #$50
        andcc #$AF
",
    );
    cpu.cc = Ccr(0b0000_1010);

    assert_eq!(step(&mut cpu, &mut bus), 3, "ORCC is 3 cycles");
    assert_eq!(cpu.cc, Ccr(0b0101_1010));

    assert_eq!(step(&mut cpu, &mut bus), 3, "ANDCC is 3 cycles");
    assert_eq!(cpu.cc, Ccr(0b0000_1010), "back where it started");
}

#[test]
fn andcc_can_clear_every_bit_and_orcc_can_set_every_bit() {
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        andcc #$00
        orcc  #$FF
",
    );
    cpu.cc = Ccr(0b1001_0110);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.cc, Ccr(0x00));
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.cc, Ccr(0xFF));
}

// ------------------------------------------------------------------- ABX

#[test]
fn abx_adds_b_unsigned_where_leax_sign_extends_it() {
    // The trap, put side by side: with B = $FF, ABX gives X + 255 and
    // LEAX B,X gives X − 1. Both are correct; they are different
    // instructions, and they agree for every B below $80.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldb   #$FF
        ldx   #$2000
        abx
        stx   $3000
        ldx   #$2000
        leax  b,x
        stx   $3002
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());

    assert_eq!(bus.read_u16(0x3000), 0x20FF, "ABX: X + 255");
    assert_eq!(bus.read_u16(0x3002), 0x1FFF, "LEAX B,X: X - 1");
}

#[test]
fn abx_wraps_and_touches_no_flag() {
    for b in 0..=u8::MAX {
        let (mut cpu, mut bus) = load_hex(&[0x3A]);
        cpu.b = b;
        cpu.x = 0xFF00;
        cpu.cc = Ccr(0b1010_0101);

        let cycles = step(&mut cpu, &mut bus);

        assert_eq!(cpu.x, 0xFF00u16.wrapping_add(u16::from(b)), "B = {b:#04X}");
        assert_eq!(cpu.b, b, "ABX leaves B alone");
        assert_eq!(cpu.cc, Ccr(0b1010_0101), "ABX affects no flags at all");
        assert_eq!(cycles, 3);
    }
}

// ------------------------------------------------------------------- MUL

#[test]
fn mul_matches_an_unsigned_multiply_over_every_operand_pair() {
    // All 65536 pairs. The carry is the interesting one: it is bit 7 of the
    // product's low byte, which is bit 7 of B after the multiply.
    let mut bus = FlatBus::new();
    bus.load(LOAD_ADDR, &[0x3D]);

    for a in 0..=u8::MAX {
        for b in 0..=u8::MAX {
            let mut cpu = Cpu::new();
            cpu.pc = LOAD_ADDR;
            cpu.a = a;
            cpu.b = b;

            let cycles = step(&mut cpu, &mut bus);

            let product = u16::from(a) * u16::from(b);
            assert_eq!(cpu.d(), product, "{a:#04X} * {b:#04X}");
            assert_eq!(cpu.cc.zero(), product == 0, "Z for {a:#04X} * {b:#04X}");
            assert_eq!(
                cpu.cc.carry(),
                cpu.b & 0x80 != 0,
                "C for {a:#04X} * {b:#04X}"
            );
            assert_eq!(cycles, 11);
        }
    }
}

#[test]
fn mul_leaves_n_v_and_h_alone() {
    for a in [0x00u8, 0x01, 0x7F, 0x80, 0xFF] {
        for b in [0x00u8, 0x01, 0x7F, 0x80, 0xFF] {
            for seed in [0x00u8, Ccr::N | Ccr::V | Ccr::H] {
                let (mut cpu, mut bus) = load_hex(&[0x3D]);
                cpu.a = a;
                cpu.b = b;
                cpu.cc = Ccr(seed);
                step(&mut cpu, &mut bus);
                assert_eq!(
                    cpu.cc.bits() & (Ccr::N | Ccr::V | Ccr::H),
                    seed & (Ccr::N | Ccr::V | Ccr::H),
                    "{a:#04X} * {b:#04X} from CC {seed:#04X}"
                );
            }
        }
    }
}

#[test]
fn mul_then_adca_zero_rounds_the_high_byte_to_nearest() {
    // What the strange carry is for. 10 * 51 = 510, which is 1.99 times 256:
    // the carry holds the top bit of the discarded remainder, so ADCA #0
    // rounds A up to 2 instead of truncating to 1.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        lda   #10
        ldb   #51
        mul
        adca  #0
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.a, 2, "510 / 256 rounded to nearest");

    // And the other way: 10 * 12 = 120, under half of 256, so the carry is
    // clear, nothing is added, and the high byte stays 0.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        lda   #10
        ldb   #12
        mul
        adca  #0
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.a, 0, "120 / 256 rounds down");
}

// ------------------------------------------------------------------- SEX

#[test]
fn sex_extends_b_into_a_and_reads_n_and_z_off_the_whole_word() {
    for b in 0..=u8::MAX {
        let (mut cpu, mut bus) = load_hex(&[0x1D]);
        cpu.a = 0x55; // overwritten whatever happens
        cpu.b = b;

        let cycles = step(&mut cpu, &mut bus);

        let expected_a = if b & 0x80 != 0 { 0xFF } else { 0x00 };
        assert_eq!(cpu.a, expected_a, "B = {b:#04X}");
        assert_eq!(cpu.b, b, "SEX leaves B alone");
        assert_eq!(cpu.d(), b as i8 as i16 as u16, "D is B, signed");
        assert_eq!(cpu.cc.negative(), b & 0x80 != 0, "N for {b:#04X}");
        assert_eq!(cpu.cc.zero(), b == 0, "Z is set exactly when B was zero");
        assert_eq!(cycles, 2);
    }
}

#[test]
fn sex_leaves_v_and_c_alone() {
    // The datasheet says SEX clears V. The silicon leaves it, per the
    // 6809Decoder notes — the same call this codebase makes for H after SUB.
    // Both directions, so a stray `clear` is caught either way.
    for b in 0..=u8::MAX {
        for seed in [0x00u8, Ccr::V | Ccr::C] {
            let (mut cpu, mut bus) = load_hex(&[0x1D]);
            cpu.b = b;
            cpu.cc = Ccr(seed);
            step(&mut cpu, &mut bus);
            assert_eq!(
                cpu.cc.overflow(),
                seed & Ccr::V != 0,
                "V after SEX with B = {b:#04X}"
            );
            assert_eq!(cpu.cc.carry(), seed & Ccr::C != 0, "C after SEX");
        }
    }
}

// ------------------------------------------------------------------- DAA

#[test]
fn daa_reads_h_and_c_out_of_cc_and_corrects_a() {
    // $1A is not valid BCD after the fact, but it is what 9 + 1 leaves in A,
    // and correcting it to $20 is the whole job.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        lda   #$19
        adda  #$01
        daa
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.a, 0x20);
    assert!(!cpu.cc.carry(), "19 + 1 does not leave the two digits");
}

#[test]
fn daa_costs_two_cycles() {
    let (mut cpu, mut bus) = load_hex(&[0x19]);
    assert_eq!(step(&mut cpu, &mut bus), 2);
}

#[test]
fn a_four_digit_bcd_addition_carries_between_the_bytes() {
    // The multi-byte idiom end to end: 4567 + 2895 = 7462, two packed-BCD
    // bytes each, low byte with ADDA/DAA and high byte with ADCA/DAA. It
    // works only because DAA never clears an incoming carry.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        lda   $2001       ; low byte of the first operand
        adda  $2003
        daa
        sta   $2005
        lda   $2000       ; high byte, with the carry from the low one
        adca  $2002
        daa
        sta   $2004
done:

        org   $2000
        fcb   $45,$67     ; 4567
        fcb   $28,$95     ; 2895
        fcb   $00,$00     ; the answer lands here
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());

    assert_eq!(bus.read(0x2004), 0x74, "high byte of 7462");
    assert_eq!(bus.read(0x2005), 0x62, "low byte of 7462");
}

#[test]
fn a_bcd_addition_that_overflows_four_digits_leaves_the_carry_set() {
    // 9999 + 0001 = 10000: the fifth digit has nowhere to go, and C is what
    // says so.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        lda   #$99
        adda  #$01
        daa
        lda   #$99
        adca  #$00
        daa
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.a, 0x00, "the high byte wrapped to 00");
    assert!(
        cpu.cc.carry(),
        "and the carry out of the top digit survived"
    );
}
