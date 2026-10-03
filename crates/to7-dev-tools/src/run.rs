//! Running a machine of ours to produce the same kind of trace MAME does.
//!
//! **Generic over [`Bus`]**, which is the part of this that outlived milestone
//! 0: the stand-in machine it was written against is gone, `to7-core` took its
//! place, and nothing in this module noticed.
//!
//! # One line per instruction, not per step
//!
//! MAME traces *executed instructions*. An interrupt's vector fetch is not one
//! and produces no line at all; its cost shows up as a larger cycle delta
//! before the handler's first instruction. A step of ours either executes an
//! instruction or takes an interrupt or burns a wait cycle, and only the first
//! emits a line — which is what [`m6809::StepKind`] exists to say. Get this
//! backwards and the two traces slip by one line at the first interrupt and
//! never recover, with the comparator blaming the wrong instruction from then
//! on.
//!
//! Nothing at milestone 0 can raise an interrupt: the stand-in has no
//! peripheral. This is here for the milestone that does.

use std::ops::RangeInclusive;

use m6809::{Bus, StepKind, Trap};
use to7_core::{Clocked, System};

use crate::trace::TraceLine;

/// The block the TO7/70's peripherals answer in.
///
/// Only used to make a divergence report say "this instruction touched a
/// peripheral". Nothing here decodes anything.
pub const PERIPHERALS: RangeInclusive<u16> = 0xE7C0..=0xE7FF;

/// A bus that notes where an instruction went.
///
/// It exists for two lines of the divergence report. **Where the value came
/// from** — the last address read — names the region of the map that is
/// missing, and **which peripheral was touched recently** explains the
/// divergences that are not at the address they happen at: the monitor flips a
/// bank bit and the read that comes back wrong is several instructions later.
///
/// The three interrupt lines are delegated untouched, and so is the clock: a
/// wrapper that swallowed either would be a trap set for the milestone that
/// uses it. The milestone that raises an interrupt is this one.
#[derive(Debug)]
pub struct Watched<B> {
    inner: B,
    read: Option<u16>,
    touched: Option<u16>,
}

impl<B: Bus> Watched<B> {
    /// Wraps `inner`, watching every access it makes.
    pub const fn new(inner: B) -> Self {
        Self {
            inner,
            read: None,
            touched: None,
        }
    }

    /// The wrapped bus, once the run is over.
    pub fn into_inner(self) -> B {
        self.inner
    }

    fn note(&mut self, addr: u16) {
        if PERIPHERALS.contains(&addr) {
            self.touched = Some(addr);
        }
    }

    /// Takes what has been noted since this was last called.
    fn take(&mut self) -> (Option<u16>, Option<u16>) {
        (self.read.take(), self.touched.take())
    }
}

impl<B: Bus> Bus for Watched<B> {
    fn read(&mut self, addr: u16) -> u8 {
        self.note(addr);
        self.read = Some(addr);
        self.inner.read(addr)
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.note(addr);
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

impl<B: Clocked> Clocked for Watched<B> {
    /// Straight through. Watching a bus must not change what it is told about
    /// the clock.
    fn tick(&mut self, cycles: u32) {
        self.inner.tick(cycles);
    }
}

/// How many steps in a row may fetch nothing before the run is called stuck.
///
/// A `CWAI` or a `SYNC` waits for an interrupt line, and a machine with no
/// peripheral has none to give: without this the iterator spins for ever
/// burning wait cycles. Generous enough that no real wake-up delay reaches it —
/// a TO7/70 frame is 20 000 cycles — and finite, which is the point.
const STALL_LIMIT: usize = 1_000_000;

/// A machine executing instructions, one trace line at a time.
///
/// The iterator ends when the CPU traps, when it stalls, or when `remaining`
/// runs out. Ask [`Trace::trap`] and [`Trace::stalled`] afterwards to find out
/// which.
#[derive(Debug)]
pub struct Trace<'a, B: Bus + Clocked> {
    system: &'a mut System<Watched<B>>,
    remaining: usize,
    trap: Option<Trap>,
    stalled: bool,
}

impl<'a, B: Bus + Clocked> Trace<'a, B> {
    /// Traces at most `limit` instructions from wherever the machine currently
    /// is.
    ///
    /// It takes a [`System`] and not a CPU and a bus, because a trace of a
    /// machine whose peripherals never advanced would be a trace of a
    /// different machine.
    pub fn new(system: &'a mut System<Watched<B>>, limit: usize) -> Self {
        Self {
            system,
            remaining: limit,
            trap: None,
            stalled: false,
        }
    }

    /// The trap that ended the run, if one did.
    #[must_use]
    pub const fn trap(&self) -> Option<Trap> {
        self.trap
    }

    /// Whether the run ended stopped on a `CWAI` or a `SYNC` nothing was ever
    /// going to wake.
    #[must_use]
    pub const fn stalled(&self) -> bool {
        self.stalled
    }
}

impl<B: Bus + Clocked> Iterator for Trace<'_, B> {
    type Item = TraceLine;

    fn next(&mut self) -> Option<TraceLine> {
        if self.remaining == 0 {
            return None;
        }

        for _ in 0..STALL_LIMIT {
            // The state going into this step, which for an instruction is what
            // MAME's line records. Interrupt and idle steps fall through, so
            // whatever they cost lands in the *next* line's cycle delta —
            // again like MAME.
            let cpu = self.system.cpu();
            let mut line = TraceLine {
                cycles: cpu.cycles,
                pc: cpu.pc,
                a: cpu.a,
                b: cpu.b,
                x: cpu.x,
                y: cpu.y,
                u: cpu.u,
                s: cpu.s,
                dp: cpu.dp,
                cc: cpu.cc.0,
                scratch: Vec::new(),
                disassembly: String::new(),
                read: None,
                peripheral: None,
            };

            self.system.bus_mut().take();
            match self.system.step() {
                Err(trap) => {
                    self.trap = Some(trap);
                    self.remaining = 0;
                    return None;
                }
                Ok(step) if step.kind == StepKind::Instruction => {
                    (line.read, line.peripheral) = self.system.bus_mut().take();
                    self.remaining -= 1;
                    return Some(line);
                }
                // An interrupt or a wait cycle. No line, by design.
                Ok(_) => {}
            }
        }

        self.stalled = true;
        self.remaining = 0;
        None
    }
}

#[cfg(test)]
mod tests {
    use m6809::{Cpu, FlatBus};

    use super::*;

    /// A flat memory with an `IRQ` line a test can hold down.
    ///
    /// It counts the cycles it is ticked with, which is not what these tests
    /// are about — but a bus that did not implement [`Clocked`] could not be
    /// put in a [`System`] at all, and that is the point of the trait.
    #[derive(Debug)]
    struct Wired {
        mem: FlatBus,
        irq: bool,
        ticked: u64,
    }

    impl Bus for Wired {
        fn read(&mut self, addr: u16) -> u8 {
            self.mem.read(addr)
        }

        fn write(&mut self, addr: u16, value: u8) {
            self.mem.write(addr, value);
        }

        fn irq(&self) -> bool {
            self.irq
        }
    }

    impl Clocked for Wired {
        fn tick(&mut self, cycles: u32) {
            self.ticked += u64::from(cycles);
        }
    }

    /// The desynchronisation this whole module is shaped around: MAME emits no
    /// line for a vector fetch, so neither may we — and what it cost has to
    /// show up in the next line's cycle delta instead.
    #[test]
    fn an_interrupt_emits_no_line_and_its_cost_lands_in_the_next_one() {
        let mut mem = FlatBus::new();
        mem.load(0x1000, &[0x12]); // NOP, at a PC the interrupt never lets run
        mem.load(0x2000, &[0x12]); // NOP, the handler's first instruction
        mem.load(0xFFF8, &[0x20, 0x00]); // the IRQ vector
        let bus = Watched::new(Wired {
            mem,
            irq: true,
            ticked: 0,
        });

        let mut cpu = Cpu::new();
        cpu.pc = 0x1000;
        // A stack somewhere harmless: at zero the frame would wrap into the
        // vectors and the interrupt would fetch the bytes it just pushed.
        cpu.s = 0x4000;
        cpu.cc.clear(m6809::Ccr::I);
        let mut system = System::with_cpu(cpu, bus);

        let lines: Vec<TraceLine> = Trace::new(&mut system, 1).collect();

        assert_eq!(lines.len(), 1, "one instruction ran, so one line");
        assert_eq!(lines[0].pc, 0x2000, "the handler's first instruction");
        assert_eq!(
            lines[0].cycles, 19,
            "the sequence's cycles are already spent when the handler's line is \
             written, which is exactly how they reach MAME's delta"
        );
    }

    /// Without this the tool spins for ever on a machine that has no
    /// peripheral to raise the line the monitor is waiting for.
    #[test]
    fn a_sync_nothing_can_wake_ends_the_run_instead_of_spinning() {
        let mut mem = FlatBus::new();
        mem.load(0x1000, &[0x13]); // SYNC
        let bus = Watched::new(Wired {
            mem,
            irq: false,
            ticked: 0,
        });

        let mut cpu = Cpu::new();
        cpu.pc = 0x1000;
        let mut system = System::with_cpu(cpu, bus);

        let mut trace = Trace::new(&mut system, 100);
        assert_eq!(trace.next().map(|l| l.pc), Some(0x1000), "the SYNC itself");
        assert!(trace.next().is_none(), "and then nothing wakes it");
        assert!(trace.stalled());
        assert!(trace.trap().is_none(), "stalling is not trapping");
    }

    /// Even the steps that emit no line advance the machine. A `SYNC` burning
    /// wait cycles must still be handing them to the peripherals, or a program
    /// waiting for a timer would wait for ever.
    #[test]
    fn the_steps_that_emit_no_line_still_tick_the_machine() {
        let mut mem = FlatBus::new();
        mem.load(0x1000, &[0x13]); // SYNC
        let bus = Watched::new(Wired {
            mem,
            irq: false,
            ticked: 0,
        });

        let mut cpu = Cpu::new();
        cpu.pc = 0x1000;
        let mut system = System::with_cpu(cpu, bus);
        Trace::new(&mut system, 100).for_each(drop);

        let (cpu, bus) = system.into_parts();
        assert_eq!(
            bus.into_inner().ticked,
            cpu.cycles,
            "every cycle the CPU charged reached the machine, wait cycles and \
             all"
        );
    }
}
