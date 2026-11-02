//! Running a machine of ours to produce the same kind of trace MAME does.
//!
//! Generic over [`Bus`].
//!
//! # One line per instruction
//!
//! A step either executes an instruction, takes an interrupt or burns a wait
//! cycle, and only an instruction emits a line, as in MAME's trace
//! ([`m6809::StepKind`] says which). The cycles an interrupt or a wait costs
//! land in the next line's cycle delta.
//!
//! The design notes are in `docs/to7-dev-tools.md`.

use std::ops::RangeInclusive;

use m6809::{Bus, StepKind, Trap};
use to7_core::{Clocked, System};

use crate::trace::TraceLine;

/// The block the TO7/70's peripherals answer in.
///
/// Used by the divergence report to say that an instruction touched a
/// peripheral. Nothing here decodes anything.
pub const PERIPHERALS: RangeInclusive<u16> = 0xE7C0..=0xE7FF;

/// A bus that notes where an instruction went.
///
/// It records the last address read and the last peripheral address touched
/// by each traced instruction, for the divergence report. The three interrupt
/// lines and the clock are delegated untouched.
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
    /// Passes the cycles straight through.
    fn tick(&mut self, cycles: u32) {
        self.inner.tick(cycles);
    }
}

/// How many steps in a row may fetch nothing before the run is called stuck.
///
/// A `CWAI` or a `SYNC` that nothing wakes burns wait cycles; reaching this
/// limit ends the run with [`Trace::stalled`] set. A TO7/70 frame is 20 000
/// cycles.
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
    /// It takes a [`System`], so every step also advances the peripherals.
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
            // MAME's line records.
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
                // An interrupt or a wait cycle: no line.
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
    /// It counts the cycles it is ticked with.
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

    /// An interrupt's vector fetch emits no line, and its cycles show up in the
    /// next line's cycle delta.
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
        // The stack is clear of the vectors.
        cpu.s = 0x4000;
        cpu.cc.clear(m6809::Ccr::I);
        let mut system = System::with_cpu(cpu, bus);

        let lines: Vec<TraceLine> = Trace::new(&mut system, 1).collect();

        assert_eq!(lines.len(), 1, "one instruction ran, so one line");
        assert_eq!(lines[0].pc, 0x2000, "the handler's first instruction");
        assert_eq!(
            lines[0].cycles, 19,
            "the sequence's cycles are spent before the handler's line is written"
        );
    }

    /// A `SYNC` with no interrupt line to wake it ends the run with `stalled`
    /// set.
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

    /// The steps that emit no line still tick the machine.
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
            "every cycle the CPU charged reached the machine"
        );
    }
}
