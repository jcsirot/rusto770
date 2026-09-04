//! Guest programs as measuring instruments.
//!
//! Until now the guest has always been the monitor: we watch what it happens
//! to do and infer what we can. This is the other half — **our own 6809
//! programs, loaded into both emulators, asking the hardware a question we
//! chose.**
//!
//! Nothing here is new machinery. [`crate::batch`] already writes a program
//! into MAME's RAM with `b@` and points `PC` at it; `asm6809` already writes
//! the programs. This is those pieces behind a seam that can be used again —
//! the keyboard matrix, the MC6846's timer modes and the cassette are all
//! measurable this way instead of taken on trust from MAME's source.
//!
//! # Why the comparison is exact rather than approximate
//!
//! Both sides run **the same instructions**, so they sample at the same points
//! in the program. We are not measuring an edge against a clock we hold; we
//! are comparing two runs of one program.
//!
//! A polling loop that takes eight cycles does not therefore give an
//! eight-cycle-fuzzy answer. It gives an exact one: if the two machines agree,
//! every recorded byte is identical, and **any difference at all is a real
//! difference in the machine.** The instinct is to worry about the loop's
//! resolution, and the instinct is wrong here. The loop's resolution bounds
//! only the *interval* a run reports in cycles, which is a separate and weaker
//! claim, made separately below.
//!
//! # What these two probes can and cannot see
//!
//! Worth stating before a number is read off one of them.
//! [`to7_core::frame::Position::count`] is computed from
//! `gpl = cycle - INIT_FALLS`, and so is the register's `init` bit. So
//! **`INIT_FALLS`' absolute position in the frame cancels**: no program running
//! inside the machine can measure it against the vertical blank, because
//! everything it can read is already measured from it. That phase is pinned
//! elsewhere, by the beam registers in a video capture — see
//! [`to7_core::frame::MAME_PHASE`].
//!
//! What is measured here is everything else, and it is what the clock
//! milestone left open:
//!
//! * the distance between the two edges, `INIT_RISES - INIT_FALLS`;
//! * the frame period, by the run covering several frames rather than one;
//! * **the inversion** between the wire and the register bit, which
//!   [`to7_core::frame`]'s module docs call out as reading like a bug: the
//!   `init-edges` probe sees the register's threshold and the `firq-edges`
//!   probe sees the wire's edges, and if the inversion is right the two land
//!   on the same two instants.
//!
//! # A probe has no configuration
//!
//! Everywhere else in this crate a measurement belongs to a configuration,
//! because the monitor hands over to the cartridge and a boot with BASIC in
//! the slot is a different program. A probe is not: the monitor never runs —
//! the debugger script sets `PC` before the first instruction — and neither
//! probe reads `$0000-$3FFF`, so the slot cannot reach the result. There is
//! therefore no `--cartridge`, no sidecar and no fingerprint on a probe's
//! artefacts, and that is a fact about these programs rather than an exception
//! to the rule.
//!
//! # The buffer starts from a known value
//!
//! A comparison that is byte for byte has to begin from the same bytes on both
//! sides. The RAM both machines power on holding is `$FF`, but that is itself
//! transcribed from MAME rather than measured, and leaning on it would let a
//! disagreement about power-on read as a disagreement about the beam. So the
//! facility fills the buffer with [`FILL`] on both sides before the run.

use std::fmt::Write as _;
use std::ops::RangeInclusive;
use std::path::Path;

use m6809::{Bus, Cpu, StepKind, Trap};
use to7_core::{Clocked, Machine, System};

use crate::boot::{Gtime, MAME_RESET_CHARGE};
use crate::layout::RAM;
use crate::romset::Roms;

/// What a probe's buffer holds before the program writes to it.
///
/// Neither `$00` nor `$FF`: a byte that is still this one after a run has
/// plainly not been written, which `$00` would leave ambiguous.
pub const FILL: u8 = 0xA5;

/// Where the monitor's FIRQ vector points.
///
/// `$FFF6` in the `to770` monitor holds `$FB6B`, and `$FB6B` holds
/// `6E 9F 60 23` — `JMP [$6023]`. The ROM jumps through a RAM vector, which is
/// what makes an interrupt probe possible at all: the vector table is in ROM
/// and neither MAME's debugger nor `to7-core` can write to it, but `$6023` is
/// ordinary base RAM.
pub const MONITOR_FIRQ_HANDLER: u16 = 0xFB6B;

/// The bytes that must be at [`MONITOR_FIRQ_HANDLER`] for the indirection to
/// hold: `JMP [$6023]`.
pub const MONITOR_FIRQ_INDIRECTION: [u8; 4] = [0x6E, 0x9F, 0x60, 0x23];

/// The RAM word the monitor's FIRQ handler jumps through.
pub const FIRQ_RAM_VECTOR: u16 = 0x6023;

/// The peripheral reads a probe run records, with the cycle they happened at.
///
/// Everything the gate array and the system PIA answer. A probe that grows to
/// ask the MC6846 or the keyboard will want its registers here too; widening
/// this costs nothing but a longer log.
pub const WATCHED: [RangeInclusive<u16>; 2] = [0xE7C8..=0xE7CB, 0xE7E4..=0xE7E7];

/// A guest program, the buffer it fills, and how to read what comes back.
#[derive(Debug, Clone, Copy)]
pub struct Probe {
    /// The artefact stem: `work/<name>.bin`, `work/run-probe-<name>.sh`.
    pub name: &'static str,
    /// One line saying what it asks the hardware.
    pub about: &'static str,
    /// The assembly, which is the program and its documentation both.
    pub source: &'static str,
    /// How many samples the program records before it stops.
    pub samples: usize,
    /// A ceiling on the run, as MAME's `gtime` counts it. The breakpoint is
    /// what normally ends a run; this is the guard against one that never
    /// reaches it, and it leaves no dump behind, so the runner fails loudly.
    pub ceiling: Gtime,
    /// The same ceiling for our side, in cycles.
    pub max_cycles: u64,
    /// Whether the run needs the real monitor ROM. Only the FIRQ probe does,
    /// for the indirection above.
    pub needs_monitor: bool,
}

/// Three bytes: a status register, then the beam counter's two halves.
///
/// Both probes record this shape, which is what lets one decoder read either.
/// The status byte is the register that decided the sample — `$E7E7` for the
/// polling probe, `CRA` for the interrupt one — and in both its bit 7 is the
/// thing being measured.
pub const BYTES_PER_SAMPLE: usize = 3;

/// Bit 7 of a sample's status byte: the register's `INIT` for `init-edges`,
/// the `IRQA1` flag for `firq-edges`.
pub const STATUS_HIGH: u8 = 0x80;

/// Bit 1 of `CRA`: which edge of `CA1` is selected.
pub const CRA_RISING_EDGE: u8 = 0x02;

/// Where the two `INIT` edges are, asked of the video device directly.
pub const INIT_EDGES: Probe = Probe {
    name: "init-edges",
    about: "polls INIT and records the beam at every transition",
    source: include_str!("../probes/init-edges.asm"),
    samples: 12,
    ceiling: 200,
    max_cycles: 400_000,
    needs_monitor: false,
};

/// That the edge reaches the CPU: the wire, `CA1`, `IRQA1`, `FIRQ`, the
/// vector and a handler.
pub const FIRQ_EDGES: Probe = Probe {
    name: "firq-edges",
    about: "takes a FIRQ on every INIT edge and records the beam in the handler",
    source: include_str!("../probes/firq-edges.asm"),
    samples: 12,
    ceiling: 200,
    max_cycles: 400_000,
    needs_monitor: true,
};

/// Every probe there is.
pub const PROBES: [Probe; 2] = [INIT_EDGES, FIRQ_EDGES];

/// The probe `name` denotes.
#[must_use]
pub fn by_name(name: &str) -> Option<Probe> {
    PROBES.into_iter().find(|p| p.name == name)
}

impl Probe {
    /// Assembles the program.
    ///
    /// # Errors
    ///
    /// Whatever `asm6809` says about the source, which is committed beside
    /// this file and therefore only ever fails while it is being edited.
    pub fn assemble(&self) -> Result<asm6809::Assembled, asm6809::Error> {
        asm6809::assemble(self.source)
    }

    /// How many bytes the buffer holds.
    #[must_use]
    pub const fn buffer_len(&self) -> usize {
        self.samples * BYTES_PER_SAMPLE
    }

    /// Where the buffer is, from the `buffer` label the source defines.
    ///
    /// # Panics
    ///
    /// If the source has no `buffer` label, or if the buffer would leave base
    /// RAM. Both are properties of a file committed next to this one.
    #[must_use]
    pub fn buffer(&self, assembled: &asm6809::Assembled) -> RangeInclusive<u16> {
        let start = symbol(assembled, "buffer");
        let end = start + (self.buffer_len() as u16) - 1;
        assert!(
            RAM.contains(&start) && RAM.contains(&end),
            "{}: the buffer ${start:04X}-${end:04X} leaves base RAM",
            self.name
        );
        start..=end
    }

    /// Where the program starts, from its `start` label.
    #[must_use]
    pub fn entry(&self, assembled: &asm6809::Assembled) -> u16 {
        symbol(assembled, "start")
    }

    /// The spin a finished run sits on, from its `done` label.
    #[must_use]
    pub fn halt(&self, assembled: &asm6809::Assembled) -> u16 {
        symbol(assembled, "done")
    }
}

/// A label's address, or a panic: every label asked for here is one the
/// committed source defines.
fn symbol(assembled: &asm6809::Assembled, name: &str) -> u16 {
    assembled
        .symbol(name)
        .unwrap_or_else(|| panic!("the probe source defines no `{name}` label"))
}

// ============================================== driving MAME

/// The dump MAME leaves for a probe.
#[must_use]
pub fn dump_name(probe: &Probe) -> String {
    format!("{}.bin", probe.name)
}

/// The trace whose last line carries the cycle the dump was taken at.
///
/// A whole-run trace rather than one line, and that is not a choice. `save`
/// works inside a breakpoint action, but **`step` does not** — a script that
/// starts a trace and steps once from inside the action, the way
/// [`crate::video`] takes its cycle, produces an empty file. So the trace runs
/// throughout and the breakpoint only flushes it. It stays small because
/// MAME's trace collapses loops by default, and a probe is mostly loop: a
/// hundred and fifteen thousand cycles come out as ninety lines.
#[must_use]
pub fn trace_name(probe: &Probe) -> String {
    format!("{}.trace", probe.name)
}

/// The debugger script: the buffer, the program, the entry point, the
/// breakpoint and the dump.
///
/// # Every literal carries its base
///
/// The MAME debugger's right-hand side is an **expression**, not a literal.
/// `b@607C = CC` stores the condition code register, not `$CC`, and `0B` reads
/// as a binary prefix with no digits. `crate::batch` was bitten by both; `0x`
/// in front of every operand settles the class rather than the two members of
/// it that were tripped over.
///
/// # `gtime` is the last line, not the first
///
/// In a debugger script `go` and `gtime` both **block**, and the lines after
/// them run when the machine stops. So `gtime` at the top would run the
/// monitor for its whole duration before `do pc =` ever set the entry point —
/// a script that looks right and measures nothing. It goes last, where it
/// reads as "run, but not for ever": the breakpoint normally ends the run, and
/// if `gtime` returns instead then the program never reached its spin, the
/// `quit` after it leaves no dump behind, and the runner fails loudly. That is
/// what should happen, rather than a dump of whatever the buffer held.
///
/// # Errors
///
/// If the source does not assemble.
pub fn debugscript(probe: &Probe, dir: &str) -> Result<String, asm6809::Error> {
    let assembled = probe.assemble()?;
    let buffer = probe.buffer(&assembled);
    let dump = dump_name(probe);
    let trace = trace_name(probe);

    let mut s = String::new();
    let _ = writeln!(s, "# Generated by to7-tools. Do not edit.");
    let _ = writeln!(s, "#");
    let _ = writeln!(s, "# The {} probe: {}.", probe.name, probe.about);
    s.push_str("# The monitor never runs: this script sets PC before the first\n");
    s.push_str("# instruction, so nothing but this program touches the machine.\n");

    s.push_str("\n# The buffer, from a known value on both sides.\n");
    for addr in buffer.clone() {
        poke(&mut s, addr, FILL);
    }

    s.push_str("\n# The program. Its segments include the RAM vector the\n");
    s.push_str("# monitor's FIRQ handler jumps through, where there is one.\n");
    for (addr, bytes) in assembled.segments() {
        for (i, byte) in bytes.iter().enumerate() {
            poke(&mut s, addr.wrapping_add(i as u16), *byte);
        }
    }

    let _ = writeln!(s, "\ndo pc = 0x{:04X}", probe.entry(&assembled));
    let _ = writeln!(
        s,
        "trace {dir}/{trace},,,{{tracelog \"%d\\n\",totalcycles}}"
    );
    let _ = writeln!(
        s,
        "bp 0x{:04X},1,{{save {dir}/{dump},0x{:04X},0x{:X}; traceflush; quit}}",
        probe.halt(&assembled),
        buffer.start(),
        probe.buffer_len(),
    );
    // `gtime` rather than `go`, and it is the last line for a reason: in a
    // debugger script the two both block, so this is "run, but not for ever".
    // If it returns, the breakpoint never fired, and the `quit` below leaves
    // no dump behind — which is what the runner checks for.
    let _ = writeln!(s, "gtime {}", probe.ceiling);
    s.push_str("quit\n");
    Ok(s)
}

/// One byte written into the machine's memory, side effects suppressed.
fn poke(script: &mut String, addr: u16, byte: u8) {
    let _ = writeln!(script, "b@0x{addr:04X} = 0x{byte:02X}");
}

/// The shell script that runs one probe.
#[must_use]
pub fn runner(probe: &Probe, script: &str, dir: &str) -> String {
    let dump = dump_name(probe);
    let trace = trace_name(probe);
    format!(
        "#!/bin/sh\n\
         # Generated by to7-tools. Do not edit.\n\
         #\n\
         # The {name} probe: {about}.\n\
         # MAME must find the `to770` romset on its rompath, so MAME_HOME\n\
         # should be the directory holding mame.ini. No cartridge: the monitor\n\
         # never runs and this program never reads the slot.\n\
         set -e\n\
         MAME=${{MAME:-mame}}\n\
         MAME_HOME=${{MAME_HOME:-.}}\n\
         cd \"$MAME_HOME\"\n\
         rm -f {dir}/{dump} {dir}/{trace}\n\
         \"$MAME\" to770 -window -debug -video none -sound none -nothrottle \\\n\
             -debugscript {script}\n\
         for f in {dump} {trace}; do\n\
             test -s {dir}/\"$f\" || {{ echo \"no {dir}/$f -- the probe never \
reached its spin\" >&2; exit 1; }}\n\
         done\n\
         echo \"{name} captured at cycle \
$(grep -E '^[0-9]+$' {dir}/{trace} | tail -1)\"\n",
        name = probe.name,
        about = probe.about,
    )
}

/// What MAME left behind for one probe.
#[derive(Debug)]
pub struct Capture {
    pub buffer: Vec<u8>,
    /// The cycle the dump was taken at, on MAME's counter.
    pub cycle: u64,
}

/// Reads a capture back.
///
/// # Errors
///
/// If a file is missing or unreadable, if the dump is not the length the probe
/// declares, or if the cycle file does not start with a number.
pub fn read_capture(probe: &Probe, dir: &Path) -> Result<Capture, Box<dyn std::error::Error>> {
    let path = dir.join(dump_name(probe));
    let buffer = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if buffer.len() != probe.buffer_len() {
        return Err(format!(
            "{}: {} bytes, and the {} probe records {}",
            path.display(),
            buffer.len(),
            probe.name,
            probe.buffer_len()
        )
        .into());
    }

    // The last of the trace's cycle counts is the one at the spin, which is
    // where the dump was taken. Every other line is a disassembly MAME emits
    // beside the action's, and the loop collapses have no number at all.
    let path = dir.join(trace_name(probe));
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let cycle = text
        .lines()
        .filter_map(|line| line.trim().parse::<u64>().ok())
        .next_back()
        .ok_or_else(|| format!("{}: no cycle count in it", path.display()))?;

    Ok(Capture { buffer, cycle })
}

// ============================================== running it on ours

/// One read of a watched peripheral register, and when it happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Access {
    pub addr: u16,
    pub value: u8,
    /// Where the beam was, in cycles from the start of the frame.
    ///
    /// The machine advances its peripherals at instruction boundaries, so this
    /// is the frame cycle the instruction *started* on — which is exactly the
    /// state the machine answered the read from. See `to7_core::clock`.
    pub frame_cycle: u32,
    /// Where the CPU was, on MAME's counter.
    pub cycles: u64,
}

/// A machine with a log of what the probe asked it.
///
/// The three interrupt lines and the clock are delegated untouched: a wrapper
/// that swallowed either would be a trap set for the probe that needs it, and
/// the probe that needs it is `firq-edges`.
#[derive(Debug)]
struct Sampling {
    inner: Machine,
    accesses: Vec<Access>,
    cycles: u64,
}

impl Sampling {
    fn note(&mut self, addr: u16, value: u8) {
        if WATCHED.iter().any(|range| range.contains(&addr)) {
            self.accesses.push(Access {
                addr,
                value,
                frame_cycle: self.inner.timing().cycle(),
                cycles: self.cycles,
            });
        }
    }
}

impl Bus for Sampling {
    fn read(&mut self, addr: u16) -> u8 {
        let value = self.inner.read(addr);
        self.note(addr, value);
        value
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.inner.write(addr, value);
    }

    fn nmi(&self) -> bool {
        self.inner.nmi()
    }

    fn irq(&self) -> bool {
        self.inner.irq()
    }

    fn firq(&self) -> bool {
        self.inner.firq()
    }
}

impl Clocked for Sampling {
    fn tick(&mut self, cycles: u32) {
        self.cycles += u64::from(cycles);
        self.inner.tick(cycles);
    }
}

/// What running a probe on our machine produced.
#[derive(Debug)]
pub struct Ran {
    pub buffer: Vec<u8>,
    /// Where it stopped, on MAME's counter — ours plus [`MAME_RESET_CHARGE`].
    pub cycles: u64,
    pub instructions: usize,
    /// How many interrupts were taken. Zero for a probe that arms none.
    pub interrupts: usize,
    /// Every read of a watched register, in order.
    pub accesses: Vec<Access>,
    /// Whether the program reached its spin, rather than running out of
    /// cycles.
    pub halted: bool,
    pub trap: Option<Trap>,
}

/// Runs a probe on our machine, from `PC` at its entry point.
///
/// The monitor never runs here either: `Cpu::reset` fetches the reset vector
/// and then `PC` is overwritten, which is what MAME's `do pc =` does on the
/// other side.
///
/// # Errors
///
/// If the source does not assemble, or if `probe.needs_monitor` and the ROM
/// does not carry the indirection [`MONITOR_FIRQ_INDIRECTION`] describes.
pub fn run(probe: &Probe, roms: &Roms) -> Result<Ran, Box<dyn std::error::Error>> {
    if probe.needs_monitor {
        check_indirection(&roms.monitor)?;
    }
    let assembled = probe.assemble()?;
    let buffer = probe.buffer(&assembled);
    let halt = probe.halt(&assembled);

    let mut machine = Machine::new(&roms.monitor, &roms.mc6846);
    for addr in buffer.clone() {
        machine.write(addr, FILL);
    }
    assembled.load(&mut machine);

    let mut cpu = Cpu::new();
    cpu.reset(&mut machine);
    cpu.pc = probe.entry(&assembled);

    let mut system = System::with_cpu(
        cpu,
        Sampling {
            inner: machine,
            accesses: Vec::new(),
            cycles: 0,
        },
    );

    let mut instructions = 0;
    let mut interrupts = 0;
    let mut trap = None;
    let mut halted = false;
    while trap.is_none() && !halted {
        if system.cpu().cycles + MAME_RESET_CHARGE >= probe.max_cycles {
            break;
        }
        match system.step() {
            Ok(step) => match step.kind {
                StepKind::Instruction => instructions += 1,
                StepKind::Interrupt => interrupts += 1,
                StepKind::Idle => {}
            },
            Err(t) => trap = Some(t),
        }
        halted = system.cpu().pc == halt;
    }

    let cycles = system.cpu().cycles + MAME_RESET_CHARGE;
    let sampling = system.into_parts().1;
    let read_back = buffer
        .clone()
        .map(|addr| sampling.inner.peek(addr))
        .collect();

    Ok(Ran {
        buffer: read_back,
        cycles,
        instructions,
        interrupts,
        accesses: sampling.accesses,
        halted,
        trap,
    })
}

/// That the monitor really jumps through [`FIRQ_RAM_VECTOR`].
///
/// The FIRQ probe rests entirely on this, and a ROM that did not carry it
/// would send the interrupt somewhere in the monitor instead — which would
/// look like a broken probe rather than like a wrong assumption. So it is
/// checked rather than assumed.
///
/// # Errors
///
/// If the vector at `$FFF6` does not point at [`MONITOR_FIRQ_HANDLER`], or if
/// what is there is not `JMP [$6023]`.
pub fn check_indirection(monitor: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let at = |addr: u16| -> u8 { monitor[usize::from(addr) - (0x10000 - monitor.len())] };
    let vector = (u16::from(at(0xFFF6)) << 8) | u16::from(at(0xFFF7));
    if vector != MONITOR_FIRQ_HANDLER {
        return Err(format!(
            "the monitor's FIRQ vector is ${vector:04X}, not the \
             ${MONITOR_FIRQ_HANDLER:04X} this probe installs a handler for"
        )
        .into());
    }
    let found: Vec<u8> = (0..4).map(|i| at(MONITOR_FIRQ_HANDLER + i)).collect();
    if found != MONITOR_FIRQ_INDIRECTION {
        return Err(format!(
            "${MONITOR_FIRQ_HANDLER:04X} holds {found:02X?}, not the \
             {MONITOR_FIRQ_INDIRECTION:02X?} that is `JMP [${FIRQ_RAM_VECTOR:04X}]`"
        )
        .into());
    }
    Ok(())
}

// ============================================== reading what came back

/// One sample, decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    /// The status register the program recorded.
    pub status: u8,
    /// The beam counter, its two halves put back together.
    ///
    /// The halves are read a few cycles apart, so a carry out of the low half
    /// between the two reads leaves this 256 too low. It is a reading aid, not
    /// the measurement: the measurement is the bytes, compared as bytes.
    pub count: u16,
}

impl Sample {
    /// Bit 7 of the status byte, which is what each probe measures.
    #[must_use]
    pub const fn high(&self) -> bool {
        self.status & STATUS_HIGH != 0
    }
}

/// Splits a buffer into samples.
#[must_use]
pub fn samples(buffer: &[u8]) -> Vec<Sample> {
    buffer
        .chunks_exact(BYTES_PER_SAMPLE)
        .map(|c| Sample {
            status: c[0],
            count: (u16::from(c[1]) << 8) | u16::from(c[2]),
        })
        .collect()
}

/// A difference from MAME that has been looked at and decided about.
///
/// The corpus keeps its decisions in `corpus/DISAGREEMENTS.md` and a
/// `KNOWN_DIVERGENCES` table, and for the same reason: **finding and deciding
/// are kept apart.** An entry here is not a pass. It names one byte of every
/// sample and says exactly what ours must be relative to MAME's; every other
/// byte is still compared, and a divergence that changes shape — that moves,
/// spreads, or goes away — becomes a failure again.
#[derive(Debug, Clone, Copy)]
pub struct Divergence {
    /// Which probe.
    pub probe: &'static str,
    /// Which byte of each sample: 0 is the status, 1 and 2 the beam counter.
    pub byte: usize,
    /// What ours is, minus MAME's, in counts. Eight counts is one cycle.
    pub delta: i32,
    /// What it is, in one line.
    pub what: &'static str,
    /// Why it is not a misplaced edge.
    pub why: &'static str,
}

/// Every difference from MAME that has been decided about.
pub const KNOWN_DIVERGENCES: [Divergence; 1] = [Divergence {
    probe: "firq-edges",
    byte: 2,
    delta: -40,
    what: "the beam counter's low half is 40 counts -- five cycles -- below \
           MAME's, on every one of the twelve interrupts and on both edges. \
           The status bytes, the high halves, the number of interrupts taken, \
           the alternation of the edge and the length of the whole run all \
           agree.",
    why: "a misplaced edge would move the intervals between samples, and \
          those agree: 12 777 cycles from a falling edge to the next rising \
          one against the 12 776 `frame.rs` computes, and 7 191 back against \
          7 192. What is five cycles wide is the read itself. Our machine \
          advances its peripherals at instruction boundaries, so a read of \
          the gate array answers from the beam as it stood when the \
          instruction started, while MAME answers from the cycle the read \
          really happens on; five cycles is the width of the `LDA` extended \
          that does it. The high half only changes every thirty-two cycles \
          and so does not see it. `to7_core::clock` names this approximation \
          and leaves the finer model open; closing it is not this milestone's \
          job, and moving a constant in `frame.rs` to absorb it would be \
          worse than leaving it, because nobody would question it again.",
}];

/// The declared divergences that apply to one probe.
#[must_use]
pub fn divergences_of(probe: &Probe) -> Vec<Divergence> {
    KNOWN_DIVERGENCES
        .into_iter()
        .filter(|d| d.probe == probe.name)
        .collect()
}

/// How many bytes a probe's declared divergences should account for: one per
/// sample per entry, and **exactly** that many. A divergence that stopped
/// applying to some samples would be a different divergence.
#[must_use]
pub fn expected_known(probe: &Probe) -> usize {
    divergences_of(probe).len() * probe.samples
}

/// Ours against MAME's, byte for byte.
#[derive(Debug)]
pub struct Comparison {
    pub bytes: usize,
    /// Bytes that differ and are **not** explained by a declared divergence.
    pub differing: usize,
    /// Bytes that differ by exactly what a [`Divergence`] declares.
    pub known: usize,
    /// The first offset that differs, with what each side holds there.
    pub first: Option<(usize, u8, u8)>,
    /// Per sample, our count and MAME's, where they differ. A constant
    /// difference here is the instruction-boundary catch-up in
    /// `to7_core::clock`, not a misplaced edge: eight counts is one cycle.
    pub count_drift: Vec<(usize, u16, u16)>,
}

impl Comparison {
    #[must_use]
    pub const fn agrees(&self) -> bool {
        self.differing == 0
    }
}

/// Compares two buffers of the same probe.
///
/// A byte that differs by exactly what a [`Divergence`] declares is counted
/// apart rather than ignored: `known` has to come out at
/// [`expected_known`] and `differing` at zero, so a divergence that spread,
/// moved or went away fails just as an unexplained difference does.
#[must_use]
pub fn compare(probe: &Probe, ours: &[u8], theirs: &[u8]) -> Comparison {
    let bytes = ours.len().min(theirs.len());
    let declared = divergences_of(probe);
    let explained = |i: usize| -> bool {
        declared.iter().any(|d| {
            i % BYTES_PER_SAMPLE == d.byte
                && ours[i] == theirs[i].wrapping_add((d.delta % 256) as u8)
                && ours[i] != theirs[i]
        })
    };

    let unexplained: Vec<usize> = (0..bytes)
        .filter(|&i| ours[i] != theirs[i] && !explained(i))
        .collect();
    let known = (0..bytes).filter(|&i| explained(i)).count();
    let differing = unexplained.len();
    let first = unexplained.first().map(|&i| (i, ours[i], theirs[i]));

    let (mine, yours) = (samples(&ours[..bytes]), samples(&theirs[..bytes]));
    let count_drift = mine
        .iter()
        .zip(yours.iter())
        .enumerate()
        .filter(|(_, (a, b))| a.count != b.count)
        .map(|(i, (a, b))| (i, a.count, b.count))
        .collect();

    Comparison {
        bytes,
        differing,
        known,
        first,
        count_drift,
    }
}

/// What a run of one probe says, in words.
///
/// Two claims of different strength, and they are kept apart on purpose. The
/// **comparison** is exact: identical bytes mean the two machines did the same
/// thing. The **intervals** below are our own machine's clock read at the
/// moment of each sample, and they carry the probe's latency — a poll loop or
/// an interrupt sequence — so they locate an edge to within that latency and
/// no better. The latency cancels in the difference between two samples, which
/// is why the intervals are the number worth reading.
#[must_use]
pub fn report(probe: &Probe, ran: &Ran) -> String {
    let mut s = format!("{}: {}\n", probe.name, probe.about);
    let _ = writeln!(
        s,
        "  {} instructions, {} interrupts, stopped at cycle {}{}",
        ran.instructions,
        ran.interrupts,
        ran.cycles,
        if ran.halted {
            " on its spin"
        } else {
            " WITHOUT reaching its spin"
        }
    );
    if let Some(trap) = ran.trap {
        let _ = writeln!(s, "  our machine trapped: {trap:?}");
    }

    // The beam's high half is read once per sample, so these are the samples,
    // in order, with the frame cycle each was taken at.
    let beam: Vec<&Access> = ran.accesses.iter().filter(|a| a.addr == 0xE7E4).collect();

    // `count` is the two halves put back together, which the skew between the
    // two reads makes approximate; the frame cycle beside it is our own clock
    // at the first of them, and the gap is what the latency cancels out of.
    s.push_str("   #  status   count   frame cycle   since previous\n");
    for (i, sample) in samples(&ran.buffer).iter().enumerate() {
        let at = beam
            .get(i)
            .map_or_else(|| "-".to_string(), |a| a.frame_cycle.to_string());
        let gap = match (i, beam.get(i)) {
            (0, _) | (_, None) => "         -".to_string(),
            (_, Some(a)) => format!("{:>10}", a.cycles - beam[i - 1].cycles),
        };
        let _ = writeln!(
            s,
            "  {i:>2}    ${:02X}   {:>5}   {at:>11}   {gap}",
            sample.status, sample.count,
        );
    }

    let recorded = samples(&ran.buffer).len();
    // Written rather than unwritten: a byte the program stored may happen to
    // be the fill, so this is a floor on what was recorded and not a count of
    // what was missed.
    let written = ran.buffer.iter().filter(|&&b| b != FILL).count();
    let _ = writeln!(
        s,
        "  {recorded} samples, {written} of {} bytes written",
        ran.buffer.len()
    );
    // The constants the gaps above are to be read against, so that a report
    // stands on its own instead of sending the reader to `frame.rs`.
    let _ = writeln!(
        s,
        "  frame.rs: a frame is {} cycles, and the two INIT edges are {} apart",
        to7_core::frame::CYCLES_PER_FRAME,
        to7_core::frame::INIT_RISES - to7_core::frame::INIT_FALLS,
    );
    s
}

/// The byte the assembled program puts at `addr`.
#[cfg(test)]
fn byte_at(assembled: &asm6809::Assembled, addr: u16) -> u8 {
    for (base, bytes) in assembled.segments() {
        if let Some(offset) = addr.checked_sub(base).map(usize::from) {
            if offset < bytes.len() {
                return bytes[offset];
            }
        }
    }
    panic!("nothing is assembled at ${addr:04X}");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both sources assemble, and their labels are where the facility looks
    /// for them. A source that stopped assembling would otherwise only be
    /// noticed by someone with the ROMs.
    #[test]
    fn both_probes_assemble_and_carry_the_labels_the_facility_asks_for() {
        for probe in PROBES {
            let assembled = probe
                .assemble()
                .unwrap_or_else(|e| panic!("{}: {e}", probe.name));
            let buffer = probe.buffer(&assembled);
            assert!(probe.entry(&assembled) >= *RAM.start(), "{}", probe.name);
            assert!(probe.halt(&assembled) >= *RAM.start(), "{}", probe.name);
            assert_eq!(buffer.clone().count(), probe.buffer_len(), "{}", probe.name);
        }
    }

    /// The count in the assembly and the count in Rust are two claims, and
    /// this is where they meet: the byte after the `count` label's opcode is
    /// the immediate operand of the `ldb #` / `cmpb #` that bounds the run.
    #[test]
    fn the_sample_count_in_the_source_is_the_one_the_facility_expects() {
        for (probe, label) in [(INIT_EDGES, "count"), (FIRQ_EDGES, "taken")] {
            let assembled = probe.assemble().expect("assembles");
            let at = assembled.symbol(label).expect("the label is there");
            let operand = byte_at(&assembled, at + 1);
            assert_eq!(
                usize::from(operand),
                probe.samples,
                "{} records {} samples, and its source says {operand}",
                probe.name,
                probe.samples
            );
        }
    }

    /// Nothing the program writes may land in the buffer, and nothing the
    /// buffer holds may be overwritten by the program's own bytes.
    #[test]
    fn the_program_and_its_buffer_do_not_overlap() {
        for probe in PROBES {
            let assembled = probe.assemble().expect("assembles");
            let buffer = probe.buffer(&assembled);
            for (addr, bytes) in assembled.segments() {
                let last = addr + (bytes.len() as u16) - 1;
                assert!(
                    last < *buffer.start() || addr > *buffer.end(),
                    "{}: a segment at ${addr:04X}-${last:04X} overlaps the buffer",
                    probe.name
                );
                assert!(
                    RAM.contains(&addr) && RAM.contains(&last),
                    "{}: a segment at ${addr:04X}-${last:04X} leaves base RAM",
                    probe.name
                );
            }
        }
    }

    /// The FIRQ probe installs its handler in the word the monitor jumps
    /// through, and the handler it names is inside the program.
    #[test]
    fn the_firq_probe_writes_the_ram_vector_the_monitor_uses() {
        let assembled = FIRQ_EDGES.assemble().expect("assembles");
        let handler = assembled.symbol("handler").expect("there is a handler");
        let hi = byte_at(&assembled, FIRQ_RAM_VECTOR);
        let lo = byte_at(&assembled, FIRQ_RAM_VECTOR + 1);
        assert_eq!((u16::from(hi) << 8) | u16::from(lo), handler);
    }

    /// The other probe arms nothing, so it must not write that word — a
    /// leftover vector from an earlier run is exactly the kind of thing that
    /// makes one probe's result depend on another's.
    #[test]
    fn the_polling_probe_installs_no_handler() {
        let assembled = INIT_EDGES.assemble().expect("assembles");
        for (addr, bytes) in assembled.segments() {
            let last = addr + (bytes.len() as u16) - 1;
            assert!(
                FIRQ_RAM_VECTOR < addr || FIRQ_RAM_VECTOR > last,
                "the polling probe writes ${FIRQ_RAM_VECTOR:04X}"
            );
        }
    }

    /// Every assignment in a script carries `0x` on both sides. `CC` and `0B`
    /// are the two byte values that spell something else to the debugger's
    /// expression parser, and `crate::batch` was bitten by both.
    #[test]
    fn every_literal_in_a_script_carries_its_base() {
        for probe in PROBES {
            let script = debugscript(&probe, "work").expect("assembles");
            for line in script.lines() {
                let Some((target, value)) = line.split_once(" = ") else {
                    continue;
                };
                if !target.starts_with("b@") {
                    continue; // `do pc = 0x6100` names a register, not an address.
                }
                assert!(
                    target.starts_with("b@0x") && value.starts_with("0x"),
                    "{}: `{line}`",
                    probe.name
                );
            }
        }
    }

    /// The script fills the buffer before it loads the program, and both are
    /// there. Without the fill a comparison starts from whatever the two RAMs
    /// happen to power on holding.
    #[test]
    fn the_script_fills_the_buffer_and_loads_every_byte_of_the_program() {
        let assembled = INIT_EDGES.assemble().expect("assembles");
        let script = debugscript(&INIT_EDGES, "work").expect("assembles");
        let buffer = INIT_EDGES.buffer(&assembled);

        for addr in buffer {
            assert!(
                script.contains(&format!("b@0x{addr:04X} = 0x{FILL:02X}\n")),
                "${addr:04X} is not filled"
            );
        }
        for (addr, bytes) in assembled.segments() {
            for (i, byte) in bytes.iter().enumerate() {
                let line = format!("b@0x{:04X} = 0x{byte:02X}\n", addr + i as u16);
                assert!(script.contains(&line), "missing `{}`", line.trim_end());
            }
        }
        assert!(
            script.contains(&format!("do pc = 0x{:04X}", INIT_EDGES.entry(&assembled))),
            "the entry point is never set"
        );
    }

    /// A monitor that does not carry the indirection is refused, and the
    /// message says which half is wrong.
    #[test]
    fn a_monitor_without_the_indirection_is_refused() {
        let mut monitor = vec![0u8; 0x1000];
        assert!(check_indirection(&monitor).is_err(), "no vector at all");

        monitor[0x0FF6] = (MONITOR_FIRQ_HANDLER >> 8) as u8;
        monitor[0x0FF7] = MONITOR_FIRQ_HANDLER as u8;
        let message = check_indirection(&monitor).expect_err("the JMP is missing");
        assert!(
            message.to_string().contains("JMP"),
            "the message should name what is missing: {message}"
        );

        let at = usize::from(MONITOR_FIRQ_HANDLER) - 0xF000;
        monitor[at..at + 4].copy_from_slice(&MONITOR_FIRQ_INDIRECTION);
        check_indirection(&monitor).expect("and now it holds");
    }

    /// Three bytes to a sample, high half first.
    #[test]
    fn a_sample_is_a_status_byte_and_the_two_halves_of_the_counter() {
        let decoded = samples(&[0x80, 0x12, 0x34, 0x00, 0xFF, 0xFF]);
        assert_eq!(decoded.len(), 2);
        assert_eq!(
            decoded[0],
            Sample {
                status: 0x80,
                count: 0x1234
            }
        );
        assert!(decoded[0].high());
        assert!(!decoded[1].high());
        assert_eq!(decoded[1].count, 0xFFFF);
    }

    /// The declared divergence is applied by shape, not by exception: a byte
    /// off by exactly what it names is known, one off by anything else is
    /// still a difference, and one that agrees is not counted as known.
    #[test]
    fn a_declared_divergence_is_recognised_only_in_the_shape_it_declares() {
        let d = KNOWN_DIVERGENCES[0];
        assert_eq!(d.probe, FIRQ_EDGES.name);

        let theirs = [0x85, 0x01, 0x98, 0x87, 0xFA, 0xE0];
        let shifted = |b: u8| b.wrapping_add((d.delta % 256) as u8);
        let ours = [0x85, 0x01, shifted(0x98), 0x87, 0xFA, shifted(0xE0)];

        let c = compare(&FIRQ_EDGES, &ours, &theirs);
        assert!(c.agrees(), "the declared shape is not a failure");
        assert_eq!(c.known, 2, "and it is counted, not ignored");

        // One cycle further out is a different divergence.
        let mut moved = ours;
        moved[2] = moved[2].wrapping_sub(8);
        assert_eq!(compare(&FIRQ_EDGES, &moved, &theirs).differing, 1);

        // And so is one that has gone away on half the samples.
        let mut half = ours;
        half[2] = theirs[2];
        let c = compare(&FIRQ_EDGES, &half, &theirs);
        assert_eq!(c.differing, 0, "an agreeing byte is not a difference");
        assert_eq!(c.known, 1, "but the shape is no longer uniform");
        assert_ne!(c.known, expected_known(&FIRQ_EDGES) / 6);
    }

    /// Every entry names a probe that exists and a byte a sample has.
    #[test]
    fn every_declared_divergence_names_a_probe_and_a_byte_there_is() {
        for d in KNOWN_DIVERGENCES {
            assert!(by_name(d.probe).is_some(), "no probe called `{}`", d.probe);
            assert!(d.byte < BYTES_PER_SAMPLE, "{}: byte {}", d.probe, d.byte);
            assert!(d.delta != 0, "{}: a divergence of nothing", d.probe);
        }
        assert_eq!(expected_known(&INIT_EDGES), 0);
        assert_eq!(expected_known(&FIRQ_EDGES), FIRQ_EDGES.samples);
    }

    /// A comparison names the first differing byte and says which samples
    /// drifted, because a constant drift and a scattered one are different
    /// bugs.
    #[test]
    fn a_comparison_names_the_first_difference_and_the_counts_that_drifted() {
        let ours = [0x80, 0x12, 0x34, 0x00, 0x00, 0x10];
        let theirs = [0x80, 0x12, 0x3C, 0x00, 0x00, 0x18];

        let c = compare(&INIT_EDGES, &ours, &theirs);
        assert!(!c.agrees());
        assert_eq!(c.differing, 2);
        assert_eq!(c.known, 0, "the polling probe declares no divergence");
        assert_eq!(c.first, Some((2, 0x34, 0x3C)));
        assert_eq!(
            c.count_drift,
            vec![(0, 0x1234, 0x123C), (1, 0x0010, 0x0018)]
        );

        assert!(compare(&INIT_EDGES, &ours, &ours).agrees());
    }
}
