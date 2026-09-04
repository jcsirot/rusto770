//! An interrupt, end to end: the frame raises it, the CPU takes it, the
//! handler's read puts it down.
//!
//! `m6809`'s own `interrupts.rs` proves the CPU half against a test bus. This
//! proves the machine half, on the real chip and the real wiring — and it is
//! the only thing that does, because the monitor never enables an interrupt in
//! the boot the comparator replays: it writes `CRA = $3C`, with `CA1`'s enable
//! bit clear, and leaves `F` masked.
//!
//! The shape here is the shape of every real TO7/70 handler: **the
//! acknowledgement is the read of the data register**, there is no acknowledge
//! bit, and a handler that forgets it re-enters for ever. That is what
//! `Bus::read` taking `&mut self` was for, decided long before anything on
//! this machine could exercise it.
//!
//! Nothing here drives a line by hand any more. The 50 Hz signal comes off the
//! frame clock and the timer's interrupt off the MC6846, so what these tests
//! do is **run the machine and wait** — which is also what makes them a test
//! of the wiring rather than of the chips.
//!
//! No ROM is needed. The vectors live in the monitor ROM, so the test builds
//! one holding nothing but the vectors it needs.

use asm6809::{Assembled, assemble};
use m6809::{Bus, Cpu, StepKind};
use to7_core::frame::{CYCLES_PER_FRAME, INIT_FALLS, INIT_RISES};
use to7_core::{MC6846_ROM_LEN, MONITOR_LEN, Machine, System};

/// Where a handler counts its entries.
const COUNTER: u16 = 0x6F00;

/// The system PIA's control register A, and its port A.
const CRA: u16 = 0xE7CA;
const PRA: u16 = 0xE7C8;

/// `CRA`: the data register selected, `CA1` on the rising edge, its interrupt
/// enabled. What a frame handler's setup writes.
const CA1_ARMED: u8 = 0x07;

/// How many steps a test will run before deciding the interrupt is not coming.
///
/// A frame is 19 968 cycles and the spin loop is a three-cycle `BRA`, so a
/// frame is under seven thousand steps. Enough for several frames, and finite.
const PATIENCE: usize = 200_000;

/// Assembles `source`, loads it into a machine whose `FIRQ` and `IRQ` vectors
/// point at its `handler` label, and runs up to its `ready` label.
fn boot(source: &str) -> (System<Machine>, Assembled) {
    let program = assemble(source).unwrap_or_else(|e| panic!("{e}"));
    let handler = program
        .symbol("handler")
        .expect("the program has a handler");

    // The only thing the monitor ROM has to hold is the two vectors: `IRQ` at
    // $FFF8 and `FIRQ` at $FFF6.
    let mut monitor = [0x00; MONITOR_LEN];
    monitor[0x0FF6..0x0FF8].copy_from_slice(&handler.to_be_bytes());
    monitor[0x0FF8..0x0FFA].copy_from_slice(&handler.to_be_bytes());

    let mut machine = Machine::new(&monitor, &[0x00; MC6846_ROM_LEN]);
    program.load(&mut machine);

    let mut cpu = Cpu::new();
    cpu.pc = program.origin();
    let mut system = System::with_cpu(cpu, machine);

    let ready = program.symbol("ready").expect("the program marks `ready`");
    for _ in 0..100 {
        if system.cpu().pc == ready {
            return (system, program);
        }
        system.step().expect("should not trap");
    }
    panic!("never reached `ready`, stopped at {:#06X}", system.cpu().pc);
}

/// Runs until the handler has been entered `count` times, and says at which
/// cycle each entry happened.
///
/// The cycle is read *before* the step that vectors, which is the boundary the
/// interrupt was taken on.
fn entries(system: &mut System<Machine>, count: usize) -> Vec<u64> {
    let mut at = Vec::new();
    for _ in 0..PATIENCE {
        let cycles = system.cpu().cycles;
        let step = system.step().expect("should not trap");
        if step.kind == StepKind::Interrupt {
            at.push(cycles);
            if at.len() == count {
                return at;
            }
        }
    }
    panic!("only {} of {count} interrupts arrived", at.len());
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

/// A program that runs the MC6846's timer and takes its `IRQ`.
///
/// `TCR = $42`: continuous mode, the system clock, the interrupt enabled, and
/// bit 0 clear so that writing it launches the timer. The counter is loaded
/// first, as the datasheet's sequence has it.
const TIMER: &str = r"
        org   $6000
        lds   #$7000
        clr   $6F00
        ldx   #$0063        ; 99, so an interval of 100 clocks
        stx   $E7C6
        lda   #$42
        sta   $E7C5
        andcc #$AF          ; unmask IRQ and FIRQ
ready:  bra   ready

handler:
        lda   $E7C0         ; read the status, which arms the clearing
        lda   $E7C7         ; and the counter, which performs it
        inc   $6F00
        rti
";

#[test]
fn the_frame_signal_raises_firq_and_the_handler_puts_it_down() {
    let (mut system, program) = boot(ACKNOWLEDGES);
    assert!(!system.bus().firq(), "nothing has happened yet");

    let at = entries(&mut system, 1);
    assert_eq!(
        system.cpu().pc,
        program.symbol("handler").unwrap(),
        "the CPU vectored"
    );
    assert!(
        system.cpu().cc.firq_masked(),
        "FIRQ masks itself on the way in"
    );
    assert!(
        at[0] % u64::from(CYCLES_PER_FRAME) >= u64::from(INIT_RISES),
        "the rising edge is at cycle {INIT_RISES} of the frame, and this was \
         taken at {} — at the next instruction boundary after it",
        at[0] % u64::from(CYCLES_PER_FRAME)
    );

    // The handler's first instruction is the read, and it is what drops the
    // line — there is no acknowledge bit anywhere on this chip.
    assert!(system.bus().firq());
    system.step().expect("should not trap");
    assert!(!system.bus().firq(), "reading port A acknowledged it");
    assert_eq!(
        system.cpu().a,
        0xFF,
        "and it read an unpressed keyboard row"
    );

    system.step().expect("should not trap"); // INC
    system.step().expect("should not trap"); // RTI
    assert_eq!(system.cpu().pc, program.symbol("ready").unwrap());
    assert_eq!(system.bus().peek(COUNTER), 1);
}

/// The interrupt is a frame's, so it arrives once a frame — and the interval
/// between two of them is [`CYCLES_PER_FRAME`], not something near it.
#[test]
fn the_frame_signal_interrupts_once_per_frame() {
    let (mut system, _) = boot(ACKNOWLEDGES);

    let at = entries(&mut system, 4);
    for pair in at.windows(2) {
        let gap = pair[1].abs_diff(pair[0] + u64::from(CYCLES_PER_FRAME));
        assert!(
            gap <= 8,
            "a frame apart, give or take the instruction the edge landed \
             inside: off by {gap}"
        );
    }
    assert_eq!(system.bus().peek(COUNTER), 3, "and one handler run each");
}

/// The line is an edge, not a level: the falling edge at [`INIT_FALLS`] sets
/// no flag when the control register asks for the rising one.
#[test]
fn only_the_edge_the_control_register_selects_interrupts() {
    let (mut system, _) = boot(ACKNOWLEDGES);

    // Run through a falling edge and stop short of the rising one.
    while system.cpu().cycles < u64::from(INIT_FALLS) + 100 {
        system.step().expect("should not trap");
    }
    assert!(
        !system.bus().firq(),
        "the falling edge is not the armed one"
    );
    assert_eq!(system.bus().peek(COUNTER), 0);
}

/// The behaviour every TO7/70 handler is written around, and the reason
/// `Bus::read` takes `&mut self`: without the read, the flag stays set, the
/// line stays asserted, and `RTI` walks straight back into the handler.
#[test]
fn a_handler_that_never_reads_the_pia_re_enters_for_ever() {
    let (mut system, _) = boot(NEVER_ACKNOWLEDGES);

    entries(&mut system, 1);
    for _ in 0..30 {
        system.step().expect("should not trap");
    }

    assert!(system.bus().firq(), "nothing ever acknowledged it");
    assert!(
        system.bus().peek(COUNTER) > 5,
        "the handler kept being re-entered: {} times",
        system.bus().peek(COUNTER)
    );
}

/// A flag with no enable bit behind it raises nothing, so the monitor's own
/// setup — `CRA = $3C`, which leaves bit 0 clear — cannot be interrupted.
#[test]
fn the_edge_alone_does_not_interrupt_without_the_enable_bit() {
    let (mut system, program) = boot(ACKNOWLEDGES);
    system.bus_mut().write(CRA, CA1_ARMED & !0x01);

    // Past the rising edge, and then some.
    while system.cpu().cycles < u64::from(INIT_RISES) + 1000 {
        let step = system.step().expect("should not trap");
        assert_eq!(step.kind, StepKind::Instruction, "nothing vectored");
    }
    assert!(
        !system.bus().firq(),
        "the flag is set, the interrupt is not enabled"
    );
    assert_eq!(
        system.cpu().pc,
        program.symbol("ready").unwrap(),
        "spinning"
    );
    assert_eq!(system.bus().peek(COUNTER), 0);

    // And the flag really was waiting: enabling it now asserts the line.
    system.bus_mut().write(CRA, CA1_ARMED);
    assert!(system.bus().firq());
    assert_ne!(system.bus().peek(PRA), 0, "the row is still readable");
}

/// The MC6846's timer, through the merger and onto `IRQ`.
///
/// The interval is 100 clocks and the clock is the CPU's, so the entries are
/// 100 cycles apart — the same arithmetic seen from the other end of the
/// machine.
#[test]
fn the_timer_interrupts_on_irq_at_the_rate_it_was_given() {
    let (mut system, _) = boot(TIMER);

    let at = entries(&mut system, 4);
    // The timer runs on through the handler, so the entries are one interval
    // apart on average; each one lands on the boundary after the expiry, which
    // is where the few cycles either way come from.
    for pair in at.windows(2) {
        let gap = pair[1].abs_diff(pair[0] + 100);
        assert!(gap <= 8, "an interval apart, off by {gap}");
    }
    let span = at[at.len() - 1] - at[0];
    assert!(
        span.abs_diff(100 * (at.len() as u64 - 1)) <= 8,
        "and no drift across all of them: {span}"
    );
    // `entries` returns on the step that vectored, so the handler has not run
    // yet: its two reads are the next two steps, and the second is what puts
    // the line down.
    system.step().expect("should not trap");
    assert!(system.bus().irq(), "the status read only arms the clearing");
    system.step().expect("should not trap");
    assert!(!system.bus().irq(), "and the counter read performs it");
    assert_eq!(system.bus().peek(COUNTER), 3);
}

/// The two lines are not the same line: the timer's interrupt reaches `IRQ`
/// and leaves `FIRQ` alone, which is what the merger wiring says.
#[test]
fn the_timer_drives_irq_and_not_firq() {
    let (mut system, _) = boot(TIMER);

    entries(&mut system, 1);
    assert!(system.bus().irq(), "the timer's line");
    assert!(!system.bus().firq(), "and not the frame's");
}
