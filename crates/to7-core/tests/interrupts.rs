//! An interrupt, end to end: the PIA raises it, the CPU takes it, the
//! handler's read puts it down.
//!
//! `m6809`'s own `interrupts.rs` proves the CPU half against a test bus. This
//! proves the machine half, on the real chip and the real wiring — and it is
//! the only thing that does, because the monitor never enables an interrupt in
//! the 200 ms of boot the comparator replays.
//!
//! The shape here is the shape of every real TO7/70 handler: **the
//! acknowledgement is the read of the data register**, there is no acknowledge
//! bit, and a handler that forgets it re-enters for ever. That is what
//! `Bus::read` taking `&mut self` was for, decided long before anything on
//! this machine could exercise it.
//!
//! No ROM is needed. The vectors live in the monitor ROM, so the test builds
//! one holding nothing but the vector it needs.

use asm6809::{Assembled, assemble};
use m6809::{Bus, Cpu, StepKind};
use to7_core::{MC6846_ROM_LEN, MONITOR_LEN, Machine};

/// Where the handler counts its entries.
const COUNTER: u16 = 0x6F00;

/// The system PIA's control register A, and its port A.
const CRA: u16 = 0xE7CA;
const PRA: u16 = 0xE7C8;

/// `CRA`: the data register selected, `CA1` on the rising edge, its interrupt
/// enabled. What a frame handler's setup writes.
const CA1_ARMED: u8 = 0x07;

/// Assembles `source`, loads it into a machine whose `FIRQ` vector points at
/// its `handler` label, and runs up to its `ready` label.
fn boot(source: &str) -> (Cpu, Machine, Assembled) {
    let program = assemble(source).unwrap_or_else(|e| panic!("{e}"));
    let handler = program
        .symbol("handler")
        .expect("the program has a handler");

    // The only thing the monitor ROM has to hold for this test is the FIRQ
    // vector, at $FFF6.
    let mut monitor = [0x00; MONITOR_LEN];
    monitor[0x0FF6..0x0FF8].copy_from_slice(&handler.to_be_bytes());

    let mut machine = Machine::new(&monitor, &[0x00; MC6846_ROM_LEN]);
    program.load(&mut machine);

    let mut cpu = Cpu::new();
    cpu.pc = program.origin();
    let ready = program.symbol("ready").expect("the program marks `ready`");
    for _ in 0..100 {
        if cpu.pc == ready {
            return (cpu, machine, program);
        }
        cpu.step(&mut machine).expect("should not trap");
    }
    panic!("never reached `ready`, stopped at {:#06X}", cpu.pc);
}

/// A program that arms `CA1`, unmasks `FIRQ` and spins. Its handler reads port
/// A — the acknowledgement — and counts.
const ACKNOWLEDGES: &str = r"
        org   $6000
        lds   #$7000
        lda   #$07          ; CRA: data selected, rising edge, CA1 enabled
        sta   $E7CA
        clr   $6F00         ; the RAM comes up holding $FF, so zero the counter
        andcc #$BF          ; unmask FIRQ
ready:  bra   ready

handler:
        lda   $E7C8         ; the read *is* the acknowledgement
        inc   $6F00
        rti
";

/// The same program whose handler never reads the PIA.
const NEVER_ACKNOWLEDGES: &str = r"
        org   $6000
        lds   #$7000
        lda   #$07
        sta   $E7CA
        clr   $6F00
        andcc #$BF
ready:  bra   ready

handler:
        inc   $6F00         ; and nothing else: the flag stays set
        rti
";

#[test]
fn a_ca1_edge_raises_firq_and_the_handler_puts_it_down() {
    let (mut cpu, mut machine, program) = boot(ACKNOWLEDGES);
    assert!(!machine.firq(), "nothing has happened yet");

    // The 50 Hz video signal will drive this. Nothing does yet, so the test
    // does it by hand.
    machine.set_video_sync(true);
    assert!(
        machine.firq(),
        "the edge set the flag and the line follows it"
    );

    let vectoring = cpu.step(&mut machine).expect("should not trap");
    assert_eq!(
        vectoring.kind,
        StepKind::Interrupt,
        "no instruction ran: the CPU vectored"
    );
    assert_eq!(cpu.pc, program.symbol("handler").unwrap());
    assert!(cpu.cc.firq_masked(), "FIRQ masks itself on the way in");

    // The handler's first instruction is the read, and it is what drops the
    // line — there is no acknowledge bit anywhere on this chip.
    assert!(machine.firq());
    cpu.step(&mut machine).expect("should not trap");
    assert!(!machine.firq(), "reading port A acknowledged it");
    assert_eq!(cpu.a, 0xFF, "and it read an unpressed keyboard row");

    cpu.step(&mut machine).expect("should not trap"); // INC
    cpu.step(&mut machine).expect("should not trap"); // RTI
    assert_eq!(cpu.pc, program.symbol("ready").unwrap());
    assert_eq!(machine.peek(COUNTER), 1);
}

/// The line is an edge: one transition, one interrupt, however long it is
/// held.
#[test]
fn the_video_signal_fires_once_per_edge_and_not_once_per_instruction() {
    let (mut cpu, mut machine, _) = boot(ACKNOWLEDGES);

    machine.set_video_sync(true);
    for _ in 0..20 {
        cpu.step(&mut machine).expect("should not trap");
    }
    assert_eq!(machine.peek(COUNTER), 1, "held high, and it fired once");

    machine.set_video_sync(false);
    machine.set_video_sync(true);
    for _ in 0..20 {
        cpu.step(&mut machine).expect("should not trap");
    }
    assert_eq!(
        machine.peek(COUNTER),
        2,
        "a second edge, a second interrupt"
    );
}

/// The behaviour every TO7/70 handler is written around, and the reason
/// `Bus::read` takes `&mut self`: without the read, the flag stays set, the
/// line stays asserted, and `RTI` walks straight back into the handler.
#[test]
fn a_handler_that_never_reads_the_pia_re_enters_for_ever() {
    let (mut cpu, mut machine, _) = boot(NEVER_ACKNOWLEDGES);

    machine.set_video_sync(true);
    for _ in 0..30 {
        cpu.step(&mut machine).expect("should not trap");
    }

    assert!(machine.firq(), "nothing ever acknowledged it");
    assert!(
        machine.peek(COUNTER) > 5,
        "the handler kept being re-entered: {} times",
        machine.peek(COUNTER)
    );
}

/// A flag with no enable bit behind it raises nothing, so the monitor's own
/// setup — `CRA = $3C`, which leaves bit 0 clear — cannot be interrupted.
#[test]
fn the_edge_alone_does_not_interrupt_without_the_enable_bit() {
    let (mut cpu, mut machine, program) = boot(ACKNOWLEDGES);
    machine.write(CRA, CA1_ARMED & !0x01);

    machine.set_video_sync(true);
    assert!(
        !machine.firq(),
        "the flag is set, the interrupt is not enabled"
    );

    let step = cpu.step(&mut machine).expect("should not trap");
    assert_eq!(step.kind, StepKind::Instruction);
    assert_eq!(cpu.pc, program.symbol("ready").unwrap(), "still spinning");
    assert_eq!(machine.peek(COUNTER), 0);

    // And the flag really was waiting: enabling it now asserts the line.
    machine.write(CRA, CA1_ARMED);
    assert!(machine.firq());
    assert_ne!(machine.peek(PRA), 0, "the row is still readable");
}
