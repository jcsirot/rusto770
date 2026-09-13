//! Save states against a machine that is actually doing something.
//!
//! `snapshot.rs`' own tests cover the refusals a hand-damaged snapshot earns.
//! These take one off a machine in the middle of everything at once — a
//! program running, a timer counting, the 50 Hz `FIRQ` arriving, a tape
//! turning under the head, a key held and the light pen aimed — and check that
//! what comes back is that machine, and **keeps being** that machine.
//!
//! No ROM is needed: the monitor built here holds nothing but two vectors, and
//! the program lives in RAM, which is exactly the part a snapshot carries.

use asm6809::{Assembled, assemble};
use m6809::{Bus, StepKind};
use to7_core::cassette::Tape;
use to7_core::{
    Cartridge, Key, MC6846_ROM_LEN, MONITOR_LEN, Machine, Point, SnapshotError, System,
};

const MC6846_ROM: [u8; MC6846_ROM_LEN] = [0x00; MC6846_ROM_LEN];

/// Every peripheral a snapshot has to carry, set moving; then a spin that
/// counts what the cassette pin reads, while the frame handler counts frames.
const BUSY: &str = r"
        org   $8000
start:  lds   #$9F00
        lda   #$38          ; the MC6846's port out of reset
        sta   $E7C1
        lda   #$7D          ; bit 0 an output, bit 7 (the cassette) an input
        sta   $E7C2
        lda   #$01          ; the video page at offset $0000
        sta   $E7C3
        lda   #$AA
        sta   $4000
        clr   $E7C3         ; the other page
        lda   #$55
        sta   $4000
        lda   #$01          ; and back: not the page power-on shows
        sta   $E7C3
        lda   #$E7          ; DDRB $E7: RAM bank 2
        sta   $E7C9
        lda   #$C3
        sta   $A000
        lda   #$01          ; the timer, continuous, from $0100
        sta   $E7C6
        clr   $E7C7
        clr   $E7C5
        lda   #$01          ; the light pen armed
        sta   $E7E4
        lda   #$37          ; CRA: motor on, CA1 rising edge, its FIRQ enabled
        sta   $E7CA
        clr   $7000         ; ONES: the pin read 1
        clr   $7001         ; ZEROES: the pin read 0
        clr   $7002         ; FRAMES: the handler ran
        andcc #$BF          ; unmask FIRQ
spin:   lda   $E7C3
        anda  #$80
        beq   zero
        inc   $7000
        bra   spin
zero:   inc   $7001
        bra   spin

handler:
        pshs  a
        lda   $E7C8         ; the acknowledgement
        inc   $7002
        puls  a
        rti
";

const ONES: u16 = 0x7000;
const ZEROES: u16 = 0x7001;
const FRAMES: u16 = 0x7002;

/// A monitor ROM holding the `FIRQ` and `RESET` vectors and nothing else.
fn monitor(program: &Assembled) -> [u8; MONITOR_LEN] {
    let mut monitor = [0x00; MONITOR_LEN];
    let handler = program.symbol("handler").expect("a handler");
    let start = program.symbol("start").expect("a start");
    monitor[0x0FF6..0x0FF8].copy_from_slice(&handler.to_be_bytes());
    monitor[0x0FFE..0x1000].copy_from_slice(&start.to_be_bytes());
    monitor
}

/// A sync run, then all 256 bytes: long enough that the head is part-way in
/// when the snapshot is taken, and not a tape of one repeated level.
fn tape() -> Tape {
    let mut tape = Tape::new();
    tape.push_sync(64);
    tape.push_bytes(&(0u8..=255).collect::<Vec<_>>());
    tape
}

fn run(system: &mut System<Machine>, steps: usize) {
    for _ in 0..steps {
        system.step().expect("should not trap");
    }
}

/// The busy machine, part-way through everything, and the monitor it was built
/// with. Keys go down and come up along the way; `1` and shift are left down.
fn busy() -> (System<Machine>, [u8; MONITOR_LEN]) {
    let program = assemble(BUSY).unwrap_or_else(|e| panic!("{e}"));
    let monitor = monitor(&program);
    let mut machine = Machine::new(&monitor, &MC6846_ROM);
    program.load(&mut machine);
    machine.insert_cassette(tape());
    let mut system = System::new(machine);

    system.bus_mut().set_key(Key::A, true);
    system.bus_mut().set_light_pen(Point::new(160, 100), true);
    run(&mut system, 60_000);
    system.bus_mut().set_key(Key::A, false);
    system.bus_mut().set_key(Key::D1, true);
    system.bus_mut().set_key(Key::Shift, true);
    run(&mut system, 60_000);
    (system, monitor)
}

/// The snapshot is taken of a machine in a state worth taking. Without this,
/// every test below could pass on a machine that had done nothing.
#[test]
fn the_busy_machine_is_busy_with_everything() {
    let (system, _) = busy();
    let machine = system.bus();
    let cassette = machine.cassette().expect("a tape");
    assert!(cassette.motor(), "the motor turns");
    assert!(cassette.position_cycles() > 0, "the head has moved");
    assert!(
        cassette.position_cycles() < cassette.tape().duration_cycles(),
        "and the tape is not over"
    );
    assert!(machine.mc6846().started(), "the timer runs");
    assert!(machine.light_pen().armed());
    assert!(machine.keyboard().pressed(Key::D1));
    assert!(!machine.keyboard().pressed(Key::A));
    assert!(machine.peek(FRAMES) > 0, "the frame interrupt was taken");
    assert!(machine.peek(ONES) > 0 && machine.peek(ZEROES) > 0);
}

/// The round trip: a snapshot restored into a machine freshly built from the
/// same ROMs snapshots back to exactly itself.
#[test]
fn a_restored_machine_snapshots_back_to_the_snapshot_it_was_restored_from() {
    let (system, monitor) = busy();
    let taken = system.snapshot();

    let restored =
        System::restore(&monitor, &MC6846_ROM, None, taken.clone()).expect("the same ROMs");
    assert_eq!(restored.snapshot(), taken);
}

/// What the snapshot deliberately does not store, derived again: the window
/// shows the page the port selects, and the banked window the bank.
#[test]
fn the_video_window_and_the_ram_bank_come_back_where_they_were() {
    let (system, monitor) = busy();
    let restored =
        System::restore(&monitor, &MC6846_ROM, None, system.snapshot()).expect("the same ROMs");
    assert_eq!(
        restored.bus().peek(0x4000),
        0xAA,
        "the page at offset $0000, not the one power-on shows"
    );
    assert_eq!(restored.bus().peek(0xA000), 0xC3, "RAM bank 2");
}

/// Input state is state: a key held when the snapshot was taken is held when
/// it comes back, and the pen points where it pointed.
#[test]
fn held_keys_and_the_light_pen_survive_a_restore() {
    let (system, monitor) = busy();
    let restored =
        System::restore(&monitor, &MC6846_ROM, None, system.snapshot()).expect("the same ROMs");
    let machine = restored.bus();
    assert!(machine.keyboard().pressed(Key::D1));
    assert!(machine.keyboard().pressed(Key::Shift));
    assert!(
        !machine.keyboard().pressed(Key::A),
        "released before the snapshot"
    );
    assert_eq!(machine.light_pen().aimed_at(), Point::new(160, 100));
    assert!(machine.light_pen().contact());
}

/// The head resumes where it was, over the same tape — not rewound, which is
/// what inserting the same tape again would give.
#[test]
fn the_tape_resumes_under_the_head_where_it_was() {
    let (system, monitor) = busy();
    let original = system.bus().cassette().expect("a tape");
    let restored =
        System::restore(&monitor, &MC6846_ROM, None, system.snapshot()).expect("the same ROMs");
    let resumed = restored.bus().cassette().expect("still a tape");

    assert_eq!(resumed.position_cycles(), original.position_cycles());
    assert_ne!(resumed.position_cycles(), 0);
    assert_eq!(resumed.tape(), original.tape());
    assert_eq!(resumed.level(), original.level());
}

/// The test that proves a resumed machine *behaves* like one never
/// interrupted, rather than only matching it once: the original runs on, a
/// restored copy runs the same number of steps, and every step of the two
/// agrees — where the CPU was, what it cost, whether it was an interrupt —
/// and so does the whole state at the end.
#[test]
fn a_restored_machine_runs_on_exactly_as_the_original_does() {
    const STEPS: usize = 150_000;
    let (mut original, monitor) = busy();
    let taken = original.snapshot();
    let mut resumed = System::restore(&monitor, &MC6846_ROM, None, taken).expect("the same ROMs");

    let trace = |system: &mut System<Machine>| -> Vec<(u16, u64, StepKind)> {
        (0..STEPS)
            .map(|_| {
                let pc = system.cpu().pc;
                let step = system.step().expect("should not trap");
                (pc, system.cpu().cycles, step.kind)
            })
            .collect()
    };
    let (frames, ones, zeroes) = (
        original.bus().peek(FRAMES),
        original.bus().peek(ONES),
        original.bus().peek(ZEROES),
    );
    let expected = trace(&mut original);
    let actual = trace(&mut resumed);

    let first = expected.iter().zip(&actual).position(|(a, b)| a != b);
    assert_eq!(first, None, "the two runs part at that step");
    assert_eq!(resumed.snapshot(), original.snapshot());

    // And the stretch compared was not a quiet one: interrupts arrived and
    // the tape moved under the head while it ran.
    assert!(
        expected
            .iter()
            .any(|&(_, _, kind)| kind == StepKind::Interrupt),
        "no interrupt in the compared run"
    );
    assert_ne!(original.bus().peek(FRAMES), frames);
    assert_ne!(original.bus().peek(ONES), ones);
    assert_ne!(original.bus().peek(ZEROES), zeroes);
}

#[test]
fn a_snapshot_is_refused_against_a_different_monitor_rom() {
    let (system, monitor) = busy();
    let mut other = monitor;
    other[0] ^= 0xFF;
    assert_eq!(
        System::restore(&other, &MC6846_ROM, None, system.snapshot()).err(),
        Some(SnapshotError::Monitor)
    );
}

#[test]
fn a_snapshot_is_refused_against_a_different_mc6846_rom() {
    let (system, monitor) = busy();
    let mut other = MC6846_ROM;
    other[0x7FF] = 0x01;
    assert_eq!(
        System::restore(&monitor, &other, None, system.snapshot()).err(),
        Some(SnapshotError::Mc6846Rom)
    );
}

/// Two small cartridges that differ in one byte.
fn cartridges() -> (Cartridge, Cartridge) {
    let one = Cartridge::load(&[0x11; 0x100]).expect("one bank");
    let mut bytes = [0x11; 0x100];
    bytes[0xFF] = 0x12;
    (one, Cartridge::load(&bytes).expect("one bank"))
}

#[test]
fn a_snapshot_taken_with_a_cartridge_is_refused_without_it_or_with_another() {
    let (cartridge, other) = cartridges();
    let mut machine =
        Machine::with_cartridge(&[0; MONITOR_LEN], &MC6846_ROM, Some(cartridge.clone()));
    machine.write(0x6000, 0x42);
    let taken = System::new(machine).snapshot();

    assert_eq!(
        System::restore(&[0; MONITOR_LEN], &MC6846_ROM, None, taken.clone()).err(),
        Some(SnapshotError::CartridgeMissing)
    );
    assert_eq!(
        System::restore(&[0; MONITOR_LEN], &MC6846_ROM, Some(other), taken.clone()).err(),
        Some(SnapshotError::CartridgeDifferent)
    );
    let restored = System::restore(&[0; MONITOR_LEN], &MC6846_ROM, Some(cartridge), taken)
        .expect("the same cartridge");
    assert_eq!(restored.bus().peek(0x6000), 0x42);
}

#[test]
fn a_snapshot_taken_with_an_empty_slot_is_refused_with_a_cartridge_in_it() {
    let (cartridge, _) = cartridges();
    let taken = System::new(Machine::new(&[0; MONITOR_LEN], &MC6846_ROM)).snapshot();
    assert_eq!(
        System::restore(&[0; MONITOR_LEN], &MC6846_ROM, Some(cartridge), taken).err(),
        Some(SnapshotError::CartridgeUnexpected)
    );
}
