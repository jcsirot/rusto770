//! The 16-bit block: `LDD`/`LDX`/`LDY`/`LDU`/`LDS`, their stores, `ADDD`,
//! `SUBD`, the five compares, and the four `LEA`.
//!
//! The arithmetic itself is checked in `alu`'s unit tests against an
//! independent reference. What is left here is the wiring — which register an
//! opcode reaches, which way round the two bytes go in memory, and the flag
//! rules, which is where this group hides its only real trap: `LEAX` and
//! `LEAY` set Z and nothing else, `LEAS` and `LEAU` set nothing at all.

mod common;

use common::{load_asm, load_hex, run_until, step};
use m6809::{Bus, Ccr};

// ------------------------------------------------------------------- loads

#[test]
fn every_16_bit_load_reaches_its_own_register() {
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldd   #$1234
        ldx   #$2345
        ldy   #$3456
        ldu   #$4567
        lds   #$5678
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.d(), 0x1234);
    assert_eq!(cpu.x, 0x2345);
    assert_eq!(cpu.y, 0x3456);
    assert_eq!(cpu.u, 0x4567);
    assert_eq!(cpu.s, 0x5678);
}

#[test]
fn ldd_splits_the_word_across_a_and_b() {
    // D is not a register the CPU holds: it is A and B read together, so a
    // load of D has to reach both, high byte into A.
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        ldd   #$1234
",
    );
    assert_eq!(step(&mut cpu, &mut bus), 3);
    assert_eq!(cpu.a, 0x12);
    assert_eq!(cpu.b, 0x34);
}

#[test]
fn std_writes_a_then_b() {
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        std   $2000
",
    );
    cpu.a = 0x12;
    cpu.b = 0x34;
    step(&mut cpu, &mut bus);
    assert_eq!(bus.read(0x2000), 0x12, "A goes to the lower address");
    assert_eq!(bus.read(0x2001), 0x34);
}

#[test]
fn a_16_bit_store_is_big_endian_in_memory() {
    // Read the two bytes back one at a time rather than as a word, so this
    // proves the byte order rather than assuming it.
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        ldx   #$ABCD
        stx   $2000
",
    );
    step(&mut cpu, &mut bus);
    step(&mut cpu, &mut bus);
    assert_eq!(bus.read(0x2000), 0xAB, "the high byte sits lower");
    assert_eq!(bus.read(0x2001), 0xCD);
}

#[test]
fn a_16_bit_load_reads_big_endian_from_memory() {
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        ldx   $2000
        org   $2000
        fcb   $AB,$CD
",
    );
    assert_eq!(step(&mut cpu, &mut bus), 6);
    assert_eq!(cpu.x, 0xABCD);
}

#[test]
fn a_16_bit_load_and_store_round_trip_through_memory() {
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldu   #$BEEF
        stu   $2000
        ldy   $2000
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.y, 0xBEEF);
    assert_eq!(cpu.u, 0xBEEF);
}

#[test]
fn a_16_bit_immediate_takes_two_bytes_of_the_stream() {
    // The mistake this catches is reading one byte and leaving PC short, which
    // would then execute the low half of the operand as an opcode.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldx   #$1234
done:
",
    );
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, program.symbol("done").unwrap());
    assert_eq!(cpu.pc, 0x1003);
}

#[test]
fn the_four_addressing_modes_of_a_16_bit_load_agree_on_the_value() {
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldx   #$1234
        stx   $2000
        ldd   $2000
        ldu   ,y
        ldy   <$00
done:
",
    );
    cpu.dp = 0x20;
    cpu.y = 0x2000;
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.d(), 0x1234, "extended");
    assert_eq!(cpu.u, 0x1234, "indexed");
    assert_eq!(cpu.y, 0x1234, "direct, through DP");
}

// ------------------------------------------------------------- load flags

#[test]
fn a_16_bit_load_takes_negative_from_bit_15() {
    // The bit that matters is 15, not 7: $00FF is positive and $8000 is not.
    for (value, negative) in [(0x8000u16, true), (0x7FFF, false), (0x00FF, false)] {
        let (mut cpu, mut bus, _) = load_asm(&format!(
            r"
        org   $1000
        ldx   #${value:04X}
"
        ));
        step(&mut cpu, &mut bus);
        assert_eq!(cpu.cc.negative(), negative, "value {value:#06X}");
    }
}

#[test]
fn a_16_bit_load_takes_zero_from_the_whole_word() {
    // $0100 has a zero low byte and is not zero.
    for (value, zero) in [(0x0000u16, true), (0x0100, false), (0x0001, false)] {
        let (mut cpu, mut bus, _) = load_asm(&format!(
            r"
        org   $1000
        ldd   #${value:04X}
"
        ));
        step(&mut cpu, &mut bus);
        assert_eq!(cpu.cc.zero(), zero, "value {value:#06X}");
    }
}

#[test]
fn a_16_bit_load_always_clears_overflow() {
    for value in [0x0000u16, 0x7FFF, 0x8000, 0xFFFF] {
        let (mut cpu, mut bus, _) = load_asm(&format!(
            r"
        org   $1000
        ldy   #${value:04X}
"
        ));
        cpu.cc.set(Ccr::V);
        step(&mut cpu, &mut bus);
        assert!(!cpu.cc.overflow(), "value {value:#06X}");
    }
}

#[test]
fn a_16_bit_load_leaves_carry_and_half_carry_alone() {
    for value in [0x0000u16, 0xFFFF] {
        let (mut cpu, mut bus, _) = load_asm(&format!(
            r"
        org   $1000
        ldu   #${value:04X}
"
        ));
        cpu.cc.set(Ccr::C | Ccr::H);
        step(&mut cpu, &mut bus);
        assert!(cpu.cc.carry(), "value {value:#06X}");
        assert!(cpu.cc.contains(Ccr::H), "value {value:#06X}");

        let (mut cpu, mut bus, _) = load_asm(&format!(
            r"
        org   $1000
        ldu   #${value:04X}
"
        ));
        cpu.cc.clear(Ccr::C | Ccr::H);
        step(&mut cpu, &mut bus);
        assert!(!cpu.cc.carry(), "value {value:#06X}");
        assert!(!cpu.cc.contains(Ccr::H), "value {value:#06X}");
    }
}

#[test]
fn a_16_bit_store_sets_the_flags_from_the_value_stored() {
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        stx   $2000
",
    );
    cpu.x = 0x8000;
    cpu.cc.set(Ccr::V);
    step(&mut cpu, &mut bus);
    assert!(cpu.cc.negative());
    assert!(!cpu.cc.zero());
    assert!(!cpu.cc.overflow());

    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        sty   $2000
",
    );
    cpu.y = 0x0000;
    step(&mut cpu, &mut bus);
    assert!(cpu.cc.zero());
    assert!(!cpu.cc.negative());
}

// -------------------------------------------------------- ADDD and SUBD

#[test]
fn addd_adds_into_d() {
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldd   #$1000
        addd  #$0234
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.d(), 0x1234);
    assert_eq!(cpu.a, 0x12, "the result reaches A");
    assert_eq!(cpu.b, 0x34, "and B");
    assert!(!cpu.cc.carry());
}

#[test]
fn subd_borrowing_sets_carry() {
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldd   #$0000
        subd  #$0001
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.d(), 0xFFFF);
    assert!(cpu.cc.carry(), "C is the borrow at 16 bits too");
    assert!(cpu.cc.negative());
}

#[test]
fn addd_overflowing_past_32767_sets_v_not_c() {
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldd   #$7FFF
        addd  #$0001
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.d(), 0x8000);
    assert!(cpu.cc.overflow(), "signed overflow");
    assert!(!cpu.cc.carry(), "but no unsigned carry");
    assert!(cpu.cc.negative());
}

#[test]
fn the_carry_out_of_a_16_bit_add_comes_from_bit_15() {
    // $00FF + $0001 carries out of bit 7 into bit 8, which is inside the word
    // and must not reach C.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldd   #$00FF
        addd  #$0001
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.d(), 0x0100);
    assert!(!cpu.cc.carry());
}

#[test]
fn sixteen_bit_arithmetic_leaves_the_half_carry_alone() {
    // H is a four-bit notion: 16-bit arithmetic does not define it, so
    // whatever CC held must survive. Both directions, so a stray `clear`
    // would show.
    for source in [
        "ldd #$0FFF\n addd #$0001",
        "ldd #$0000\n subd #$0001",
        "ldx #$0000\n cmpx #$0001",
    ] {
        let program = format!("        org $1000\n        {source}\n");

        let (mut cpu, mut bus, _) = load_asm(&program);
        cpu.cc.set(Ccr::H);
        step(&mut cpu, &mut bus);
        step(&mut cpu, &mut bus);
        assert!(cpu.cc.contains(Ccr::H), "{source}");

        let (mut cpu, mut bus, _) = load_asm(&program);
        cpu.cc.clear(Ccr::H);
        step(&mut cpu, &mut bus);
        step(&mut cpu, &mut bus);
        assert!(!cpu.cc.contains(Ccr::H), "{source}");
    }
}

// ------------------------------------------------------------- the compares

#[test]
fn every_compare_reads_its_own_register_and_writes_none() {
    // Each register holds a different value, so a compare reading the wrong
    // one cannot accidentally agree.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        cmpd  #$1111
        cmpx  #$2222
        cmpy  #$3333
        cmpu  #$4444
        cmps  #$5555
done:
",
    );
    cpu.set_d(0x1111);
    cpu.x = 0x2222;
    cpu.y = 0x3333;
    cpu.u = 0x4444;
    cpu.s = 0x5555;

    for _ in 0..5 {
        step(&mut cpu, &mut bus);
        assert!(
            cpu.cc.zero(),
            "compare at {:#06X} found a difference",
            cpu.pc
        );
        assert!(!cpu.cc.carry());
    }
    assert_eq!(cpu.pc, program.symbol("done").unwrap());

    // Nothing was written back.
    assert_eq!(cpu.d(), 0x1111);
    assert_eq!(cpu.x, 0x2222);
    assert_eq!(cpu.y, 0x3333);
    assert_eq!(cpu.u, 0x4444);
    assert_eq!(cpu.s, 0x5555);
}

#[test]
fn a_16_bit_compare_orders_words_not_bytes() {
    // $0200 is above $01FF, though its low byte is below. A compare that only
    // looked at the high or low half would get one of these wrong.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldx   #$0200
        cmpx  #$01FF
        bhi   higher
        ldd   #$0000
        bra   done
higher: ldd  #$FFFF
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.d(), 0xFFFF, "$0200 must compare above $01FF");
}

#[test]
fn a_16_bit_compare_drives_the_signed_branches() {
    // $FFFF is −1: below $0001 signed, above it unsigned. The pair pins both
    // the flags and the way the branch reads them.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldx   #$FFFF
        cmpx  #$0001
        blt   signed_below
        ldd   #$0000
        bra   done
signed_below:
        bhi   also_unsigned_above
        ldd   #$0001
        bra   done
also_unsigned_above:
        ldd   #$FFFF
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.d(), 0xFFFF, "-1 is signed-below and unsigned-above 1");
}

// -------------------------------------------------------------------- LEA

#[test]
fn lea_stores_the_address_instead_of_loading_from_it() {
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        leax  4,y
done:
        org   $2004
        fcb   $99
",
    );
    cpu.y = 0x2000;
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.x, 0x2004, "the address, not the $99 that lives there");
}

#[test]
fn leax_and_leay_set_zero_and_nothing_else() {
    // Z from the computed address; N, V and C exactly as they were.
    for mnemonic in ["leax", "leay"] {
        for (offset, zero) in [(0i32, true), (1, false)] {
            let (mut cpu, mut bus, _) = load_asm(&format!(
                r"
        org   $1000
        {mnemonic} {offset},x
"
            ));
            cpu.x = 0;
            cpu.y = 0;
            cpu.cc.set(Ccr::N | Ccr::V | Ccr::C);
            step(&mut cpu, &mut bus);
            assert_eq!(cpu.cc.zero(), zero, "{mnemonic} {offset},x");
            assert!(cpu.cc.negative(), "{mnemonic} must not touch N");
            assert!(cpu.cc.overflow(), "{mnemonic} must not touch V");
            assert!(cpu.cc.carry(), "{mnemonic} must not touch C");
        }
    }
}

#[test]
fn leas_and_leau_set_no_flag_at_all() {
    // LEAS exists to move the stack pointer between a comparison and the
    // branch that reads it. If it disturbed Z, that idiom would break.
    for mnemonic in ["leas", "leau"] {
        for offset in [0i32, 1] {
            for preset in [0u8, Ccr::N | Ccr::Z | Ccr::V | Ccr::C] {
                let (mut cpu, mut bus, _) = load_asm(&format!(
                    r"
        org   $1000
        {mnemonic} {offset},x
"
                ));
                cpu.x = 0;
                cpu.cc = Ccr(preset);
                step(&mut cpu, &mut bus);
                assert_eq!(
                    cpu.cc,
                    Ccr(preset),
                    "{mnemonic} {offset},x changed CC from {preset:#04X}"
                );
            }
        }
    }
}

#[test]
fn lds_sets_flags_where_leas_sets_none() {
    // The pair is the point: same destination register, same resulting value,
    // opposite flag behaviour. `LDS` is an ordinary load; `LEAS` is not.
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        lds   #$0000
",
    );
    cpu.cc.clear(Ccr::Z);
    cpu.cc.set(Ccr::V);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.s, 0);
    assert!(cpu.cc.zero(), "LDS is a load and sets Z");
    assert!(!cpu.cc.overflow(), "and clears V");

    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        leas  ,x
",
    );
    cpu.x = 0;
    cpu.cc.clear(Ccr::Z);
    cpu.cc.set(Ccr::V);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.s, 0, "same value in the same register");
    assert!(!cpu.cc.zero(), "but LEAS sets no flag");
    assert!(cpu.cc.overflow());
}

#[test]
fn lea_follows_an_indirect_postbyte_through_the_pointer() {
    // `LEAX [,X]` loads the address *found* at X, not X itself: evaluation
    // already performs the indirection, and LEA takes what comes out of it.
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        leax  [,x]
        org   $2000
        fdb   $3456
",
    );
    cpu.x = 0x2000;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.x, 0x3456);
}

#[test]
fn leax_post_increment_leaves_x_where_it_started() {
    // `LEAX ,X+` evaluates to the old X, bumps X by one as a side effect, then
    // assigns the evaluated address back into X — so X does not move. That is
    // what the hardware does; it is not an ordering accident to be tidied up.
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        leax  ,x+
",
    );
    cpu.x = 0x2000;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.x, 0x2000);

    // The side effect is real, though: point it at another register and it
    // shows. `LEAX ,Y+` leaves X at the old Y and Y one further on.
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        leax  ,y+
",
    );
    cpu.y = 0x2000;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.x, 0x2000);
    assert_eq!(cpu.y, 0x2001);
}

#[test]
fn leax_drives_a_countdown_loop_to_zero() {
    // `LEAX -1,X` then `BNE` is the idiomatic counting loop on this CPU, and
    // it works only because LEAX sets Z. Ten times round, B counting.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldx   #10
loop:   addb  #1
        leax  -1,x
        bne   loop
done:
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    assert_eq!(cpu.b, 10, "the loop ran exactly ten times");
    assert_eq!(cpu.x, 0);
}

#[test]
fn a_pointer_walk_uses_leax_to_advance() {
    // What the group buys the tests that come after it: a loop that moves a
    // real pointer instead of faking the advance with a dummy load.
    let (mut cpu, mut bus, program) = load_asm(
        r"
        org   $1000
        ldx   #source
        ldy   #dest
copy:   lda   ,x
        sta   ,y
        leax  1,x
        leay  1,y
        cmpx  #dest
        bne   copy
done:
        org   $2000
source: fcb   $11,$22,$33,$44
dest:   rmb   4
",
    );
    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());
    let dest = program.symbol("dest").unwrap();
    assert_eq!(
        common::read_bytes(&mut bus, dest, 4),
        vec![0x11, 0x22, 0x33, 0x44]
    );
}

// ------------------------------------------------------------------ cycles

#[test]
fn a_16_bit_instruction_charges_the_cycles_its_table_row_promises() {
    // A spot check at the instruction level: the table is verified on its own
    // in `opcodes`, this confirms the dispatcher actually spends what it says.
    // MC6809 datasheet, 16-bit block.
    let cases: &[(&str, u8)] = &[
        ("ldx   #$1234", 3),
        ("ldx   <$00", 5),
        ("ldx   $2000", 6),
        ("ldy   #$1234", 4), // one more than LDX: the $10 prefix fetch
        ("ldy   <$00", 6),
        ("ldy   $2000", 7),
        ("std   <$00", 5),
        ("std   $2000", 6),
        ("sts   $2000", 7),
        ("addd  #$0001", 4),
        ("subd  <$00", 6),
        ("subd  $2000", 7),
        ("cmpx  #$0001", 4),
        ("cmpd  #$0001", 5),
        ("cmpu  #$0001", 5),
        ("cmps  $2000", 8),
        ("leax  ,x", 4),      // no postbyte cost at all
        ("leay  1,x", 5),     // plus one for a 5-bit offset
        ("leas  [,x++]", 10), // plus three for ,R++ and three for indirection
    ];
    for (source, cycles) in cases {
        let (mut cpu, mut bus, _) = load_asm(&format!("        org $1000\n        {source}\n"));
        assert_eq!(step(&mut cpu, &mut bus), *cycles, "{source}");
    }
}

#[test]
fn an_indexed_16_bit_instruction_adds_the_postbyte_cycles() {
    // LDD [$1000,X] — base 5, plus 7 for a 16-bit indirect offset.
    let (mut cpu, mut bus, _) = load_asm(
        r"
        org   $1000
        ldd   [$1000,x]
",
    );
    cpu.x = 0x2000;
    bus.load(0x3000, &[0x40, 0x00]);
    bus.load(0x4000, &[0xAB, 0xCD]);
    assert_eq!(step(&mut cpu, &mut bus), 12);
    assert_eq!(cpu.d(), 0xABCD);
}

// ------------------------------------------------ the holes in the opcode map

#[test]
fn a_16_bit_store_has_no_immediate_form() {
    // $8F and $CF would be "STX immediate" and "STU immediate" if the regular
    // pattern held, and $10 $8F / $10 $CF likewise for STY and STS. They do
    // not exist, so the bytes must trap rather than write somewhere.
    for program in [
        &[0x8Fu8, 0x12, 0x34][..],
        &[0xCF, 0x12, 0x34][..],
        &[0x10, 0x8F, 0x12, 0x34][..],
        &[0x10, 0xCF, 0x12, 0x34][..],
    ] {
        let (mut cpu, mut bus) = load_hex(program);
        assert!(
            cpu.step(&mut bus).is_err(),
            "program {program:02X?} should trap"
        );
    }
}

// ----------------------- a store whose postbyte modifies the register stored

/// `STX ,X++` and its kin: which `X` reaches memory?
///
/// The address was never in question — post-increment addresses from before
/// the bump — but the datum was, and neither the datasheet nor the
/// undocumented-behaviour notes say. The MAME-harvested corpus settled it
/// across eleven cases covering all four auto-modifying forms in both direct
/// and indirect postbytes: **the value written is the one from after the
/// modification**. See `corpus/DISAGREEMENTS.md`.
///
/// The corpus is a net, not an explanation, so the rule is written out here
/// with its four forms and their arithmetic visible.
#[test]
fn a_16_bit_store_writes_the_register_from_after_its_postbyte_modified_it() {
    // (program, X before, address written, value expected there)
    let cases: [(&[u8], u16, u16, u16); 4] = [
        (&[0xAF, 0x80], 0x2000, 0x2000, 0x2001), // STX ,X+   X becomes $2001
        (&[0xAF, 0x81], 0x2000, 0x2000, 0x2002), // STX ,X++  X becomes $2002
        (&[0xAF, 0x82], 0x2000, 0x1FFF, 0x1FFF), // STX ,-X   X becomes $1FFF
        (&[0xAF, 0x83], 0x2000, 0x1FFE, 0x1FFE), // STX ,--X  X becomes $1FFE
    ];
    for (program, x, addr, expected) in cases {
        let (mut cpu, mut bus) = load_hex(program);
        cpu.x = x;
        step(&mut cpu, &mut bus);
        assert_eq!(
            bus.read_u16(addr),
            expected,
            "program {program:02X?} wrote the wrong X"
        );
        assert_eq!(cpu.x, expected, "program {program:02X?} left X wrong");
    }
}

/// `STS ,S+` is the one the corpus cannot reach.
///
/// The generator never uses `S` as an index base, because `S` is the one
/// register an interrupt frame cannot choose — it is whatever the frame layout
/// leaves. So the rule above is unobserved for `STS`, and this is the test
/// that covers it instead.
#[test]
fn the_rule_holds_for_sts_which_the_corpus_cannot_reach() {
    // STS ,S+ is $10 $EF with postbyte $E0: bit 7 set for a non-offset mode,
    // bits 6-5 = 11 for S, and mode $0 for post-increment by one.
    let (mut cpu, mut bus) = load_hex(&[0x10, 0xEF, 0xE0]);
    cpu.s = 0x3000;
    step(&mut cpu, &mut bus);
    assert_eq!(bus.read_u16(0x3000), 0x3001);
    assert_eq!(cpu.s, 0x3001);
}

/// The rule is about a register modified *by its own postbyte*, and nothing
/// wider. `D` is not an index register, and a store through some other
/// register's postbyte has nothing to modify.
#[test]
fn a_store_through_another_register_is_untouched_by_the_rule() {
    // STD ,X++ -- X moves, D does not, so the stored word is D as it was.
    let (mut cpu, mut bus) = load_hex(&[0xED, 0x81]);
    cpu.x = 0x2000;
    cpu.set_d(0xBEEF);
    step(&mut cpu, &mut bus);
    assert_eq!(bus.read_u16(0x2000), 0xBEEF);
    assert_eq!(cpu.x, 0x2002);

    // STX ,Y++ -- Y moves, X does not.
    let (mut cpu, mut bus) = load_hex(&[0xAF, 0xA1]);
    cpu.x = 0xCAFE;
    cpu.y = 0x2000;
    step(&mut cpu, &mut bus);
    assert_eq!(bus.read_u16(0x2000), 0xCAFE);
    assert_eq!(cpu.y, 0x2002);
}

/// N and Z describe the data stored, so they follow the modified value too.
///
/// The corpus cannot see this: every address it uses is `$70xx`, which is
/// non-zero and positive whichever value is written, so the flags agree under
/// both readings. It takes a hand-built case to separate them.
#[test]
fn the_flags_of_such_a_store_describe_the_value_that_reached_memory() {
    // STX ,--X with X = $0002 stores $0000: Z set, N clear.
    let (mut cpu, mut bus) = load_hex(&[0xAF, 0x83]);
    cpu.x = 0x0002;
    step(&mut cpu, &mut bus);
    assert_eq!(bus.read_u16(0x0000), 0x0000);
    assert!(cpu.cc.zero(), "the stored word is zero, so Z must be set");
    assert!(!cpu.cc.negative());

    // STX ,X+ with X = $7FFF stores $8000: N set, Z clear -- and the value
    // from before the bump would have set neither.
    let (mut cpu, mut bus) = load_hex(&[0xAF, 0x80]);
    cpu.x = 0x7FFF;
    step(&mut cpu, &mut bus);
    assert_eq!(bus.read_u16(0x7FFF), 0x8000);
    assert!(
        cpu.cc.negative(),
        "the stored word is negative, so N must be set"
    );
    assert!(!cpu.cc.zero());
}
