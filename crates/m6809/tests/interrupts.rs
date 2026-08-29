//! The three hardware interrupt lines: recognition, priority, masking, the
//! three sequences, and the two ways a stopped CPU wakes up.
//!
//! Two things here are worth more than the rest.
//!
//! `an_irq_the_handler_never_acknowledges_fires_again_immediately` is the real
//! behaviour of the machine, and the reason `Bus::read` takes `&mut self`: a
//! level-triggered line stays asserted until the peripheral is *read*, and a
//! handler that forgets to read it re-enters for ever. Every TO7/70 interrupt
//! handler has that shape.
//!
//! The three `..._stacks_the_frame_the_datasheet_describes` tests read the raw
//! bytes off the stack rather than round-tripping through `RTI`, for the
//! reason `stack.rs` documents at length: the sequence and `RTI` walk the same
//! register order in opposite directions, so a mistake made in both cancels
//! out perfectly. `FIRQ` is what finally closes that hole — until now nothing
//! in the emulator produced an E-clear frame except a hand-built stack.

mod common;

use asm6809::Assembled;
use common::{TracingBus, load_asm_tracing, read_bytes, run_until, step};
use m6809::{Bus, Ccr, Cpu, CpuState, Step, StepKind, vectors};

/// Where the stack starts, loaded by an `LDS` so that `NMI` is armed.
const STACK: u16 = 0x4000;

/// The address a handler reads to acknowledge its interrupt. On a TO7/70 this
/// would be a PIA data register; here it is any address the test bus watches.
const ACK: u16 = 0xE7C0;

/// A CC with both masks clear and a few flags set, so that a stacked copy of
/// it can be told apart from anything the CPU might have computed.
const LIVE_CC: Ccr = Ccr(Ccr::H | Ccr::N | Ccr::C);

/// Assembles `source`, then runs it up to its `ready` label.
///
/// Every program here starts with the `LDS` that arms `NMI` and marks the
/// instruction after it `ready`, so on return the CPU is armed, has a stack,
/// and is about to execute a known instruction.
fn boot(source: &str) -> (Cpu, TracingBus, Assembled) {
    let (mut cpu, mut bus, program) = load_asm_tracing(source);
    let ready = program.symbol("ready").expect("programs here mark `ready`");
    run_until(&mut cpu, &mut bus, ready);
    (cpu, bus, program)
}

/// Every register holding a value that can be told apart from every other, so
/// that a byte read off the stack names itself.
fn fill_registers(cpu: &mut Cpu) {
    cpu.a = 0x99;
    cpu.b = 0x88;
    cpu.x = 0x1234;
    cpu.y = 0x5678;
    cpu.u = 0x9ABC;
    cpu.dp = 0x77;
    cpu.cc = LIVE_CC;
}

/// A program that spins at `ready` with one handler per vector, each of which
/// only marks its own arrival and returns.
const SPIN: &str = r"
        org   $1000
        lds   #$4000
ready:  bra   ready

nmih:   inc   $2000         ; one counter per vector: a register would not
        rti                 ; survive, the frame restores it
firqh:  inc   $2001
        rti
irqh:   inc   $2002
        rti

        org   $FFF6
        fdb   firqh         ; FIRQ
        fdb   irqh          ; IRQ
        org   $FFFC
        fdb   nmih          ; NMI
";

// ================================================ acknowledging the line

/// The same program twice over, differing only in whether the handler reads
/// the acknowledging address.
fn irq_handler_loop(acknowledges: bool) -> (Cpu, TracingBus) {
    let read = if acknowledges {
        format!("lda   ${ACK:04X}      ; the read that drops the line")
    } else {
        "nop                 ; and this one does not".to_owned()
    };
    let source = format!(
        r"
        org   $1000
        lds   #$4000
        andcc #$EF          ; unmask IRQ
spin:   bra   spin

handler:
        {read}
        inc   $2000         ; one per entry into the handler
        rti

        org   $FFF8
        fdb   handler
"
    );

    let (mut cpu, mut bus, _) = load_asm_tracing(&source);
    bus.acknowledge_on_read(ACK);
    bus.set_irq(true);

    for _ in 0..60 {
        step(&mut cpu, &mut bus);
    }
    (cpu, bus)
}

#[test]
fn an_irq_the_handler_never_acknowledges_fires_again_immediately() {
    // IRQ is level-triggered: `RTI` restores a CC with I clear, the line is
    // still asserted, and the next step vectors straight back in. Nothing
    // else in the program ever runs again.
    let (_, mut bus) = irq_handler_loop(false);
    let entries = bus.peek(0x2000);
    assert!(
        entries >= 10,
        "the handler should have re-entered over and over, ran {entries} times"
    );
}

#[test]
fn an_irq_the_handler_acknowledges_runs_its_handler_exactly_once() {
    // The only difference with the test above is one `LDA $E7C0` — a read,
    // not a write, and its value is thrown away. That is what makes the
    // peripheral drop the line.
    let (cpu, mut bus) = irq_handler_loop(true);
    assert_eq!(
        bus.peek(0x2000),
        1,
        "one entry into the handler, and no more"
    );
    assert!(!bus.irq(), "the read should have dropped the line");
    assert_eq!(cpu.state, CpuState::Running);
}

// ======================================================== the three frames

/// Puts the CPU at `ready` with distinguishable registers, both masks clear,
/// and `line` asserted.
fn about_to_take(line: fn(&mut TracingBus)) -> (Cpu, TracingBus, Assembled, u8) {
    let (mut cpu, mut bus, program) = boot(SPIN);
    fill_registers(&mut cpu);
    line(&mut bus);
    let cycles = step(&mut cpu, &mut bus);
    (cpu, bus, program, cycles)
}

/// The address the interrupt caught the CPU at, as the two bytes a full frame
/// carries at its top.
fn stacked_pc(program: &Assembled) -> [u8; 2] {
    program.symbol("ready").unwrap().to_be_bytes()
}

#[test]
fn irq_stacks_the_frame_the_datasheet_describes() {
    let (cpu, mut bus, program, cycles) = about_to_take(|b| b.set_irq(true));
    let [pc_hi, pc_lo] = stacked_pc(&program);

    assert_eq!(cpu.s, STACK - 12, "the entire machine state, twelve bytes");
    assert_eq!(
        read_bytes(&mut bus, cpu.s, 12),
        vec![
            LIVE_CC.bits() | Ccr::E, // CC, with E set *before* the push
            0x99,                    // A
            0x88,                    // B
            0x77,                    // DP
            0x12,
            0x34, // X
            0x56,
            0x78, // Y
            0x9A,
            0xBC, // U
            pc_hi,
            pc_lo, // PC: the instruction that never ran
        ],
    );
    assert_eq!(cpu.pc, program.symbol("irqh").unwrap());
    assert_eq!(cycles, 19, "datasheet: 19 cycles for a twelve-byte frame");
}

#[test]
fn irq_masks_itself_but_leaves_firq_open() {
    // The masks go up *after* the push, so the stacked CC is the one the
    // handler must return to — and I is set there only because it was set in
    // the CPU before the interrupt, which it was not.
    let (cpu, mut bus, ..) = about_to_take(|b| b.set_irq(true));
    assert!(cpu.cc.irq_masked(), "IRQ masks itself");
    assert!(
        !cpu.cc.firq_masked(),
        "IRQ deliberately leaves F clear: a FIRQ must be able to preempt it"
    );
    assert_eq!(bus.read(cpu.s) & Ccr::I, 0, "the stacked CC has I clear");
}

#[test]
fn nmi_stacks_the_same_frame_as_irq_and_masks_both() {
    let (cpu, mut bus, program, cycles) = about_to_take(|b| b.set_nmi(true));
    let [pc_hi, pc_lo] = stacked_pc(&program);

    assert_eq!(cpu.s, STACK - 12);
    assert_eq!(
        read_bytes(&mut bus, cpu.s, 12),
        vec![
            LIVE_CC.bits() | Ccr::E,
            0x99,
            0x88,
            0x77,
            0x12,
            0x34,
            0x56,
            0x78,
            0x9A,
            0xBC,
            pc_hi,
            pc_lo,
        ],
    );
    assert_eq!(cpu.pc, program.symbol("nmih").unwrap());
    assert!(cpu.cc.irq_masked() && cpu.cc.firq_masked());
    assert_eq!(cycles, 19);
}

#[test]
fn firq_stacks_three_bytes_and_clears_e() {
    // The E-clear frame, produced for real rather than built by hand. It is
    // what `RTI` reads to know it must pull three bytes and not twelve — see
    // the module doc of `stack.rs`.
    let (cpu, mut bus, program, cycles) = about_to_take(|b| b.set_firq(true));
    let [pc_hi, pc_lo] = stacked_pc(&program);

    assert_eq!(cpu.s, STACK - 3, "PC and CC only");
    assert_eq!(
        read_bytes(&mut bus, cpu.s, 3),
        vec![
            LIVE_CC.bits(), // CC with E *cleared* before the push
            pc_hi,
            pc_lo, // PC
        ],
    );
    assert_eq!(
        read_bytes(&mut bus, cpu.s, 1)[0] & Ccr::E,
        0,
        "a FIRQ frame is what an E-clear stacked CC means"
    );
    assert_eq!(cpu.pc, program.symbol("firqh").unwrap());
    assert!(
        cpu.cc.irq_masked() && cpu.cc.firq_masked(),
        "FIRQ masks both"
    );
    assert_eq!(cycles, 10, "datasheet: 10 cycles for a three-byte frame");
}

#[test]
fn firq_leaves_every_register_but_pc_and_cc_alone() {
    let (cpu, ..) = about_to_take(|b| b.set_firq(true));
    assert_eq!((cpu.a, cpu.b, cpu.dp), (0x99, 0x88, 0x77));
    assert_eq!((cpu.x, cpu.y, cpu.u), (0x1234, 0x5678, 0x9ABC));
}

// ============================================== the frames and RTI agree

#[test]
fn rti_after_a_firq_restores_pc_and_cc_and_nothing_else() {
    let (mut cpu, mut bus, program, _) = about_to_take(|b| b.set_firq(true));
    bus.set_firq(false);
    cpu.a = 0x11; // whatever the handler did to the registers
    cpu.x = 0xFFFF;

    step(&mut cpu, &mut bus); // the handler's counter
    step(&mut cpu, &mut bus); // RTI

    let ready = program.symbol("ready").unwrap();
    assert_eq!(cpu.pc, ready, "back to the instruction that never ran");
    assert_eq!(cpu.cc, LIVE_CC, "the CC from before the interrupt");
    assert_eq!(cpu.s, STACK, "the three bytes are gone again");
    assert_eq!(
        (cpu.a, cpu.x),
        (0x11, 0xFFFF),
        "a FIRQ handler keeps whatever it computed: nothing restores A or X"
    );
}

#[test]
fn rti_after_a_full_frame_restores_the_whole_machine() {
    for assert_line in [
        (|b: &mut TracingBus| b.set_irq(true)) as fn(&mut TracingBus),
        |b: &mut TracingBus| b.set_nmi(true),
    ] {
        let (mut cpu, mut bus, program, _) = about_to_take(assert_line);
        bus.set_irq(false);
        bus.set_nmi(false);
        cpu.a = 0x11;
        cpu.b = 0x22;
        cpu.x = 0xFFFF;
        cpu.y = 0xEEEE;
        cpu.u = 0xDDDD;
        cpu.dp = 0x33;

        step(&mut cpu, &mut bus); // the handler's counter
        step(&mut cpu, &mut bus); // RTI

        assert_eq!(cpu.pc, program.symbol("ready").unwrap());
        assert_eq!(
            cpu.cc,
            Ccr(LIVE_CC.bits() | Ccr::E),
            "E comes back off the stack with the rest: the sequence set it \
             before the push, and RTI restores what it finds"
        );
        assert_eq!(cpu.s, STACK);
        assert_eq!((cpu.a, cpu.b, cpu.dp), (0x99, 0x88, 0x77));
        assert_eq!((cpu.x, cpu.y, cpu.u), (0x1234, 0x5678, 0x9ABC));
    }
}

// ==================================================== masking and priority

#[test]
fn f_blocks_firq_and_i_blocks_irq_while_nmi_ignores_both() {
    let (mut cpu, mut bus, program) = boot(SPIN);
    cpu.cc.set(Ccr::F | Ccr::I);

    bus.set_firq(true);
    bus.set_irq(true);
    for _ in 0..5 {
        step(&mut cpu, &mut bus);
    }
    let ready = program.symbol("ready").unwrap();
    assert_eq!(cpu.pc, ready, "still spinning: both lines are masked");
    assert_eq!(cpu.s, STACK, "and nothing has been stacked");

    bus.set_nmi(true);
    step(&mut cpu, &mut bus);
    assert_eq!(
        cpu.pc,
        program.symbol("nmih").unwrap(),
        "NMI is not maskable, and F and I say nothing about it"
    );
}

#[test]
fn nmi_wins_over_a_simultaneous_irq() {
    let (mut cpu, mut bus, program) = boot(SPIN);
    cpu.cc.clear(Ccr::F | Ccr::I);

    bus.set_irq(true);
    bus.set_nmi(true);
    step(&mut cpu, &mut bus);

    assert_eq!(cpu.pc, program.symbol("nmih").unwrap(), "NMI > FIRQ > IRQ");
    assert_eq!(cpu.s, STACK - 12);
}

#[test]
fn a_firq_preempts_an_irq_handler() {
    // This is what IRQ leaving F clear buys, and it only shows here: the IRQ
    // handler is running with I set and F clear, so the higher-priority line
    // still gets through.
    let (mut cpu, mut bus, program) = boot(SPIN);
    cpu.cc.clear(Ccr::F | Ccr::I);

    bus.set_irq(true);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, program.symbol("irqh").unwrap());
    bus.set_irq(false);

    bus.set_firq(true);
    let cycles = step(&mut cpu, &mut bus);
    assert_eq!(
        cpu.pc,
        program.symbol("firqh").unwrap(),
        "a FIRQ must be able to interrupt an IRQ handler"
    );
    assert_eq!(cycles, 10);
    assert_eq!(
        cpu.s,
        STACK - 12 - 3,
        "the fast frame on top of the full one"
    );
}

#[test]
fn a_firq_handler_is_not_preempted_by_a_second_firq() {
    // FIRQ masks F as well as I, so its own line — still asserted, still
    // level-triggered — cannot re-enter the handler.
    let (mut cpu, mut bus, program) = boot(SPIN);
    cpu.cc.clear(Ccr::F | Ccr::I);

    bus.set_firq(true);
    step(&mut cpu, &mut bus);
    let entered = cpu.s;
    assert_eq!(cpu.pc, program.symbol("firqh").unwrap());

    step(&mut cpu, &mut bus); // the handler's first instruction
    assert_eq!(cpu.s, entered, "no second frame");
}

// ===================================================== NMI: edge and inhibit

#[test]
fn an_nmi_line_held_asserted_fires_once_and_not_once_per_instruction() {
    let (mut cpu, mut bus, program) = boot(SPIN);

    bus.set_nmi(true);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, program.symbol("nmih").unwrap());

    // The line never moves. NMI is edge-triggered, so nothing more happens:
    // the handler returns and the CPU goes back to spinning.
    for _ in 0..10 {
        step(&mut cpu, &mut bus);
    }
    assert_eq!(bus.peek(0x2000), 1, "one entry, not eleven");
    assert_eq!(cpu.s, STACK, "and the one frame it did stack is gone again");
}

#[test]
fn releasing_and_reasserting_nmi_fires_it_again() {
    let (mut cpu, mut bus, program) = boot(SPIN);
    let nmih = program.symbol("nmih").unwrap();

    bus.set_nmi(true);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, nmih);

    bus.set_nmi(false);
    step(&mut cpu, &mut bus); // the release is sampled here
    bus.set_nmi(true);
    step(&mut cpu, &mut bus);
    assert_eq!(cpu.pc, nmih, "a second edge is a second interrupt");
    assert_eq!(bus.peek(0x2000), 1, "the first handler never returned");
    assert_eq!(cpu.s, STACK - 24, "two full frames");
}

#[test]
fn nmi_is_inhibited_after_reset_until_an_lds_has_run() {
    // The inhibit exists so that an NMI arriving before the program has a
    // stack cannot push twelve bytes into whatever S happens to hold.
    let (mut cpu, mut bus, program) = load_asm_tracing(
        r"
        org   $1000
        nop
        nop
        lds   #$4000
ready:  bra   ready

nmih:   nop
        rti
        org   $FFFC
        fdb   nmih
",
    );
    bus.load(vectors::RESET, &[0x10, 0x00]);
    cpu.reset(&mut bus);

    bus.set_nmi(true);
    for _ in 0..3 {
        step(&mut cpu, &mut bus);
    }
    let ready = program.symbol("ready").unwrap();
    assert_eq!(cpu.pc, ready, "the two NOPs and the LDS ran; no NMI");
    assert_eq!(cpu.s, STACK, "nothing was stacked");

    // The edge arrived while the inhibit was up, and is *lost* rather than
    // deferred: the level has been recorded all along, so releasing and
    // re-asserting the line is what makes an edge the CPU can see. This
    // follows MAME; the datasheet says only that NMI "will not be recognized
    // by the processor until the first program load of the hardware stack
    // pointer", which does not say what becomes of an edge seen meanwhile.
    bus.set_nmi(false);
    step(&mut cpu, &mut bus);
    bus.set_nmi(true);
    step(&mut cpu, &mut bus);
    assert_eq!(
        cpu.pc,
        program.symbol("nmih").unwrap(),
        "armed by the LDS, it fires"
    );
}

#[test]
fn reset_puts_the_nmi_inhibit_back_up() {
    let (mut cpu, mut bus, program) = boot(SPIN);
    let ready = program.symbol("ready").unwrap();

    bus.load(vectors::RESET, &ready.to_be_bytes());
    cpu.reset(&mut bus);

    bus.set_nmi(true);
    for _ in 0..5 {
        step(&mut cpu, &mut bus);
    }
    assert_eq!(
        cpu.pc, ready,
        "an LDS before the RESET arms nothing after it"
    );
    assert_eq!(cpu.s, STACK, "nothing was stacked");
}

// ================================================== waking CWAI and SYNC

/// A program whose `ready` instruction is the one that stops the CPU — a
/// `CWAI` or a `SYNC` — followed by a `NOP` at `after`, with a handler per
/// vector. On return the CPU is stopped.
fn stopped_on(instruction: &str) -> (Cpu, TracingBus, Assembled) {
    let source = format!(
        r"
        org   $1000
        lds   #$4000
ready:  {instruction}
after:  nop
        bra   after

nmih:   inc   $2000         ; one counter per vector: a register would not
        rti                 ; survive, the frame restores it
firqh:  inc   $2001
        rti
irqh:   inc   $2002
        rti

        org   $FFF6
        fdb   firqh
        fdb   irqh
        org   $FFFC
        fdb   nmih
"
    );
    let (mut cpu, mut bus, program) = boot(&source);
    step(&mut cpu, &mut bus); // the CWAI or the SYNC itself
    (cpu, bus, program)
}

#[test]
fn a_stopped_cpu_burns_one_cycle_per_step_while_no_line_is_asserted() {
    for instruction in ["cwai  #$AF", "sync"] {
        let (mut cpu, mut bus, _) = stopped_on(instruction);
        let stopped_at = cpu.pc;
        let state = cpu.state;
        let stack = cpu.s;

        for _ in 0..10 {
            assert_eq!(step(&mut cpu, &mut bus), 1, "a wait cycle: {instruction}");
        }
        assert_eq!(cpu.pc, stopped_at, "no fetching while stopped");
        assert_eq!(cpu.state, state);
        assert_eq!(cpu.s, stack, "and no stacking either");
    }
}

#[test]
fn an_interrupt_waking_cwai_does_not_stack_a_second_frame() {
    let (mut cpu, mut bus, program) = stopped_on("cwai  #$AF");
    let stacked = cpu.s;
    assert_eq!(stacked, STACK - 12, "CWAI stacked the entire state itself");

    bus.set_irq(true);
    let cycles = step(&mut cpu, &mut bus);

    assert_eq!(cpu.pc, program.symbol("irqh").unwrap());
    assert_eq!(cpu.s, stacked, "the frame CWAI stacked, and no other");
    assert_eq!(cpu.state, CpuState::Running);
    assert!(cpu.cc.irq_masked(), "the wake-up still sets the masks");
    assert_eq!(
        cycles, 1,
        "only the wait cycle: CWAI's ≥20 already paid for the vector fetch"
    );
}

#[test]
fn a_firq_waking_cwai_finds_a_full_frame_and_e_still_set() {
    // CWAI sets E before stacking, whatever wakes it. A FIRQ handler entered
    // this way must not assume a three-byte frame — and its RTI will not,
    // because E is what RTI reads.
    let (mut cpu, mut bus, program) = stopped_on("cwai  #$AF");
    bus.set_firq(true);
    step(&mut cpu, &mut bus);

    assert_eq!(cpu.pc, program.symbol("firqh").unwrap());
    assert_eq!(cpu.s, STACK - 12, "still the twelve bytes CWAI stacked");
    assert_eq!(bus.read(cpu.s) & Ccr::E, Ccr::E, "the stacked CC has E set");

    bus.set_firq(false);
    step(&mut cpu, &mut bus); // the handler's counter
    step(&mut cpu, &mut bus); // RTI: pulls twelve bytes, because E said so
    assert_eq!(cpu.s, STACK);
    assert_eq!(cpu.pc, program.symbol("after").unwrap());
}

#[test]
fn cwai_wakes_only_on_the_interrupts_its_operand_enabled() {
    // $50 keeps F and I: this CWAI cannot be woken by IRQ or FIRQ at all.
    let (mut cpu, mut bus, program) = stopped_on("cwai  #$50");
    assert!(cpu.cc.irq_masked() && cpu.cc.firq_masked());

    bus.set_irq(true);
    bus.set_firq(true);
    for _ in 0..10 {
        step(&mut cpu, &mut bus);
    }
    assert_eq!(cpu.state, CpuState::Waiting, "masked lines cannot wake it");

    bus.set_nmi(true);
    step(&mut cpu, &mut bus);
    assert_eq!(
        cpu.pc,
        program.symbol("nmih").unwrap(),
        "NMI is never masked, so it always wakes a CWAI"
    );
    assert_eq!(cpu.s, STACK - 12, "and still stacks nothing of its own");
}

#[test]
fn sync_woken_by_an_unmasked_interrupt_vectors_like_any_other() {
    let (mut cpu, mut bus, program) = stopped_on("sync");
    cpu.cc.clear(Ccr::I);
    let stack = cpu.s;

    bus.set_irq(true);
    let cycles = step(&mut cpu, &mut bus);

    assert_eq!(cpu.pc, program.symbol("irqh").unwrap());
    assert_eq!(
        cpu.s,
        stack - 12,
        "SYNC stacked nothing, so the frame is new"
    );
    assert_eq!(cycles, 20, "the wait cycle plus the sequence's 19");
}

#[test]
fn sync_woken_by_a_masked_interrupt_resumes_at_the_next_instruction() {
    // The whole point of SYNC: mask the interrupt and the line going low
    // becomes a synchronisation event rather than a handler call. It is how
    // tape and video timing get followed.
    let (mut cpu, mut bus, program) = stopped_on("sync");
    cpu.cc.set(Ccr::I);
    let stack = cpu.s;
    let after = program.symbol("after").unwrap();

    bus.set_irq(true);
    step(&mut cpu, &mut bus);

    assert_eq!(cpu.state, CpuState::Running);
    assert_eq!(cpu.s, stack, "nothing stacked, nothing vectored");
    assert_eq!(
        cpu.pc,
        after + 1,
        "the instruction after the SYNC simply ran"
    );
}

// ============================================== what a step says it did

// `Step::kind` exists for the trace comparator: MAME's traces carry one line
// per executed instruction and none at all for an interrupt's vector fetch, so
// a comparator that cannot tell the two apart slips by one line at the first
// interrupt and blames the wrong instruction from then on. These tests pin the
// three answers, and in particular the two that are not obvious — a masked
// `SYNC` wake-up is an *instruction*, and a `CWAI` wake-up is an *interrupt*
// even though it stacks nothing.

/// Runs one step, asserting it did not trap, and returns what it reported.
fn one_step<B: Bus>(cpu: &mut Cpu, bus: &mut B) -> Step {
    cpu.step(bus).expect("should not trap")
}

#[test]
fn an_ordinary_instruction_reports_itself_as_an_instruction() {
    let (mut cpu, mut bus, _) = boot(SPIN);
    let step = one_step(&mut cpu, &mut bus);

    assert_eq!(step.kind, StepKind::Instruction);
    assert_eq!(step.cycles, 3, "the BRA at `ready`");
}

#[test]
fn an_interrupt_taken_while_running_reports_no_instruction() {
    let (mut cpu, mut bus, program) = boot(SPIN);
    cpu.cc.clear(Ccr::I);
    bus.set_irq(true);

    let vectoring = one_step(&mut cpu, &mut bus);
    assert_eq!(vectoring.kind, StepKind::Interrupt);
    assert_eq!(cpu.pc, program.symbol("irqh").unwrap());

    // And the very next step is the handler's first instruction: one trace
    // line follows the vector fetch, not two and not none.
    bus.set_irq(false);
    assert_eq!(
        one_step(&mut cpu, &mut bus).kind,
        StepKind::Instruction,
        "the handler's INC"
    );
}

#[test]
fn an_interrupt_waking_cwai_reports_no_instruction() {
    // It stacks nothing — CWAI already did — and it still vectors, so no
    // instruction ran and MAME emits no line for it.
    let (mut cpu, mut bus, program) = stopped_on("cwai  #$AF");
    bus.set_irq(true);

    let step = one_step(&mut cpu, &mut bus);
    assert_eq!(step.kind, StepKind::Interrupt);
    assert_eq!(step.cycles, 1, "only the wait cycle");
    assert_eq!(cpu.pc, program.symbol("irqh").unwrap());
}

#[test]
fn a_sync_woken_by_a_masked_interrupt_reports_the_instruction_it_ran() {
    // Nothing is vectored: the CPU resumes and the next instruction runs
    // inside this same step. MAME traces that as one line whose cycle delta is
    // one larger than the instruction's own cost, so it must be
    // `Instruction` — and the wait cycle must stay inside the count.
    let (mut cpu, mut bus, program) = stopped_on("sync");
    cpu.cc.set(Ccr::I);
    bus.set_irq(true);

    let step = one_step(&mut cpu, &mut bus);
    assert_eq!(step.kind, StepKind::Instruction);
    assert_eq!(step.cycles, 3, "the wait cycle plus the NOP's two");
    assert_eq!(cpu.pc, program.symbol("after").unwrap() + 1);
}

#[test]
fn a_sync_woken_by_an_unmasked_interrupt_reports_an_interrupt() {
    let (mut cpu, mut bus, program) = stopped_on("sync");
    cpu.cc.clear(Ccr::I);
    bus.set_irq(true);

    let step = one_step(&mut cpu, &mut bus);
    assert_eq!(step.kind, StepKind::Interrupt);
    assert_eq!(step.cycles, 20, "the wait cycle plus the sequence's 19");
    assert_eq!(cpu.pc, program.symbol("irqh").unwrap());
}

#[test]
fn a_stopped_cpu_seeing_no_line_reports_idle() {
    for instruction in ["cwai  #$AF", "sync"] {
        let (mut cpu, mut bus, _) = stopped_on(instruction);
        let step = one_step(&mut cpu, &mut bus);

        assert_eq!(step.kind, StepKind::Idle, "{instruction}");
        assert_eq!(step.cycles, 1, "{instruction}");
    }
}
