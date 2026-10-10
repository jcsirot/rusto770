//! The speaker, end to end: a program writes the chips, the machine reads the
//! pins every tick, and samples come out of [`Machine::drain_sound`].
//!
//! `sound.rs`'s own tests prove the arithmetic against levels handed to it.
//! These prove the wiring — that `CP2` reaches the buzzer, that port B reaches
//! the DAC through its direction register, and that nothing is produced
//! unless a frontend asks — with real programs on the real chips.
//!
//! No ROM is needed: the programs run from RAM and take no interrupt.

use asm6809::assemble;
use to7_core::{MC6846_ROM_LEN, MONITOR_LEN, Machine, System};

/// The rate every test asks for.
const RATE: u32 = 48_000;

/// Assembles `source` into a machine with blank ROMs, with `PC` at its start.
fn load(source: &str) -> System<Machine> {
    let program = assemble(source).unwrap_or_else(|e| panic!("{e}"));
    let mut machine = Machine::new(&[0x00; MONITOR_LEN], &[0x00; MC6846_ROM_LEN]);
    program.load(&mut machine);

    let mut cpu = m6809::Cpu::new();
    cpu.pc = program.origin();
    System::with_cpu(cpu, machine)
}

/// Runs until the CPU has spent at least `cycles` more.
fn run(system: &mut System<Machine>, cycles: u64) {
    let end = system.cpu().cycles + cycles;
    while system.cpu().cycles < end {
        system.step().expect("should not trap");
    }
}

/// Runs until `PC` reaches the program's `ready` label.
fn run_to_ready(system: &mut System<Machine>, source: &str) {
    let ready = assemble(source)
        .unwrap_or_else(|e| panic!("{e}"))
        .symbol("ready")
        .expect("the program marks `ready`");
    for _ in 0..100 {
        if system.cpu().pc == ready {
            return;
        }
        system.step().expect("should not trap");
    }
    panic!("never reached `ready`, stopped at {:#06X}", system.cpu().pc);
}

/// A count of samples or of edges as a float. A second's worth is tens of
/// thousands: well inside a `u32`, and so exact in an `f64`.
fn count(n: usize) -> f64 {
    f64::from(u32::try_from(n).expect("a count this small fits a u32"))
}

/// How many times round the delay loop, per half-period.
const DELAY: u32 = 97;

/// A square wave on the buzzer: `PCR` alternates between `$38` and `$30`,
/// which is `CP2` as a direct output at bit 3's level.
///
/// From one `STA` to the next is `5 + 2 + 5 × DELAY + 2 + 3` cycles:
/// 497 with a delay of 97, so a period of 994 cycles.
const BUZZER: &str = r"
        org   $6000
        orcc  #$50          ; no interrupt, ever
        lda   #$38          ; PCR: CP2 a direct output, high
loop:   sta   $E7C1         ; 5 cycles; CP2 follows bit 3
        ldb   #97           ; 2
delay:  decb                ; 2
        bne   delay         ; 3
        eora  #$08          ; 2: the other level next time
        bra   loop          ; 3
";

/// Puts the game PIA's port B in the direction `DDRB` says, then writes the
/// DAC's full scale to it.
///
/// The select lines are crossed on this machine: `$E7CD` is port B or
/// `DDRB`, and `$E7CF` is `CRB`, whose bit 2 chooses between the two.
fn dac_program(ddrb: u8) -> String {
    format!(
        r"
        org   $6000
        orcc  #$50
        clr   $E7CF         ; CRB: DDRB selected
        lda   #${ddrb:02X}
        sta   $E7CD         ; DDRB
        lda   #$04
        sta   $E7CF         ; CRB: port B selected
        lda   #$3F
        sta   $E7CD         ; the DAC at full scale, if the pins drive it
ready:  bra   ready
"
    )
}

/// A machine nobody listens to keeps nothing: the tools and the comparators
/// run for millions of cycles and never drain a sample.
#[test]
fn a_machine_makes_no_samples_until_it_is_asked_to() {
    let mut system = load(BUZZER);

    run(&mut system, 100_000);

    assert_eq!(system.bus_mut().drain_sound().count(), 0);
}

/// The buzzer program, a second of it: as many samples as a second holds at
/// the rate asked for, a tone at the pitch the loop's cycle count says, and
/// the buzzer high half the time — which is a quarter of full scale, since
/// the buzzer is half the mix.
#[test]
fn toggling_cp2_plays_the_note_the_loop_counts_out() {
    let mut system = load(BUZZER);
    system.bus_mut().enable_sound(RATE);

    run(&mut system, 1_000_000);
    let cycles = system.cpu().cycles;
    let samples: Vec<f32> = system.bus_mut().drain_sound().collect();

    assert_eq!(
        samples.len() as u64,
        cycles * u64::from(RATE) / 1_000_000,
        "every cycle the CPU spent is in a sample"
    );

    // Where the wave rises through the middle of its swing.
    let rising: Vec<usize> = samples
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] < 0.25 && pair[1] >= 0.25)
        .map(|(i, _)| i + 1)
        .collect();
    let periods = count(rising.len() - 1);
    let span = count(rising[rising.len() - 1] - rising[0]) / f64::from(RATE);
    let measured = periods / span;
    let expected = 1_000_000.0 / f64::from(2 * (12 + 5 * DELAY));
    assert!(
        (measured - expected).abs() < 0.1,
        "{measured} Hz against {expected} Hz"
    );

    let mean = samples.iter().map(|&s| f64::from(s)).sum::<f64>() / count(samples.len());
    assert!((mean - 0.25).abs() < 1e-3, "a mean of {mean}");
}

/// The DAC at full scale, alone, is half the mix. Sound is turned on only
/// once the program has written it, so the very first sample also checks
/// that [`Machine::enable_sound`] starts from the level the pins are at and
/// not from silence.
#[allow(clippy::float_cmp)]
#[test]
fn port_b_drives_the_dac_through_its_output_pins() {
    let source = dac_program(0xFF);
    let mut system = load(&source);
    run_to_ready(&mut system, &source);
    system.bus_mut().enable_sound(RATE);

    run(&mut system, 10_000);
    let samples: Vec<f32> = system.bus_mut().drain_sound().collect();

    assert!(!samples.is_empty());
    assert!(
        samples.iter().all(|&s| s == 0.5),
        "the first samples are {:?}",
        &samples[..4]
    );
}

/// The same write with port B left as inputs: a pin that is an input drives
/// nothing, so the DAC sees nothing, whatever the data register holds.
#[allow(clippy::float_cmp)]
#[test]
fn a_port_b_left_as_inputs_drives_no_dac() {
    let source = dac_program(0x00);
    let mut system = load(&source);
    run_to_ready(&mut system, &source);
    system.bus_mut().enable_sound(RATE);

    run(&mut system, 10_000);
    let samples: Vec<f32> = system.bus_mut().drain_sound().collect();

    assert!(!samples.is_empty());
    assert!(samples.iter().all(|&s| s == 0.0));
}
