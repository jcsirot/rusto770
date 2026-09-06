//! The light pen against the machine it is plugged into.
//!
//! `lightpen.rs`' own tests cover the arithmetic. These cover the wiring: the
//! pulse arriving on `CB1`, the flag it sets, the `FIRQ` that comes off it,
//! the acknowledgement that puts it down, and the one bit of `$E7E4` that
//! decides whether the counter answers from the beam or from the pen.
//!
//! **None of this was compared against MAME.** It is transcribed from
//! `to_video.cpp`, `thomson.cpp` and `thomson_m.cpp`, cited where it is used,
//! and checked here for self-consistency. That is a weaker claim than the
//! keyboard's or the beam's, and it is made deliberately: see the milestone's
//! summary.

use asm6809::assemble;
use m6809::{Bus, Cpu, StepKind};
use to7_core::frame::{CYCLES_PER_FRAME, CYCLES_PER_LINE, Point};
use to7_core::lightpen::{DECAL, PULSES_PER_FRAME};
use to7_core::{Clocked, MC6846_ROM_LEN, MONITOR_LEN, Machine, System};

/// The gate array's counter, high half and low.
const COUNT_HI: u16 = 0xE7E4;
const COUNT_LO: u16 = 0xE7E5;

/// The system PIA's port B and its control register — which is where `CB1`'s
/// flag and enable live.
const PRB: u16 = 0xE7C9;
const CRB: u16 = 0xE7CB;

/// `CRB` bit 7: `IRQB1`, set by the selected `CB1` edge.
const IRQB1: u8 = 0x80;
/// `CRB`: data register selected, `CB1` on the rising edge, its interrupt
/// enabled.
const CB1_RISING_ARMED: u8 = 0x07;
/// The same on the falling edge.
const CB1_FALLING_ARMED: u8 = 0x05;
/// Data register selected, the falling edge, and the interrupt **not**
/// enabled.
const CB1_FALLING_QUIET: u8 = 0x04;

/// A machine with nothing but a monitor ROM of zeroes.
fn machine() -> Machine {
    Machine::new(&[0x00; MONITOR_LEN], &[0x00; MC6846_ROM_LEN])
}

/// Aims the pen and runs a whole frame, so that the vertical blank has fixed
/// the schedule the next frame will fire on.
fn aimed(at: Option<Point>, contact: bool) -> Machine {
    let mut m = machine();
    m.set_light_pen(at, contact);
    m.tick(CYCLES_PER_FRAME);
    m
}

/// The counter, both halves.
fn count(m: &mut Machine) -> u16 {
    (u16::from(m.read(COUNT_HI)) << 8) | u16::from(m.read(COUNT_LO))
}

/// Runs one frame a cycle at a time, and reports the frame cycle of every
/// pulse — noticed by `IRQB1`, and acknowledged by the read of port B so that
/// the next one can be told apart from it.
fn pulses(m: &mut Machine) -> Vec<u32> {
    m.write(CRB, CB1_RISING_ARMED);
    let _ = m.read(PRB);
    let mut at = Vec::new();
    for _ in 0..CYCLES_PER_FRAME {
        m.tick(1);
        if m.read(CRB) & IRQB1 != 0 {
            at.push(m.timing().cycle());
            let _ = m.read(PRB);
        }
    }
    at
}

/// Four pulses a frame, one scan line apart, around the line aimed at.
///
/// `set_lightpen_steps(3)` re-arms while `step < 3`, so steps 0, 1, 2 and 3
/// all fire — four, not three.
#[test]
fn a_pen_aimed_at_the_picture_fires_four_times_a_frame() {
    let mut m = aimed(Point::new(160, 100), false);
    m.write(COUNT_HI, 1);

    let at = pulses(&mut m);
    assert_eq!(at.len(), usize::from(PULSES_PER_FRAME), "four, not three");
    for pair in at.windows(2) {
        assert_eq!(
            pair[1] - pair[0],
            CYCLES_PER_LINE,
            "the pulses are one scan line apart"
        );
    }
}

/// A pen aimed at the border or off the screen is aimed at nothing, and a
/// photodetector aimed at nothing never sees a flash.
#[test]
fn a_pen_aimed_at_nothing_never_fires() {
    let mut m = aimed(None, false);
    m.write(COUNT_HI, 1);
    assert!(pulses(&mut m).is_empty());
}

/// The armed bit gates the pulse as well as the reading: `lightpen_step` is
/// wrapped in `if (m_lightpen)`.
#[test]
fn an_unarmed_pen_never_fires_however_well_aimed() {
    let mut m = aimed(Point::new(160, 100), true);
    assert!(pulses(&mut m).is_empty(), "nothing wrote bit 0 of $E7E4");
}

/// The reading holds still while the beam sweeps a whole frame past it — and
/// moves exactly four times, once per pulse, because the step is the vertical
/// offset it is computed with.
///
/// This is the half of the interface `m_lightpen` selects: the beam's counter
/// changes every cycle, the pen's does not.
#[test]
fn the_pen_holds_its_reading_while_the_beam_moves_on() {
    let (x, y) = (160_u16, 100_u16);
    let mut m = aimed(Point::new(x, y), false);
    m.write(COUNT_HI, 1);

    let mut seen = Vec::new();
    let mut beam_moved = 0;
    let mut previous_beam = None;
    for _ in 0..CYCLES_PER_FRAME {
        m.tick(1);
        let pen = count(&mut m);
        if seen.last() != Some(&pen) {
            seen.push(pen);
        }
        // The same clock, read the other way round, to show that the thing
        // holding still is the pen and not the machine.
        let beam = m.timing().position().count;
        if previous_beam.replace(beam) != Some(beam) {
            beam_moved += 1;
        }
    }

    assert_eq!(
        seen.len(),
        usize::from(PULSES_PER_FRAME),
        "one reading per pulse and no other change: {seen:?}"
    );
    for (step, reading) in seen.iter().enumerate() {
        let line = u32::from(y) + step as u32 - 1;
        assert_eq!(
            u32::from(*reading),
            line * 320 + u32::from(x) + DECAL,
            "step {step}"
        );
    }
    assert!(
        beam_moved > 1000,
        "the beam really was moving all that while: {beam_moved} changes"
    );
}

/// Bit 0 of `$E7E4` switches the counter between the two, and nothing else
/// does: not the other bits of that register, and not the other three
/// registers of the block.
#[test]
fn bit_zero_of_e7e4_is_the_only_thing_that_switches_the_counter() {
    let mut m = aimed(Point::new(8, 4), false);
    let beam = count(&mut m);

    m.write(COUNT_HI, 0x01);
    let pen = count(&mut m);
    assert_ne!(pen, beam, "armed, the counter answers from the pen");
    assert_eq!(u32::from(pen), 3 * 320 + 8 + DECAL, "step 0, so a line up");

    m.write(COUNT_HI, 0xFE);
    assert_eq!(
        count(&mut m),
        beam,
        "bit 0 clear disarms it, whatever else is"
    );

    m.write(COUNT_HI, 0xFF);
    assert_eq!(
        count(&mut m),
        pen,
        "and the other seven bits change nothing"
    );

    for register in [COUNT_LO, 0xE7E6, 0xE7E7] {
        m.write(register, 0x00);
        assert_eq!(
            count(&mut m),
            pen,
            "${register:04X} is not the switch and must not act like it"
        );
    }
}

/// The pulse is `cb1_w(1)` then `cb1_w(0)` — **both** edges, one after the
/// other — so the flag is set whichever edge the control register selects.
///
/// That is worth pinning rather than assuming: an implementation that raised
/// `CB1` and left it there would work for a program that armed the rising edge
/// and fail silently for one that armed the falling.
#[test]
fn either_edge_selection_sees_the_pulse() {
    for control in [CB1_RISING_ARMED, CB1_FALLING_ARMED, CB1_FALLING_QUIET] {
        let mut m = aimed(Point::new(160, 100), false);
        m.write(COUNT_HI, 1);
        m.write(CRB, control);
        let _ = m.read(PRB);

        let mut fired = false;
        for _ in 0..CYCLES_PER_FRAME {
            m.tick(1);
            if m.read(CRB) & IRQB1 != 0 {
                fired = true;
                break;
            }
        }
        assert!(fired, "with CRB = ${control:02X}");
    }
}

/// The flag is not the interrupt. `IRQB1` is set on the edge whatever the
/// enable bit says; what the enable decides is whether it reaches the CPU.
#[test]
fn the_enable_bit_gates_firq_and_the_read_of_port_b_puts_it_down() {
    let mut m = aimed(Point::new(160, 100), false);
    m.write(COUNT_HI, 1);
    m.write(CRB, CB1_FALLING_QUIET);
    let _ = m.read(PRB);

    let mut ticked = 0;
    while m.read(CRB) & IRQB1 == 0 {
        m.tick(1);
        ticked += 1;
        assert!(ticked < CYCLES_PER_FRAME, "no pulse in a whole frame");
    }
    assert!(
        !m.firq(),
        "the flag is set and the interrupt is not enabled"
    );

    m.write(CRB, CB1_FALLING_ARMED);
    assert!(m.firq(), "enabling it lets the standing flag through");

    let _ = m.read(PRB);
    assert!(
        !m.firq(),
        "and the read of the data register is what clears it"
    );
    assert_eq!(m.read(CRB) & IRQB1, 0);
}

/// The button is bit 1 of the MC6846's port, and it is an input: it reads back
/// only where the direction register leaves the pin alone.
///
/// `to7_timer_port_in` returns `2` for a pressed button, and MAME's `PORT`
/// macro is `(pdr & ddr) | (in & ~ddr)`.
#[test]
fn the_contact_reads_on_bit_one_of_the_mc6846_port() {
    let mut m = machine();
    m.write(0xE7C1, 0x38); // release the port's reset
    m.write(0xE7C2, 0x7D); // DDR: bits 1 and 7 are inputs

    assert_eq!(m.read(0xE7C3) & 0x02, 0x00, "not touching");
    m.set_light_pen(Point::new(0, 0), true);
    assert_eq!(m.read(0xE7C3) & 0x02, 0x02, "in contact");
    m.set_light_pen(None, true);
    assert_eq!(
        m.read(0xE7C3) & 0x02,
        0x02,
        "the button is the button wherever the pen is pointing"
    );

    m.write(0xE7C2, 0x7F); // now bit 1 is an output
    assert_eq!(
        m.read(0xE7C3) & 0x02,
        0x00,
        "an output pin ignores the world"
    );
}

/// End to end, through the CPU: a program arms `CB1`, unmasks `FIRQ`, and its
/// handler reads the counter — which is the shape of the monitor's own light
/// pen routine.
#[test]
fn the_pulse_reaches_the_cpu_as_firq_and_the_handler_reads_the_pen() {
    const PROGRAM: &str = r"
        org   $6000
        lds   #$7000
        lda   #$01          ; arm the pen: the gate array answers from it now
        sta   $E7E4
        lda   #$07          ; CRB: data selected, rising edge, CB1 enabled
        sta   $E7CB
        lda   $E7C9         ; and the read that clears a flag already set
        andcc #$BF          ; F down
ready:  bra   ready

handler:
        lda   $E7E4         ; the counter, while the pen holds it
        sta   $6F00
        lda   $E7E5
        sta   $6F01
        lda   $E7C9         ; THE acknowledgement
        rti
    ";

    let program = assemble(PROGRAM).unwrap_or_else(|e| panic!("{e}"));
    let handler = program.symbol("handler").expect("a handler");
    let mut monitor = [0x00; MONITOR_LEN];
    monitor[0x0FF6..0x0FF8].copy_from_slice(&handler.to_be_bytes());

    let mut machine = Machine::new(&monitor, &[0x00; MC6846_ROM_LEN]);
    machine.set_light_pen(Point::new(96, 50), true);
    program.load(&mut machine);

    let mut cpu = Cpu::new();
    cpu.pc = program.origin();
    let mut system = System::with_cpu(cpu, machine);

    let mut interrupts = 0;
    for _ in 0..200_000 {
        if system.step().expect("should not trap").kind == StepKind::Interrupt {
            interrupts += 1;
            if interrupts == 1 {
                break;
            }
        }
    }
    assert_eq!(interrupts, 1, "the pen's FIRQ never arrived");

    // Run the handler out.
    for _ in 0..6 {
        system.step().expect("should not trap");
    }
    let recorded =
        (u16::from(system.bus().peek(0x6F00)) << 8) | u16::from(system.bus().peek(0x6F01));

    // The first pulse of a frame is step 0, which reads a line above the aim.
    assert_eq!(
        u32::from(recorded),
        49 * 320 + 96 + DECAL,
        "the handler read the pen, not the beam"
    );
    assert!(!system.bus().firq(), "and acknowledged it on the way out");
}
