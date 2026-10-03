//! The probe programs, run on `to7-core` alone.
//!
//! **Is the instrument working before anything is blamed on the machine?** A
//! probe that recorded nothing, or that recorded twelve copies of one sample,
//! would produce a comparison against MAME that fails for a reason having
//! nothing to do with the hardware. So the shape of what comes back is checked
//! here, without MAME and — for the polling probe — without any ROM at all.
//!
//! # What needs a ROM and what does not
//!
//! `init-edges` asks the video device directly and never leaves its own
//! program, so a monitor of zeroes will do: `PC` is set past it either way.
//! `firq-edges` takes an interrupt, and the vector table is in the monitor, so
//! it needs a monitor that carries the indirection. The test builds a
//! synthetic one holding exactly `JMP [$6023]` at `$FB6B` — and a second test,
//! gated on the romset being present, checks that the **real** monitor carries
//! it too. Without that second half the first would be testing a fiction.
//!
//! # The comparison against MAME
//!
//! An integration test like `boot_score.rs`: it needs the ROMs and a capture,
//! neither of which is in this repository, so it skips with a message saying
//! what is missing and how to produce it.

use std::path::{Path, PathBuf};

use to7_dev_tools::probe::{
    self, CASSETTE_BITS, FIRQ_EDGES, INIT_EDGES, KEYBOARD_1, KEYBOARD_E, KEYBOARD_N,
    KEYBOARD_SHIFT, Probe,
};
use to7_files::romset::{self, Roms};

/// The repository root, from this crate's manifest.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the workspace root is two levels up from this crate")
}

/// ROMs of zeroes, for a probe that never executes one.
fn blank() -> Roms {
    Roms {
        monitor: [0; to7_core::MONITOR_LEN],
        mc6846: [0; to7_core::MC6846_ROM_LEN],
    }
}

/// ROMs whose monitor carries the FIRQ indirection and nothing else.
fn with_indirection() -> Roms {
    let mut roms = blank();
    let at = |addr: u16| usize::from(addr) - 0xF000;
    roms.monitor[at(0xFFF6)] = (probe::MONITOR_FIRQ_HANDLER >> 8) as u8;
    roms.monitor[at(0xFFF6) + 1] = probe::MONITOR_FIRQ_HANDLER as u8;
    let handler = at(probe::MONITOR_FIRQ_HANDLER);
    roms.monitor[handler..handler + 4].copy_from_slice(&probe::MONITOR_FIRQ_INDIRECTION);
    roms
}

/// A run that reached its spin, or a panic saying why it did not.
fn run(probe: &Probe, roms: &Roms) -> probe::Ran {
    let ran = probe::run(probe, roms).unwrap_or_else(|e| panic!("{}: {e}", probe.name));
    assert_eq!(
        ran.trap,
        None,
        "{}: {}",
        probe.name,
        probe::report(probe, &ran)
    );
    assert!(
        ran.halted,
        "{} never reached its spin:\n{}",
        probe.name,
        probe::report(probe, &ran)
    );
    ran
}

/// Where the beam counter's high half was read, per sample: the frame cycle
/// each sample was taken at, on our clock.
fn sampled_at(ran: &probe::Ran) -> Vec<u32> {
    ran.accesses
        .iter()
        .filter(|a| a.addr == 0xE7E4)
        .map(|a| a.frame_cycle)
        .collect()
}

/// The cycle, on the CPU's own counter, of each sample.
fn sampled_on(ran: &probe::Ran) -> Vec<u64> {
    ran.accesses
        .iter()
        .filter(|a| a.addr == 0xE7E4)
        .map(|a| a.cycles)
        .collect()
}

// ============================================== the instrument itself

/// Twelve samples, the levels alternating, and every one taken inside a
/// frame. A probe that stopped early or recorded the same edge twice fails
/// here rather than in a comparison against MAME.
#[test]
fn the_polling_probe_records_twelve_alternating_transitions() {
    let ran = run(&INIT_EDGES, &blank());
    let samples = probe::samples(&ran.buffer);

    assert_eq!(samples.len(), INIT_EDGES.samples);
    assert_eq!(ran.interrupts, 0, "this probe arms nothing");
    for (i, sample) in samples.iter().enumerate() {
        assert_eq!(
            sample.high(),
            i % 2 == 0,
            "sample {i} is on the wrong edge:\n{}",
            probe::report(&INIT_EDGES, &ran)
        );
    }

    for at in sampled_at(&ran) {
        assert!(at < to7_core::frame::CYCLES_PER_FRAME, "cycle {at}");
    }
}

/// The whole point of running for several frames: an error of a whole frame
/// cannot hide in a single period. Two samples of the same edge are one frame
/// apart, and two of opposite edges are the distance between the two edges —
/// both to within the eight-cycle poll loop.
#[test]
fn the_polled_edges_repeat_a_frame_apart() {
    let ran = run(&INIT_EDGES, &blank());
    let on = sampled_on(&ran);

    // The register's INIT is true across the active area, so a rise of the
    // bit is `gpl` wrapping to zero and a fall is it reaching the threshold.
    let active = u64::from(to7_core::frame::INIT_RISES - to7_core::frame::INIT_FALLS);
    let frame = u64::from(to7_core::frame::CYCLES_PER_FRAME);
    let slack = 16;

    for i in 1..on.len() {
        let gap = on[i] - on[i - 1];
        let expected = if i % 2 == 1 { active } else { frame - active };
        assert!(
            gap.abs_diff(expected) <= slack,
            "samples {} to {i} are {gap} cycles apart, not {expected}:\n{}",
            i - 1,
            probe::report(&INIT_EDGES, &ran)
        );
    }

    for i in 2..on.len() {
        let gap = on[i] - on[i - 2];
        assert!(
            gap.abs_diff(frame) <= slack,
            "the same edge two frames running is {gap} cycles apart, not {frame}"
        );
    }
}

/// The interrupt path, end to end: twelve FIRQs taken, the handler alternating
/// the edge it asks for, and the run leaving its spin by rewriting a
/// three-byte frame.
#[test]
fn the_interrupt_probe_takes_twelve_firqs_on_alternating_edges() {
    let ran = run(&FIRQ_EDGES, &with_indirection());
    let samples = probe::samples(&ran.buffer);

    assert_eq!(samples.len(), FIRQ_EDGES.samples);
    assert_eq!(
        ran.interrupts,
        FIRQ_EDGES.samples,
        "one interrupt per sample:\n{}",
        probe::report(&FIRQ_EDGES, &ran)
    );

    for (i, sample) in samples.iter().enumerate() {
        assert!(
            sample.high(),
            "sample {i} was recorded with IRQA1 clear:\n{}",
            probe::report(&FIRQ_EDGES, &ran)
        );
        let rising = sample.status & probe::CRA_RISING_EDGE != 0;
        assert_eq!(
            rising,
            i % 2 == 1,
            "sample {i} was taken on the wrong edge of CA1:\n{}",
            probe::report(&FIRQ_EDGES, &ran)
        );
    }
}

/// The same frame arithmetic as the polling probe, and sharper: the spin is
/// three cycles, so an edge is located to within three.
#[test]
fn the_interrupt_edges_repeat_a_frame_apart() {
    let ran = run(&FIRQ_EDGES, &with_indirection());
    let on = sampled_on(&ran);
    let frame = u64::from(to7_core::frame::CYCLES_PER_FRAME);

    for i in 2..on.len() {
        let gap = on[i] - on[i - 2];
        assert!(
            gap.abs_diff(frame) <= 4,
            "the same edge two frames running is {gap} cycles apart, not {frame}:\n{}",
            probe::report(&FIRQ_EDGES, &ran)
        );
    }
}

/// The two probes see the same two instants from opposite sides — one polls
/// the register bit, the other is woken by the wire — and that is what pins
/// the inversion `to7_core::frame`'s module docs argue about. If the wire and
/// the register ever stopped being complements, these two lists would drift
/// apart.
#[test]
fn the_wire_and_the_register_change_at_the_same_two_instants() {
    let polled = run(&INIT_EDGES, &blank());
    let woken = run(&FIRQ_EDGES, &with_indirection());

    // Both lists are frame cycles, so a probe's latency is the only
    // difference: the poll loop reacts within eight cycles, the interrupt
    // sequence takes a fixed thirty-odd. Comparing them modulo the frame is
    // what makes the two instants comparable at all.
    let mut theirs: Vec<u32> = sampled_at(&woken);
    theirs.sort_unstable();
    for at in sampled_at(&polled) {
        let near = theirs
            .iter()
            .any(|other| at.abs_diff(*other) <= 64 || at.abs_diff(*other) >= 19_904);
        assert!(
            near,
            "the register changed at frame cycle {at}, and no interrupt \
             happened near it: {theirs:?}"
        );
    }
}

// ============================================== the keyboard, and its wait

/// The program, run on `to7-core` alone with a key held: four scans, all
/// the same, and the key exactly where the matrix says it is.
#[test]
fn the_keyboard_probe_records_the_key_it_is_given() {
    for probe in [KEYBOARD_1, KEYBOARD_E, KEYBOARD_N, KEYBOARD_SHIFT] {
        let ran = probe::run(&probe, &blank()).expect("runs without a ROM");
        assert!(ran.halted, "{}: never reached its spin", probe.name);
        assert!(ran.trap.is_none(), "{}: {:?}", probe.name, ran.trap);
        assert!(
            !probe::timed_out(&ran.buffer),
            "{}: nothing recorded",
            probe.name
        );

        let recorded = probe::scans(&ran.buffer);
        assert_eq!(recorded.len(), probe::SCANS_RECORDED, "{}", probe.name);
        assert!(
            recorded.iter().all(|scan| scan == &recorded[0]),
            "{}: the four scans are not identical: {recorded:02X?}",
            probe.name
        );

        let entry = probe.hold.expect("a keyboard probe holds a key").entry();
        let probe::Reading::One(m) = probe::measure(&recorded[0]) else {
            panic!("{}: not one key in one row: {recorded:02X?}", probe.name);
        };
        assert_eq!(m.idle, to7_core::keyboard::IDLE, "{}", probe.name);
        assert_eq!(m.row_if_inverted(), entry.row, "{}", probe.name);
        assert_eq!(m.bit, entry.bit, "{}", probe.name);
        assert!(m.active_low, "{}", probe.name);
    }
}

/// And with no key held it records nothing at all. This is the property
/// the whole comparison rests on: the idle scans stay out of the buffer,
/// so both machines' buffers begin at the same place however long they
/// waited.
#[test]
fn the_keyboard_probe_records_nothing_while_the_matrix_is_idle() {
    let idle = Probe {
        hold: None,
        // Far more than a scan and far less than the program's own
        // timeout: what is being asked is what the buffer holds while the
        // wait is still going on.
        max_cycles: 1_000_000,
        ..KEYBOARD_1
    };
    let ran = probe::run(&idle, &blank()).expect("runs without a ROM");
    assert!(!ran.halted, "it should still be waiting");
    assert!(
        probe::timed_out(&ran.buffer),
        "an idle scan reached the buffer: {:02X?}",
        ran.buffer
    );
}

/// A key that arrives late is recorded from the scan that catches it, and
/// the buffer is the same as if it had been down all along — which is what
/// makes MAME's human and our field comparable.
#[test]
fn a_key_pressed_late_gives_the_same_buffer_as_one_held_from_the_start() {
    let held = run(&KEYBOARD_1, &blank());
    let late = probe::run_pressing_at(&KEYBOARD_1, &blank(), 20_000).expect("runs");
    assert!(late.halted && !probe::timed_out(&late.buffer));
    assert_eq!(held.buffer, late.buffer);
    assert!(
        late.cycles > held.cycles,
        "the late run should have waited longer"
    );
}

// ============================================== the ROM's half of the story

/// The real monitor carries the indirection the synthetic one above pretends
/// to. Without this the interrupt probe would be testing a machine of its own
/// invention.
#[test]
fn the_real_monitor_jumps_through_the_ram_vector() {
    let path = root().join("roms/to770.zip");
    if !path.exists() {
        eprintln!(
            "skipped: no romset at {} — see roms/README.md",
            path.display()
        );
        return;
    }
    let roms = romset::load(&path).expect("the romset loads");
    probe::check_indirection(&roms.monitor).expect("the monitor jumps through $6023");
}

// ============================================== against MAME

// ============================================== the cassette probe

/// The runs of equal level a buffer holds, as (level, width) pairs.
fn runs(buffer: &[u8]) -> Vec<(bool, usize)> {
    let mut runs: Vec<(bool, usize)> = Vec::new();
    for level in probe::cassette_levels(buffer) {
        match runs.last_mut() {
            Some((last, n)) if *last == level => *n += 1,
            _ => runs.push((level, 1)),
        }
    }
    runs
}

/// A buffer of `n` samples built from runs, for the comparison tests.
fn packed(levels: &[bool]) -> Vec<u8> {
    levels
        .chunks(8)
        .map(|c| {
            c.iter()
                .enumerate()
                .fold(0u8, |b, (i, &l)| b | (u8::from(l) << (7 - i)))
        })
        .collect()
}

/// The instrument, before anything is asked of MAME: the probe starts the
/// motor, waits out the synchronisation run and comes back with the framing
/// of the tape's first bytes.
///
/// What it must show is the shape of a byte on tape — a start bit low, then
/// ten high, then the next start bit — sampled eight times a bit. So the
/// long runs have to be multiples of eight, give or take the sample that
/// lands on an edge. A probe that recorded a flat line, or noise, fails here
/// rather than in a comparison.
#[test]
fn the_cassette_probe_records_the_framing_of_the_tape() {
    let ran = run(&CASSETTE_BITS, &blank());
    let runs = runs(&ran.buffer);

    assert!(
        runs.len() >= 6,
        "a flat line is not a tape:\n{}",
        probe::report(&CASSETTE_BITS, &ran)
    );
    // The wide runs are whole bits: a start bit is one bit low, and the eight
    // data bits and two stop bits of an $FF filler byte are eleven high in a
    // row.
    //
    // Three samples of slack, not one, and the reason is worth knowing. The
    // demodulation window looks *forward* over slightly more than a bit, so
    // it goes high before the high bit it is reading begins and comes down
    // before the low one does — the two edges do not move by the same amount,
    // and the effect is that high runs come back a couple of samples long and
    // low runs a couple short. MAME's trace shows the same lopsided widths,
    // which is the point: what has to be a whole number of bits is the tape,
    // not the demodulator's opinion of it.
    // The samples around the edge the program was waiting for are the
    // demodulator's own wobble at its threshold — the one place a sample is
    // taken right where the decision is being made. The measurement starts at
    // the first whole bit after it.
    let first_whole = runs.iter().position(|(_, n)| *n >= 8).unwrap_or(runs.len());
    for (level, width) in runs.iter().skip(first_whole).filter(|(_, n)| *n > 4) {
        // In cycles, so that nothing here is a float: a sample is 138 cycles
        // of the probe's loop and a bit of tape is 1111.
        let cycles = width * 138;
        let bits = (cycles + 1111 / 2) / 1111;
        assert!(
            cycles.abs_diff(bits * 1111) <= 3 * 138,
            "a run of {width} samples at level {level} is {bits} bits and not a whole number \
             of them:\n{}",
            probe::report(&CASSETTE_BITS, &ran)
        );
    }
}

/// The verdict a cassette comparison reaches, on two traces made up for the
/// purpose.
///
/// The tolerance is the point: an edge one sample out is two demodulators
/// disagreeing about where it fell, and a level wrong in the middle of a run
/// is a disagreement about the tape. The first must pass and the second must
/// fail, or the comparison says nothing.
#[test]
fn a_cassette_comparison_forgives_a_shifted_edge_and_not_a_wrong_level() {
    let mut ours = vec![false; 64];
    ours[16..48].iter_mut().for_each(|l| *l = true);

    // The same trace with both edges a sample later.
    let mut shifted = vec![false; 64];
    shifted[17..49].iter_mut().for_each(|l| *l = true);
    let c = probe::compare(&CASSETTE_BITS, &packed(&ours), &packed(&shifted));
    assert!(c.agrees(), "an edge a sample out is not a disagreement");
    assert_eq!(c.edge_local, 2, "one sample at each of the two edges");

    // And ours with one sample flipped in the middle of MAME's run. The flip
    // makes two edges of its own, which is exactly why the guard is drawn
    // around MAME's transitions and not around both: a guard that counted
    // ours would excuse the very thing it is looking for.
    let mut flipped = ours.clone();
    flipped[32] = false;
    let c = probe::compare(&CASSETTE_BITS, &packed(&flipped), &packed(&ours));
    assert!(
        !c.agrees(),
        "a level wrong away from an edge is a disagreement"
    );
    assert_eq!(c.differing, 1);
    assert_eq!(c.first, Some((32, 0, 1)));
}

/// Every byte our machine recorded equals every byte MAME's did, bar the
/// differences that have been looked at and declared.
///
/// Both sides ran the same instructions, so this is exact: any difference at
/// all is a real difference in the machine. `probe::KNOWN_DIVERGENCES` is
/// where the ones that have been decided about live, and an entry there is
/// not a pass — it names one byte of every sample and exactly what ours must
/// be, so a divergence that spread, moved or went away fails here.
#[test]
fn the_probes_agree_with_mame_byte_for_byte() {
    let romset = root().join("roms/to770.zip");
    if !romset.exists() {
        eprintln!(
            "skipped: no romset at {} — see roms/README.md",
            romset.display()
        );
        return;
    }
    let roms = romset::load(&romset).expect("the romset loads");

    let mut ran_any = false;
    for probe in probe::PROBES {
        let dump = root().join("work").join(probe::dump_name(&probe));
        if !dump.exists() {
            eprintln!(
                "skipped {}: no capture at {} — \
                 `cargo run -p to7-dev-tools -- probe-script` then the runner it names",
                probe.name,
                dump.display()
            );
            continue;
        }
        let capture =
            probe::read_capture(&probe, &root().join("work")).expect("the capture reads back");
        let ours = run(&probe, &roms);
        let comparison = probe::compare(&probe, &ours.buffer, &capture.buffer);
        assert_eq!(
            comparison.known,
            probe::expected_known(&probe),
            "{}: {} bytes match a declared divergence, and {} should",
            probe.name,
            comparison.known,
            probe::expected_known(&probe),
        );
        assert!(
            comparison.agrees(),
            "{}: {} of {} bytes differ, first at offset {:?}; counts {:?}\n{}",
            probe.name,
            comparison.differing,
            comparison.bytes,
            comparison.first,
            comparison.count_drift,
            probe::report(&probe, &ours)
        );
        ran_any = true;
    }

    if !ran_any {
        eprintln!("skipped: no probe capture to compare against");
    }
}
