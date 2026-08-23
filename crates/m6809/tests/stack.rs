//! The stack, subroutines, and the interrupt-shaped instructions.
//!
//! The trap this file exists to avoid: a push and a pull that are *both* wrong
//! in the same way round-trip perfectly. `PSHS`/`PULS` share a register order,
//! and so do the interrupt sequence and `RTI`. A symmetric mistake is
//! invisible to every round-trip test in here.
//!
//! `the_stack_layout_matches_the_datasheet` is the one that would catch it: it
//! puts a distinguishable value in every register and reads the raw bytes back
//! off the stack. If only one test in this file survives, it should be that
//! one.

mod common;

use asm6809::Assembled;
use common::{load_asm, load_hex, read_bytes, run_until, step};
use m6809::{Bus, Ccr, Cpu, CpuState, FlatBus, vectors};

/// `load_hex` plus the two stack pointers every test in this file assumes.
///
/// The shared helpers leave both at zero on purpose — see `common` — so this
/// is where the S and U stacks of `$4000` and `$5000` come from.
fn setup(program: &[u8]) -> (Cpu, FlatBus) {
    let (mut cpu, bus) = load_hex(program);
    cpu.s = 0x4000;
    cpu.u = 0x5000;
    (cpu, bus)
}

/// The same, for a program written in assembly.
fn setup_asm(source: &str) -> (Cpu, FlatBus, Assembled) {
    let (mut cpu, bus, program) = load_asm(source);
    cpu.s = 0x4000;
    cpu.u = 0x5000;
    (cpu, bus, program)
}

/// Every register holding a value that can be told apart from every other.
fn fill_registers(cpu: &mut Cpu) {
    cpu.a = 0x99;
    cpu.b = 0x88;
    cpu.dp = 0x77;
    cpu.x = 0x5566;
    cpu.y = 0x3344;
    cpu.u = 0x1122;
    cpu.cc = Ccr(0xAB);
}

// ============================================================== the layout

/// The test that no round-trip can replace.
#[test]
fn the_stack_layout_matches_the_datasheet() {
    // PSHS #$FF at $1000, so the stacked PC is $1002.
    let (mut cpu, mut bus) = setup(&[0x34, 0xFF]);
    fill_registers(&mut cpu);

    assert_eq!(step(&mut cpu, &mut bus), 17, "5 base cycles plus 12 bytes");
    assert_eq!(cpu.s, 0x3FF4, "twelve bytes below $4000");

    // Read upwards from the new stack pointer. Low address first, which is
    // the order PULS will read them back in: CC, A, B, DP, X, Y, U, PC.
    assert_eq!(
        read_bytes(&mut bus, 0x3FF4, 12),
        vec![
            0xAB, // CC
            0x99, // A
            0x88, // B
            0x77, // DP
            0x55, 0x66, // X, big-endian
            0x33, 0x44, // Y
            0x11, 0x22, // U — the *other* stack, not S
            0x10, 0x02, // PC, pointing after the PSHS
        ]
    );
}

#[test]
fn each_push_stacks_the_other_pointer_never_itself() {
    // PSHS #$40 stacks U.
    let (mut cpu, mut bus) = setup(&[0x34, 0x40]);
    cpu.u = 0x1122;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.s, 0x3FFE);
    assert_eq!(read_bytes(&mut bus, 0x3FFE, 2), vec![0x11, 0x22]);

    // PSHU #$40 stacks S.
    let (mut cpu, mut bus) = setup(&[0x36, 0x40]);
    cpu.s = 0x1122;
    cpu.u = 0x5000;
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.u, 0x4FFE);
    assert_eq!(read_bytes(&mut bus, 0x4FFE, 2), vec![0x11, 0x22]);
}

// ========================================================== round trips

/// Push then pull with the same mask, for all 256 masks.
#[test]
fn every_mask_round_trips_through_the_s_stack() {
    for mask in 0x00u8..=0xFF {
        // $1000: PSHS #mask   $1002: PULS #mask
        let (mut cpu, mut bus) = setup(&[0x34, mask, 0x35, mask]);
        fill_registers(&mut cpu);
        let before = cpu;

        step(&mut cpu, &mut bus);
        step(&mut cpu, &mut bus);

        assert_eq!(cpu.a, before.a, "A, mask {mask:#04X}");
        assert_eq!(cpu.b, before.b, "B, mask {mask:#04X}");
        assert_eq!(cpu.dp, before.dp, "DP, mask {mask:#04X}");
        assert_eq!(cpu.x, before.x, "X, mask {mask:#04X}");
        assert_eq!(cpu.y, before.y, "Y, mask {mask:#04X}");
        assert_eq!(cpu.u, before.u, "U, mask {mask:#04X}");
        assert_eq!(cpu.cc, before.cc, "CC, mask {mask:#04X}");
        assert_eq!(cpu.s, before.s, "S, mask {mask:#04X}");

        // If PC was in the set, PULS restored the address stacked by PSHS,
        // which is the byte after it. Otherwise execution simply carried on.
        let expected_pc = if mask & 0x80 != 0 { 0x1002 } else { 0x1004 };
        assert_eq!(cpu.pc, expected_pc, "PC, mask {mask:#04X}");
    }
}

#[test]
fn the_user_stack_round_trips_the_same_way() {
    for mask in [0x00u8, 0x01, 0x06, 0x3F, 0x7F, 0xFF] {
        // $1000: PSHU #mask   $1002: PULU #mask
        let (mut cpu, mut bus) = setup(&[0x36, mask, 0x37, mask]);
        fill_registers(&mut cpu);
        cpu.u = 0x5000; // fill_registers uses U as data; give it back a stack
        let before = cpu;

        step(&mut cpu, &mut bus);
        step(&mut cpu, &mut bus);

        assert_eq!(cpu.a, before.a, "A, mask {mask:#04X}");
        assert_eq!(cpu.x, before.x, "X, mask {mask:#04X}");
        assert_eq!(cpu.s, before.s, "S, mask {mask:#04X}");
        assert_eq!(cpu.u, before.u, "U, mask {mask:#04X}");
    }
}

// =========================================================== stack pointer

/// How many bytes a mask moves, re-derived from what each bit names rather
/// than from the implementation's own counter.
fn expected_bytes(mask: u8) -> u16 {
    let set = |bit: u8| u16::from(mask & bit != 0);
    // CC, A, B, DP are one byte each; X, Y, the other stack and PC are two.
    set(0x01)
        + set(0x02)
        + set(0x04)
        + set(0x08)
        + 2 * (set(0x10) + set(0x20) + set(0x40) + set(0x80))
}

#[test]
fn the_stack_pointer_moves_by_exactly_the_bytes_transferred() {
    for mask in 0x00u8..=0xFF {
        let (mut cpu, mut bus) = setup(&[0x34, mask]);
        fill_registers(&mut cpu);
        step(&mut cpu, &mut bus);
        assert_eq!(
            cpu.s,
            0x4000u16.wrapping_sub(expected_bytes(mask)),
            "mask {mask:#04X}"
        );
    }
}

#[test]
fn a_push_costs_five_cycles_plus_one_per_byte() {
    for mask in 0x00u8..=0xFF {
        let (mut cpu, mut bus) = setup(&[0x34, mask]);
        fill_registers(&mut cpu);
        let cycles = u16::from(step(&mut cpu, &mut bus));
        assert_eq!(cycles, 5 + expected_bytes(mask), "mask {mask:#04X}");
    }
}

#[test]
fn an_empty_mask_still_costs_the_base_five() {
    let (mut cpu, mut bus) = setup(&[0x34, 0x00]);
    assert_eq!(step(&mut cpu, &mut bus), 5);
    assert_eq!(cpu.s, 0x4000, "nothing moved");
}

// ============================================================ subroutines

#[test]
fn jsr_stacks_the_return_address_and_rts_takes_it_back() {
    for (program, cycles, ret) in [
        (&[0xBDu8, 0x20, 0x00][..], 8u8, 0x1003u16), // JSR extended
        (&[0x9D, 0x34][..], 7, 0x1002),              // JSR direct
        (&[0xAD, 0x9F, 0x30, 0x00][..], 12, 0x1004), // JSR [$3000]
    ] {
        let (mut cpu, mut bus) = setup(program);
        cpu.dp = 0x20;
        bus.load(0x2000, &[0x39]); // RTS at the target
        bus.load(0x2034, &[0x39]);
        bus.load(0x3000, &[0x20, 0x00]); // the indirect vector
        bus.load(0x1234, &[0x39]);

        assert_eq!(step(&mut cpu, &mut bus), cycles, "program {program:02X?}");
        assert_eq!(cpu.s, 0x3FFE, "two bytes of return address");
        assert_eq!(read_bytes(&mut bus, 0x3FFE, 2), ret.to_be_bytes().to_vec());

        assert_eq!(step(&mut cpu, &mut bus), 5, "RTS");
        assert_eq!(cpu.pc, ret);
        assert_eq!(cpu.s, 0x4000, "the stack is balanced again");
    }
}

#[test]
fn bsr_and_lbsr_stack_the_same_way_a_jsr_does() {
    // BSR: one signed byte of displacement, so the subroutine has to be near.
    let (mut cpu, mut bus, program) = setup_asm(
        r"
        org   $1000
        bsr   sub
back:   nop

sub:    rts
",
    );
    let back = program.symbol("back").unwrap();
    assert_eq!(step(&mut cpu, &mut bus), 7);
    assert_eq!(cpu.pc, program.symbol("sub").unwrap());
    assert_eq!(read_bytes(&mut bus, 0x3FFE, 2), back.to_be_bytes().to_vec());
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, back);

    // LBSR reaches further and costs more: a whole page away, and 9 cycles.
    let (mut cpu, mut bus, program) = setup_asm(
        r"
        org   $1000
        lbsr  sub
back:   nop

        org   $2000
sub:    rts
",
    );
    let back = program.symbol("back").unwrap();
    assert_eq!(step(&mut cpu, &mut bus), 9);
    assert_eq!(cpu.pc, program.symbol("sub").unwrap());
    assert_eq!(read_bytes(&mut bus, 0x3FFE, 2), back.to_be_bytes().to_vec());
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, back);
}

#[test]
fn calls_nest_and_unwind_in_order() {
    let (mut cpu, mut bus, program) = setup_asm(
        r"
        org   $1000
        bsr   outer
back:   nop

outer:  bsr   inner
unwind: rts

inner:  rts
",
    );

    step(&mut cpu, &mut bus); // outer call
    assert_eq!(cpu.pc, program.symbol("outer").unwrap());
    assert_eq!(cpu.s, 0x3FFE);

    step(&mut cpu, &mut bus); // inner call
    assert_eq!(cpu.pc, program.symbol("inner").unwrap());
    assert_eq!(cpu.s, 0x3FFC, "two frames deep");

    step(&mut cpu, &mut bus); // inner return
    assert_eq!(cpu.pc, program.symbol("unwind").unwrap());
    assert_eq!(cpu.s, 0x3FFE);

    step(&mut cpu, &mut bus); // outer return
    assert_eq!(cpu.pc, program.symbol("back").unwrap());
    assert_eq!(cpu.s, 0x4000);
}

#[test]
fn jmp_moves_pc_without_touching_the_stack() {
    for (program, cycles, target) in [
        (&[0x7Eu8, 0x20, 0x00][..], 4u8, 0x2000u16), // extended
        (&[0x0E, 0x34][..], 3, 0x1234),              // direct, DP = $12
        (&[0x6E, 0x84][..], 3, 0x2000),              // indexed ,X
    ] {
        let (mut cpu, mut bus) = setup(program);
        cpu.dp = 0x12;
        cpu.x = 0x2000;
        assert_eq!(step(&mut cpu, &mut bus), cycles, "program {program:02X?}");
        assert_eq!(cpu.pc, target, "program {program:02X?}");
        assert_eq!(cpu.s, 0x4000, "JMP is not a call");
    }
}

/// A subroutine that saves and restores what it clobbers — the reason `PSHS`
/// exists.
#[test]
fn a_subroutine_preserves_the_registers_it_saved() {
    let (mut cpu, mut bus, program) = setup_asm(
        r"
        org   $1000
        lda   #$42
        ldb   #$99
        bsr   sub
back:   nop

sub:    pshs  a,b
        lda   #$00
        ldb   #$00
        puls  a,b
        rts
",
    );
    let back = program.symbol("back").unwrap();

    run_until(&mut cpu, &mut bus, back);

    assert_eq!(cpu.pc, back, "the subroutine returned");
    assert_eq!(cpu.a, 0x42, "A survived");
    assert_eq!(cpu.b, 0x99, "B survived");
    assert_eq!(cpu.s, 0x4000, "and the stack is balanced");
}

// ===================================================== software interrupts

#[test]
fn swi_stacks_everything_then_masks_and_vectors() {
    let (mut cpu, mut bus) = setup(&[0x3F]);
    fill_registers(&mut cpu);
    cpu.cc = Ccr(0x00); // no masks, E clear
    bus.load(vectors::SWI, &[0xE0, 0x00]);

    assert_eq!(step(&mut cpu, &mut bus), 19);
    assert_eq!(cpu.pc, 0xE000, "vectored through $FFFA");
    assert_eq!(cpu.s, 0x3FF4, "the whole machine state is stacked");
    assert_eq!(cpu.cc.bits(), 0xD0, "E, F and I are now set");

    // The subtle part: the *stacked* CC has E set — so RTI knows the full
    // state is there — but not F and I, which are what the handler must
    // return to.
    assert_eq!(
        bus.read(0x3FF4),
        0x80,
        "the stacked CC records E but not the new masks"
    );
}

#[test]
fn swi2_and_swi3_stack_everything_but_mask_nothing() {
    for (program, vector, target, page) in [
        (&[0x10u8, 0x3F][..], vectors::SWI2, 0xE100u16, "page 2"),
        (&[0x11, 0x3F][..], vectors::SWI3, 0xE200, "page 3"),
    ] {
        let (mut cpu, mut bus) = setup(program);
        fill_registers(&mut cpu);
        cpu.cc = Ccr(0x00);
        bus.load(vector, &target.to_be_bytes());

        assert_eq!(step(&mut cpu, &mut bus), 20, "{page}");
        assert_eq!(cpu.pc, target, "{page}");
        assert_eq!(cpu.s, 0x3FF4, "{page}: the full state is stacked");
        assert_eq!(
            cpu.cc.bits(),
            0x80,
            "{page}: E is set but F and I are untouched — these are callable \
             from inside a handler"
        );
    }
}

#[test]
fn rti_after_swi_restores_the_machine_exactly() {
    // Two locations and a vector: the caller, the handler, and the `$FFFA`
    // word that connects them.
    let (mut cpu, mut bus, program) = setup_asm(
        r"
        org   $1000
        swi
back:   nop

        org   $E000
handler:
        rti

        org   $FFFA
        fdb   handler
",
    );
    fill_registers(&mut cpu);
    cpu.cc = Ccr(0x00);

    let before = cpu;
    step(&mut cpu, &mut bus); // SWI
    assert_eq!(step(&mut cpu, &mut bus), 15, "RTI with the full state");

    assert_eq!(cpu.a, before.a);
    assert_eq!(cpu.b, before.b);
    assert_eq!(cpu.dp, before.dp);
    assert_eq!(cpu.x, before.x);
    assert_eq!(cpu.y, before.y);
    assert_eq!(cpu.u, before.u);
    assert_eq!(cpu.s, before.s, "the stack is balanced");
    assert_eq!(
        cpu.pc,
        program.symbol("back").unwrap(),
        "back to the instruction after the SWI"
    );
    // Not quite `before.cc`: E stays set, because that is what was stacked.
    assert_eq!(cpu.cc.bits(), 0x80);
}

#[test]
fn rti_reads_e_to_decide_how_much_to_pull() {
    // A stack laid out by hand the way a FIRQ leaves it: CC with E clear,
    // then PC. Nothing else.
    let (mut cpu, mut bus) = setup(&[0x3B]);
    cpu.s = 0x3FFD;
    cpu.a = 0x42;
    bus.load(0x3FFD, &[0x00, 0x12, 0x34]);

    assert_eq!(step(&mut cpu, &mut bus), 6, "the short form");
    assert_eq!(cpu.pc, 0x1234);
    assert_eq!(cpu.s, 0x4000, "three bytes pulled, no more");
    assert_eq!(cpu.a, 0x42, "A was never on this stack and must not move");
}

#[test]
fn a_hand_built_full_frame_unwinds_into_the_right_registers() {
    // The layout from `the_stack_layout_matches_the_datasheet`, read back the
    // other way. If push and pull disagreed on the order, this would land the
    // values in the wrong registers.
    let (mut cpu, mut bus) = setup(&[0x3B]);
    cpu.s = 0x3FF4;
    bus.load(
        0x3FF4,
        &[
            0x80, // CC, E set
            0x99, // A
            0x88, // B
            0x77, // DP
            0x55, 0x66, // X
            0x33, 0x44, // Y
            0x11, 0x22, // U
            0x12, 0x34, // PC
        ],
    );

    step(&mut cpu, &mut bus);

    assert_eq!(cpu.cc.bits(), 0x80);
    assert_eq!(cpu.a, 0x99);
    assert_eq!(cpu.b, 0x88);
    assert_eq!(cpu.dp, 0x77);
    assert_eq!(cpu.x, 0x5566);
    assert_eq!(cpu.y, 0x3344);
    assert_eq!(cpu.u, 0x1122);
    assert_eq!(cpu.pc, 0x1234);
    assert_eq!(cpu.s, 0x4000);
}

// ============================================================ CWAI and SYNC

#[test]
fn cwai_clears_the_masks_stacks_everything_and_stops() {
    // CWAI #$EF clears bit 4, the IRQ mask, and keeps the rest.
    let (mut cpu, mut bus) = setup(&[0x3C, 0xEF]);
    fill_registers(&mut cpu);
    cpu.cc = Ccr(Ccr::F | Ccr::I);

    assert_eq!(step(&mut cpu, &mut bus), 20);
    assert_eq!(cpu.cc.bits(), 0xC0, "I cleared by the mask, then E set");
    assert_eq!(cpu.s, 0x3FF4, "the full state is already stacked");
    assert_eq!(bus.read(0x3FF4), 0xC0, "and the stacked CC agrees");
    assert_eq!(cpu.state, CpuState::Waiting);
}

#[test]
fn sync_stops_without_stacking_anything() {
    let (mut cpu, mut bus) = setup(&[0x13]);
    // Datasheet Table 8 gives SYNC as ≥4: the four are the floor, and the
    // waiting itself is charged a cycle per step on top of them.
    assert_eq!(step(&mut cpu, &mut bus), 4);
    assert_eq!(cpu.pc, 0x1001);
    assert_eq!(cpu.s, 0x4000, "SYNC stacks nothing — unlike CWAI");
    assert_eq!(cpu.state, CpuState::Synced);
}

#[test]
fn a_stopped_cpu_stays_stopped_while_no_line_is_asserted() {
    // This used to pin the placeholder behaviour of a CPU nothing could ever
    // wake. The lines exist now, and what it pins is the rule they left
    // standing: a `FlatBus` asserts nothing, so neither state can be woken,
    // and a stopped CPU is still clocked at one cycle per step.
    //
    // What wakes them is `tests/interrupts.rs`.
    for program in [&[0x3Cu8, 0xEF][..], &[0x13][..]] {
        let (mut cpu, mut bus) = setup(program);
        step(&mut cpu, &mut bus);
        let stopped_at = cpu.pc;
        let state = cpu.state;

        for _ in 0..10 {
            assert_eq!(step(&mut cpu, &mut bus), 1, "an idle cycle");
        }
        assert_eq!(cpu.pc, stopped_at, "no fetching while stopped");
        assert_eq!(cpu.state, state);
    }
}

#[test]
fn reset_wakes_a_stopped_cpu() {
    let (mut cpu, mut bus) = setup(&[0x13]);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.state, CpuState::Synced);

    bus.load(vectors::RESET, &[0x80, 0x00]);
    cpu.reset(&mut bus);
    assert_eq!(cpu.state, CpuState::Running);
    assert_eq!(cpu.pc, 0x8000);
}
