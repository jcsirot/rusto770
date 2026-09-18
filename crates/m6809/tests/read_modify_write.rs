//! The read-modify-write block: `NEG`, `COM`, `LSR`, `ROR`, `ASR`, `ASL`,
//! `ROL`, `DEC`, `INC`, `TST` and `CLR`, on `A`, on `B`, and on memory.
//!
//! The flag arithmetic is settled in `alu`'s unit tests, over all 256 inputs
//! of each operation. What is left here is what those cannot see: which opcode
//! reaches which operation, and — the point of this group — **which bus
//! accesses actually happen**. `CLR` reads before it writes and `TST` does not
//! write at all, and neither fact shows up in any register.

mod common;

use common::{Access, load_asm, load_asm_tracing, load_hex, run_until, step};
use m6809::{Bus, Ccr};

// ------------------------------------------------- the accesses on the bus

/// The eleven operations, spelled for a memory operand.
const MEMORY_FORMS: [&str; 11] = [
    "neg", "com", "lsr", "ror", "asr", "asl", "rol", "dec", "inc", "tst", "clr",
];

#[test]
fn clr_reads_the_location_before_overwriting_it() {
    // The one that matters. `CLR` looks like a pure write and is not: on a
    // TO7/70 the read is what acknowledges a PIA interrupt, and a program
    // built around that hangs if the read never happens. No register can show
    // this, so the bus has to.
    let (mut cpu, mut bus, _) = load_asm_tracing(
        r"
        org   $1000
        clr   $2000
",
    );
    step(&mut cpu, &mut bus);
    assert_eq!(
        bus.accesses_to(0x2000),
        vec![Access::Read(0x2000), Access::Write(0x2000)],
        "CLR must read before it writes"
    );
    assert_eq!(bus.peek(0x2000), 0x00);
}

#[test]
fn every_memory_form_but_tst_reads_then_writes() {
    for op in MEMORY_FORMS {
        let (mut cpu, mut bus, _) =
            load_asm_tracing(&format!("        org $1000\n        {op} $2000\n"));
        step(&mut cpu, &mut bus);

        let expected = if op == "tst" {
            vec![Access::Read(0x2000)]
        } else {
            vec![Access::Read(0x2000), Access::Write(0x2000)]
        };
        assert_eq!(bus.accesses_to(0x2000), expected, "{op} $2000");
    }
}

#[test]
fn tst_reads_its_operand_and_writes_nothing() {
    // The mirror of CLR: a write of the same value is still a write, and to
    // an I/O register it is not a no-op.
    let (mut cpu, mut bus, _) = load_asm_tracing(
        r"
        org   $1000
        tst   $2000
",
    );
    bus.load(0x2000, &[0x80]);
    step(&mut cpu, &mut bus);
    assert_eq!(bus.accesses_to(0x2000), vec![Access::Read(0x2000)]);
    assert!(cpu.cc.negative(), "but the flags still come from the value");
    assert!(!cpu.cc.zero());
}

#[test]
fn the_indexed_and_extended_forms_read_before_writing_too() {
    // The rule belongs to the instruction, not to one addressing mode.
    for source in ["clr   ,x", "clr   $2000", "clr   <$00"] {
        let (mut cpu, mut bus, _) =
            load_asm_tracing(&format!("        org $1000\n        {source}\n"));
        cpu.x = 0x2000;
        cpu.dp = 0x20;
        step(&mut cpu, &mut bus);
        assert_eq!(
            bus.accesses_to(0x2000),
            vec![Access::Read(0x2000), Access::Write(0x2000)],
            "{source}"
        );
    }
}

#[test]
fn an_inherent_form_touches_the_bus_only_to_fetch_itself() {
    // CLRA has no memory operand at all, so the only access is the opcode.
    let (mut cpu, mut bus, _) = load_asm_tracing(
        r"
        org   $1000
        clra
",
    );
    cpu.a = 0x42;
    step(&mut cpu, &mut bus);
    assert_eq!(bus.log, vec![Access::Read(0x1000)]);
    assert_eq!(cpu.a, 0x00);
}

// ------------------------------------------------------- reaching the value

#[test]
fn every_operation_reaches_the_accumulator_it_names() {
    // One program, every inherent form, each starting from a value chosen so
    // the results are all different.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        lda   #$3C
        nega
        lda   #$3C
        coma
        lda   #$3C
        lsra
        lda   #$3C
        asra
        lda   #$3C
        asla
        lda   #$3C
        deca
        lda   #$3C
        inca
done:
",
    );
    let expected = [0xC4u8, 0xC3, 0x1E, 0x1E, 0x78, 0x3B, 0x3D];
    for want in expected {
        step(&mut cpu, &mut bus); // the LDA
        step(&mut cpu, &mut bus); // the operation
        assert_eq!(cpu.a, want, "at {:#06X}", cpu.pc);
    }
    assert_eq!(cpu.pc, program.symbol("done").unwrap());
}

#[test]
fn the_b_forms_behave_exactly_like_the_a_forms() {
    // $50 sits $10 above $40 and must do the same thing to the other
    // accumulator, flags included — the same property LDB has against LDA.
    for op in MEMORY_FORMS {
        for value in [0x00u8, 0x01, 0x7F, 0x80, 0xFF] {
            let (mut a_cpu, mut a_bus, _) =
                load_asm(&format!("        org $1000\n        {op}a\n"));
            a_cpu.a = value;
            a_cpu.cc.set(Ccr::C);
            let a_cycles = step(&mut a_cpu, &mut a_bus);

            let (mut b_cpu, mut b_bus, _) =
                load_asm(&format!("        org $1000\n        {op}b\n"));
            b_cpu.b = value;
            b_cpu.cc.set(Ccr::C);
            let b_cycles = step(&mut b_cpu, &mut b_bus);

            assert_eq!(a_cycles, b_cycles, "{op} on {value:#04X}");
            assert_eq!(a_cpu.a, b_cpu.b, "{op} on {value:#04X}");
            assert_eq!(a_cpu.cc, b_cpu.cc, "{op} on {value:#04X}");
            assert_eq!(a_cpu.b, 0, "{op}a must not touch B");
            assert_eq!(b_cpu.a, 0, "{op}b must not touch A");
        }
    }
}

#[test]
fn a_memory_form_computes_on_what_it_read() {
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        com   $2000
        org   $2000
        fcb   $3C
",
    );
    assert_eq!(step(&mut cpu, &mut bus), 7);
    assert_eq!(bus.read(0x2000), 0xC3);
}

#[test]
fn an_indexed_form_applies_the_postbyte_side_effect() {
    // INC ,X+ — the walking increment. Base 6, plus 2 for `,R+`.
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        inc   ,x+
",
    );
    cpu.x = 0x2000;
    bus.load(0x2000, &[0x41]);
    assert_eq!(step(&mut cpu, &mut bus), 8);
    assert_eq!(bus.read(0x2000), 0x42);
    assert_eq!(cpu.x, 0x2001);
}

// -------------------------------------------------------------- the flags

#[test]
fn nothing_in_the_block_touches_the_half_carry() {
    // The uniform rule, checked through the dispatcher this time, and in both
    // directions so a stray `set` or `clear` would show.
    for op in MEMORY_FORMS {
        for preset in [true, false] {
            let (mut cpu, mut bus, _) = load_asm(&format!("        org $1000\n        {op}a\n"));
            cpu.a = 0x8F;
            cpu.cc.set_to(Ccr::H, preset);
            step(&mut cpu, &mut bus);
            assert_eq!(cpu.cc.contains(Ccr::H), preset, "{op}a");
        }
    }
}

#[test]
fn com_always_sets_carry_and_neg_sets_it_for_every_operand_but_zero() {
    // Both look wrong and are not. COM inherits its C from the 6800, where it
    // was $FF - M and therefore always borrowed. NEG's C is the borrow out of
    // 0 - M, so only $00 clears it.
    for value in [0x00u8, 0x01, 0x80, 0xFF] {
        let (mut cpu, mut bus, _) = load_asm(
            r"
        org   $1000
        coma
",
        );
        cpu.a = value;
        cpu.cc.clear(Ccr::C);
        step(&mut cpu, &mut bus);
        assert!(cpu.cc.carry(), "COM on {value:#04X} must set C");

        let (mut cpu, mut bus, _) = load_asm(
            r"
        org   $1000
        nega
",
        );
        cpu.a = value;
        cpu.cc.clear(Ccr::C);
        step(&mut cpu, &mut bus);
        assert_eq!(cpu.cc.carry(), value != 0, "NEG on {value:#04X}");
    }
}

#[test]
fn inc_and_dec_leave_the_carry_chain_alone() {
    // This is what makes INC and DEC usable inside a multi-byte addition.
    for op in ["inca", "deca"] {
        for preset in [true, false] {
            let (mut cpu, mut bus, _) = load_asm(&format!("        org $1000\n        {op}\n"));
            cpu.a = 0xFF;
            cpu.cc.set_to(Ccr::C, preset);
            step(&mut cpu, &mut bus);
            assert_eq!(cpu.cc.carry(), preset, "{op}");
        }
    }
}

#[test]
fn tst_leaves_carry_alone_and_clr_clears_it() {
    // The pair worth putting side by side: both are "harmless" instructions,
    // and only one of them is harmless to C.
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        tsta
",
    );
    cpu.a = 0x01;
    cpu.cc.set(Ccr::C);
    step(&mut cpu, &mut bus);
    assert!(cpu.cc.carry(), "TST does not touch C");

    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        clra
",
    );
    cpu.cc.set(Ccr::C);
    step(&mut cpu, &mut bus);
    assert!(!cpu.cc.carry(), "CLR does clear C");
    assert!(cpu.cc.zero(), "and is the one operation that always sets Z");
}

#[test]
fn the_right_shifts_leave_overflow_alone() {
    // The 6800 computed V as N XOR C for these; the 6809 does not compute it
    // at all. M6809 Programming Manual, Appendix A: "V — Not affected" for
    // LSR, ROR and ASR alike.
    for op in ["lsra", "rora", "asra"] {
        for preset in [true, false] {
            for value in [0x00u8, 0x01, 0x80, 0xFF] {
                let (mut cpu, mut bus, _) = load_asm(&format!("        org $1000\n        {op}\n"));
                cpu.a = value;
                cpu.cc.set_to(Ccr::V, preset);
                step(&mut cpu, &mut bus);
                assert_eq!(cpu.cc.overflow(), preset, "{op} on {value:#04X}");
            }
        }
    }
}

#[test]
fn the_left_shifts_compute_overflow_from_the_operand() {
    // ASL and ROL do define V: bit 7 XOR bit 6 of the operand, which is when
    // doubling changes the sign.
    for (value, overflow) in [(0x3Fu8, false), (0x40, true), (0xC0, false), (0x80, true)] {
        for op in ["asla", "rola"] {
            let (mut cpu, mut bus, _) = load_asm(&format!("        org $1000\n        {op}\n"));
            cpu.a = value;
            cpu.cc.clear(Ccr::C);
            step(&mut cpu, &mut bus);
            assert_eq!(cpu.cc.overflow(), overflow, "{op} on {value:#04X}");
        }
    }
}

#[test]
fn lsr_always_clears_negative() {
    // A zero comes in at the top, so the result cannot be negative.
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        lsra
",
    );
    cpu.a = 0xFF;
    cpu.cc.set(Ccr::N);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.a, 0x7F);
    assert!(!cpu.cc.negative());
}

#[test]
fn ror_rotates_the_carry_into_bit_7() {
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        rora
",
    );
    cpu.a = 0x00;
    cpu.cc.set(Ccr::C);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.a, 0x80, "the carry came in at the top");
    assert!(!cpu.cc.carry(), "and bit 0 of the operand went out");
    assert!(cpu.cc.negative());
}

// ------------------------------------------------------------- the idioms

#[test]
fn lsr_then_ror_shifts_a_16_bit_value_right() {
    // This is how a 16-bit right shift is written on a 6809, and it works
    // only because the carry threads from one instruction to the next.
    // $1234 >> 1 == $091A.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldd   #$1234
        lsra
        rorb
        std   $2000
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.d(), 0x091A);
    assert_eq!(bus.read(0x2000), 0x09);
    assert_eq!(bus.read(0x2001), 0x1A);
}

#[test]
fn asl_then_rol_shifts_a_16_bit_value_left() {
    // The same going the other way: $1234 << 1 == $2468. The bit leaving B
    // has to arrive in A, and only C carries it there.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldd   #$1234
        aslb
        rola
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.d(), 0x2468);
}

#[test]
fn a_16_bit_right_shift_carries_the_low_bit_of_the_high_byte_across() {
    // The case that fails when the two instructions do not share C: bit 0 of
    // A must become bit 7 of B. $0100 >> 1 == $0080.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldd   #$0100
        lsra
        rorb
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.d(), 0x0080);
}

#[test]
fn dec_and_bne_count_a_loop_down_in_memory() {
    // DEC on memory, which is the form a counter in a variable uses.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        lda   #5
        sta   count
loop:   incb
        dec   count
        bne   loop
done:
        org   $2000
count:  rmb   1
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.b, 5, "the loop ran five times");
    assert_eq!(bus.read(program.symbol("count").unwrap()), 0);
}

#[test]
fn neg_on_memory_negates_in_place() {
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        neg   $2000
        org   $2000
        fcb   $01
",
    );
    step(&mut cpu, &mut bus);
    assert_eq!(bus.read(0x2000), 0xFF);
    assert!(cpu.cc.negative());
    assert!(cpu.cc.carry(), "0 - 1 borrows");
}

// -------------------------------------------------------------- the holes

#[test]
fn the_undocumented_holes_in_the_block_still_trap() {
    // $x2 and $xB are undocumented instructions of their own in all five
    // forms — a NEG or a COM by the carry, and a DEC with a carry rule — and
    // neither is implemented. The other two holes, $x1 and $x5, are exact
    // aliases of $x0 and $x4 and do run; `m6809::opcodes::ALIASES` says why,
    // and `tests/aliases.rs` is where they are pinned down. The bytes are the
    // subject here, so they are written as bytes.
    for low in [0x02u8, 0x0B] {
        for high in [0x00u8, 0x40, 0x50, 0x60, 0x70] {
            let opcode = high | low;
            let (mut cpu, mut bus) = load_hex(&[opcode, 0x00, 0x00]);
            assert!(
                cpu.step(&mut bus).is_err(),
                "opcode {opcode:#04X} should trap"
            );
        }
    }
}

#[test]
fn the_undocumented_accumulator_clears_are_not_implemented() {
    // $4E and $5E clear an accumulator on real silicon while leaving C alone,
    // which is a different instruction from CLRA/CLRB at $4F/$5F. Their
    // existence is what shows that CLR clearing C is deliberate.
    for opcode in [0x4Eu8, 0x5E] {
        let (mut cpu, mut bus) = load_hex(&[opcode]);
        assert!(
            cpu.step(&mut bus).is_err(),
            "opcode {opcode:#04X} should trap"
        );
    }
}

// ------------------------------------------------------------------ cycles

#[test]
fn the_block_charges_a_uniform_set_of_cycles() {
    // 6 direct, 2 on either accumulator, 6+ indexed, 7 extended — the same
    // five counts for all eleven operations. MC6809 datasheet.
    for op in MEMORY_FORMS {
        let cases: &[(String, u8)] = &[
            (format!("{op}   <$00"), 6),
            (format!("{op}a"), 2),
            (format!("{op}b"), 2),
            (format!("{op}   ,x"), 6),
            (format!("{op}   $2000"), 7),
        ];
        for (source, cycles) in cases {
            let (mut cpu, mut bus, _) = load_asm(&format!("        org $1000\n        {source}\n"));
            assert_eq!(step(&mut cpu, &mut bus), *cycles, "{source}");
        }
    }
}
