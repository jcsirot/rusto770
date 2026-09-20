//! How the peripherals advance with the CPU.
//!
//! # Catch-up at instruction boundaries
//!
//! The CPU says how many cycles a step took, and everything else is advanced
//! by that many before the next one runs. There is no event queue and nothing
//! sub-instruction.
//!
//! The approximation this makes is worth naming rather than discovering:
//! **a peripheral's state moves in one lump at the end of an instruction
//! instead of continuously through it.** An instruction that reads the beam
//! counter sees where the beam was when the instruction *started*, so a
//! reading can be up to one instruction — at most a couple of dozen cycles,
//! about three character cells of beam — behind the truth. An edge the tick
//! crosses is likewise seen at the boundary rather than at the cycle it
//! happened on.
//!
//! `CLAUDE.md` recorded that whether cycle accuracy has to go finer than the
//! instruction was unsettled. It still is: this answers the question for the
//! machine without answering it for the CPU, and [`m6809::Cpu::step`] still
//! returns one [`m6809::Step`] per call, so the finer model remains available
//! to anything that later needs it.
//!
//! # Order within a step, and why the interrupt is seen next time
//!
//! [`System::step`] runs the instruction **and then** advances the
//! peripherals. The CPU samples its interrupt lines at the start of a step, so
//! a line raised by the tick is taken at the *next* instruction boundary. That
//! is a decision, not an accident of where the call landed: it is the same
//! boundary a real 6809 samples on, and reversing the order would let an
//! instruction be interrupted by a peripheral it had not yet let run.
//!
//! # Why the machine owns the CPU
//!
//! An interface with a synchronisation step for the caller to remember is one
//! that will eventually be forgotten — the argument `bus.rs` makes about the
//! interrupt lines, applied again. So there is one `step`, it belongs to the
//! thing that owns both halves, and [`System`] exposes the CPU by shared
//! reference only: everything a caller needs to *read* is reachable, and
//! stepping the CPU behind the peripherals' back is not.

use m6809::{Bus, Cpu, Step, Trap};

/// Something that advances with the CPU's cycles.
///
/// Separate from [`Bus`] because they answer different questions — `Bus` is
/// what the CPU asks, this is what the clock tells — and because the tool
/// crates wrap a bus in layers of their own, each of which has to pass the
/// cycles through untouched.
pub trait Clocked {
    /// Advances every peripheral by `cycles`.
    fn tick(&mut self, cycles: u32);
}

/// A CPU and the machine it drives, stepping together.
///
/// Generic over the bus so that a tool can interpose on it — the boot
/// comparator watches every access — without either side being able to skip
/// the tick.
#[derive(Debug)]
pub struct System<B> {
    cpu: Cpu,
    bus: B,
}

impl<B: Bus + Clocked> System<B> {
    /// A system out of reset: the CPU's reset sequence has run against `bus`.
    ///
    /// Taking the CPU already built would let a caller keep a second handle on
    /// it, so this makes its own.
    pub fn new(mut bus: B) -> Self {
        let mut cpu = Cpu::new();
        cpu.reset(&mut bus);
        Self { cpu, bus }
    }

    /// A system built around a CPU somebody else has set up.
    ///
    /// For a test that wants a `PC` somewhere particular, or registers that
    /// tell one from another. It is the *stepping* that is confined to
    /// [`System::step`], not the setting-up.
    pub const fn with_cpu(cpu: Cpu, bus: B) -> Self {
        Self { cpu, bus }
    }

    /// One step of the machine: the CPU, then everything else by what it cost.
    ///
    /// # Errors
    ///
    /// Whatever the CPU traps on — an illegal opcode, or an undocumented one.
    /// The peripherals are not advanced by a step that trapped: no cycles were
    /// spent.
    pub fn step(&mut self) -> Result<Step, Trap> {
        let step = self.cpu.step(&mut self.bus)?;
        self.bus.tick(u32::from(step.cycles));
        Ok(step)
    }

    /// The CPU, to look at.
    ///
    /// Shared, deliberately: see the module docs.
    #[must_use]
    pub const fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    /// The machine, to look at.
    #[must_use]
    pub const fn bus(&self) -> &B {
        &self.bus
    }

    /// The machine, to change — to load a program, or to press a key.
    ///
    /// Writing memory does not advance anything, so this opens no hole: what
    /// [`System`] is guarding is the CPU's step, not the bus.
    pub const fn bus_mut(&mut self) -> &mut B {
        &mut self.bus
    }

    /// The two halves back, once the run is over.
    #[must_use]
    pub fn into_parts(self) -> (Cpu, B) {
        (self.cpu, self.bus)
    }
}

#[cfg(test)]
mod tests {
    use m6809::FlatBus;

    use super::*;

    /// A flat memory that counts the cycles it is told about.
    #[derive(Debug)]
    struct Counting {
        mem: FlatBus,
        ticked: u32,
        ticks: usize,
    }

    impl Bus for Counting {
        fn read(&mut self, addr: u16) -> u8 {
            self.mem.read(addr)
        }

        fn write(&mut self, addr: u16, value: u8) {
            self.mem.write(addr, value);
        }
    }

    impl Clocked for Counting {
        fn tick(&mut self, cycles: u32) {
            self.ticked += cycles;
            self.ticks += 1;
        }
    }

    fn counting(program: &[u8]) -> Counting {
        let mut mem = FlatBus::new();
        mem.load(0x1000, program);
        Counting {
            mem,
            ticked: 0,
            ticks: 0,
        }
    }

    /// The whole point: a step advances the peripherals by exactly what the
    /// instruction cost, and by nothing else.
    #[test]
    fn a_step_ticks_the_machine_by_the_cycles_the_instruction_took() {
        // NOP, NOP, LDA #$42 — 2, 2 and 2 cycles.
        let mut system = System::with_cpu(Cpu::new(), counting(&[0x12, 0x12, 0x86, 0x42]));
        system.cpu.pc = 0x1000;

        let mut expected = 0;
        for _ in 0..3 {
            let step = system.step().expect("should not trap");
            expected += u32::from(step.cycles);
            assert_eq!(system.bus().ticked, expected);
        }
        assert_eq!(
            system.bus().ticks,
            3,
            "one tick per step, not one per cycle"
        );
        assert_eq!(
            u64::from(system.bus().ticked),
            system.cpu().cycles,
            "and the machine has been told about every cycle the CPU charged"
        );
    }

    /// A trapped step spends no cycles, so it ticks nothing.
    #[test]
    fn a_step_that_traps_ticks_nothing() {
        // $02 is not an opcode this CPU runs: an undocumented NEG-or-COM by
        // the carry, which `m6809` refuses. ($01 would not do — it is an
        // exact alias of $00 and runs.)
        let mut system = System::with_cpu(Cpu::new(), counting(&[0x02]));
        system.cpu.pc = 0x1000;

        assert!(system.step().is_err());
        assert_eq!(system.bus().ticked, 0);
        assert_eq!(system.bus().ticks, 0);
    }
}
