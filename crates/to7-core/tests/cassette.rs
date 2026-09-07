//! The cassette against the machine it is plugged into.
//!
//! `cassette.rs`' own tests cover the signal — the framing, the two bursts,
//! the demodulation window and the round trip through them. These cover the
//! **wiring**: the motor line coming off the system PIA's `CA2`, the head
//! that only moves while it is on, and the demodulated bit arriving on bit 7
//! of the MC6846's port, which is the only thing a program can see of any of
//! it.
//!
//! Everything is driven the way the monitor would drive it — through
//! [`Bus`] writes to the PIA's registers at `$E7C8-$E7CB` and reads of the
//! MC6846's port at `$E7C3` — rather than by calling the peripherals
//! directly, because the addresses and the crossed register select are part
//! of what is being checked.
//!
//! The wiring is transcribed from `thomson.cpp` (`ca2_handler().set(
//! FUNC(thomson_state::to7_set_cassette_motor))` and the MC6846's port input
//! callback) and `thomson_m.cpp` (`to7_set_cassette_motor`,
//! `to7_timer_port_in`), and cited where it is used.

use to7_core::cassette::{Tape, UNITS_PER_BIT, UNITS_PER_CYCLE};
use to7_core::{Clocked, MC6846_ROM_LEN, MONITOR_LEN, Machine};

use m6809::Bus;

/// The MC6846's peripheral data register, where the cassette input arrives.
const PDR: u16 = 0xE7C3;
/// Its data direction register. The monitor writes `$7D`, which leaves bit 7
/// an input; a test that wants to read the pin has to do the same.
const DDR: u16 = 0xE7C2;
/// Its peripheral control register. Bit 7 holds the port in reset at
/// power-on, and until it is cleared no write to `DDR` does anything.
const PCR: u16 = 0xE7C1;

/// The system PIA's control register A, which is where `CA2` is configured.
/// The TO7/70 wires the two select lines crossed over, so `CRA` is at
/// `$E7CA`.
const CRA: u16 = 0xE7CA;

/// `CRA`: `CA2` an output in set/reset mode, driven **low** — and low is a
/// running motor, because `to7_set_cassette_motor` is
/// `state ? DISABLED : ENABLED`.
const MOTOR_ON: u8 = 0x34;
/// The same with the level bit set: `CA2` high, motor stopped.
const MOTOR_OFF: u8 = 0x3C;

/// Bit 7 of the MC6846's port: the cassette reader's demodulated output.
const CASSETTE_INPUT: u8 = 0x80;

/// A machine with ROMs of zeroes and a tape in the reader.
///
/// The port's reset bit is cleared and its direction register set the way the
/// monitor's boot sets it, `PCR = $38` then `DDR = $7D`, so that bit 7 is an
/// input and can be read at all.
fn with_tape(tape: Tape) -> Machine {
    let mut machine = Machine::new(&[0x00; MONITOR_LEN], &[0x00; MC6846_ROM_LEN]);
    machine.write(PCR, 0x38);
    machine.write(DDR, 0x7D);
    machine.insert_cassette(tape);
    machine
}

/// A tape of one synchronisation run and then two bytes.
fn two_bytes() -> Tape {
    let mut tape = Tape::new();
    tape.push_sync(64);
    tape.push_bytes(&[0x01, 0x3C]);
    tape
}

/// What bit 7 of the port reads.
fn pin(machine: &mut Machine) -> bool {
    machine.read(PDR) & CASSETTE_INPUT != 0
}

/// How many cycles of tape one bit is, rounded down. Not a whole number —
/// 1111.1 — which is why the machine counts in the cassette module's own unit
/// and this is only used to step a test forward.
const CYCLES_PER_BIT: u32 = (UNITS_PER_BIT / UNITS_PER_CYCLE) as u32;

/// An empty reader drives nothing: `to7_get_cassette` returns 0 when the
/// cassette does not exist, and that is not the same as a stopped tape, which
/// reads 1.
#[test]
fn a_machine_with_no_cassette_reads_the_pin_low() {
    let mut machine = Machine::new(&[0x00; MONITOR_LEN], &[0x00; MC6846_ROM_LEN]);
    machine.write(PCR, 0x38);
    machine.write(DDR, 0x7D);
    assert!(!pin(&mut machine));

    machine.insert_cassette(two_bytes());
    assert!(pin(&mut machine), "a stopped tape reads 1, not 0");

    machine.eject_cassette();
    assert!(!pin(&mut machine));
}

/// The whole point of the motor line: a tape put in long before anything asks
/// for it is still at its first bit when the motor finally starts.
///
/// A million cycles is a second of machine time, nine hundred bits of tape —
/// the first byte would be long gone if the head moved.
#[test]
fn the_head_does_not_move_until_ca2_says_so() {
    let mut machine = with_tape(two_bytes());

    machine.tick(1_000_000);
    assert_eq!(machine.cassette().unwrap().position_cycles(), 0);
    assert!(!machine.cassette().unwrap().motor(), "CA2 is high at reset");

    machine.write(CRA, MOTOR_ON);
    machine.tick(1_000);
    assert!(machine.cassette().unwrap().motor());
    assert_eq!(machine.cassette().unwrap().position_cycles(), 1_000);

    machine.write(CRA, MOTOR_OFF);
    machine.tick(1_000_000);
    assert_eq!(
        machine.cassette().unwrap().position_cycles(),
        1_000,
        "stopped where it was, and it stayed there"
    );
}

/// `CA2` left as an input — which is what a PIA out of reset has — is pulled
/// up, and a pulled-up motor line is a stopped motor.
#[test]
fn a_ca2_that_was_never_configured_leaves_the_motor_off() {
    let mut machine = with_tape(two_bytes());
    machine.tick(1_000);
    assert!(!machine.cassette().unwrap().motor());

    // Configured as an output and then handed back to the world: the pull-up
    // takes over again and the tape stops.
    machine.write(CRA, MOTOR_ON);
    machine.tick(1_000);
    assert!(machine.cassette().unwrap().motor());
    machine.write(CRA, 0x04);
    machine.tick(1_000);
    assert!(!machine.cassette().unwrap().motor());
}

/// The pin follows the tape once the motor is running: a synchronisation run
/// reads 1, and the first byte's start bit reads 0.
#[test]
fn the_pin_carries_the_tape_once_the_motor_runs() {
    let mut machine = with_tape(two_bytes());
    machine.write(CRA, MOTOR_ON);

    // Somewhere inside the 64-bit synchronisation run.
    machine.tick(32 * CYCLES_PER_BIT);
    assert!(pin(&mut machine), "a run of 1 bits");

    // And on into the first byte's start bit, which is a 0. The run is 64
    // bits, so this lands a fifth of a bit past its start — inside the margin
    // `cassette.rs` measures.
    machine.tick(32 * CYCLES_PER_BIT + CYCLES_PER_BIT / 5);
    assert!(!pin(&mut machine), "the start bit");
}

/// Stopping the motor mid-tape lifts the pin whatever is under the head, and
/// starting it again picks up where it left off rather than rewinding.
#[test]
fn a_stopped_motor_lifts_the_pin_without_losing_the_place() {
    let mut machine = with_tape(two_bytes());
    machine.write(CRA, MOTOR_ON);
    machine.tick(64 * CYCLES_PER_BIT + CYCLES_PER_BIT / 5);
    assert!(!pin(&mut machine), "the start bit, under the head");

    machine.write(CRA, MOTOR_OFF);
    machine.tick(4);
    assert!(pin(&mut machine), "stopped, the pin is high");
    let stopped_at = machine.cassette().unwrap().position_cycles();

    machine.write(CRA, MOTOR_ON);
    machine.tick(4);
    assert_eq!(
        machine.cassette().unwrap().position_cycles(),
        stopped_at + 4
    );
    assert!(!pin(&mut machine), "and the same start bit is still there");
}

/// The tape is not the only thing on that port: the light pen's button is bit
/// 1 of the same register, and the two must not disturb each other.
#[test]
fn the_pen_button_and_the_cassette_share_the_port_without_colliding() {
    const PEN_BUTTON: u8 = 0x02;

    let mut machine = with_tape(two_bytes());
    machine.set_light_pen(None, true);
    assert_eq!(
        machine.read(PDR) & (CASSETTE_INPUT | PEN_BUTTON),
        CASSETTE_INPUT | PEN_BUTTON,
        "the button down and the motor stopped"
    );

    machine.set_light_pen(None, false);
    assert_eq!(
        machine.read(PDR) & (CASSETTE_INPUT | PEN_BUTTON),
        CASSETTE_INPUT
    );
}

/// A whole byte read off the pin by stepping the machine, which is the
/// smallest thing that says the three layers are connected: the PIA starts the
/// motor, the head moves with the clock, and the port answers the demodulated
/// bit.
///
/// The reader here is the crudest one that can work — find the start bit,
/// then take one sample a bit apart from it — and it is deliberately not the
/// ROM's: what is being checked is the wiring, not the monitor.
#[test]
fn a_byte_comes_back_off_the_pin_a_bit_at_a_time() {
    let mut tape = Tape::new();
    tape.push_sync(16);
    tape.push_byte(0x96);
    let mut machine = with_tape(tape);
    machine.write(CRA, MOTOR_ON);

    // Wait for the start bit's falling edge, a tenth of a bit at a time.
    let step = CYCLES_PER_BIT / 10;
    let mut waited = 0;
    while pin(&mut machine) {
        machine.tick(step);
        waited += 1;
        assert!(waited < 400, "no start bit ever arrived");
    }

    // The demodulation window looks forward, so the edge leads the bit it
    // belongs to; a tenth of a bit past it is safely inside the start bit.
    machine.tick(step);
    let mut byte = 0u8;
    for bit in 0..8 {
        machine.tick(CYCLES_PER_BIT);
        if pin(&mut machine) {
            byte |= 1 << bit;
        }
    }
    assert_eq!(byte, 0x96);
}
