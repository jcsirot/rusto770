//! The CPU state and effective address computation.

use crate::bus::Bus;
use crate::flags::Ccr;
use crate::indexed::{IndexMode, IndexReg, Indexed};

/// The interrupt vectors, at the top of the address space.
pub mod vectors {
    pub const RESERVED: u16 = 0xFFF0;
    pub const SWI3: u16 = 0xFFF2;
    pub const SWI2: u16 = 0xFFF4;
    pub const FIRQ: u16 = 0xFFF6;
    pub const IRQ: u16 = 0xFFF8;
    pub const SWI: u16 = 0xFFFA;
    pub const NMI: u16 = 0xFFFC;
    pub const RESET: u16 = 0xFFFE;
}

/// What the CPU is doing between instructions.
///
/// `CWAI` and `SYNC` both stop fetching until an interrupt arrives. They are
/// not the same stop: `CWAI` has already stacked the machine state and will
/// vector when the interrupt comes, while `SYNC` has stacked nothing and may
/// simply resume at the next instruction.
///
/// A stopped CPU is still clocked: every [`Cpu::step`][crate::Cpu::step] that
/// finds it stopped burns one cycle, including the one that finally sees the
/// line. That is where the "≥" in the datasheet's `≥20` for `CWAI` and `≥4`
/// for `SYNC` goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CpuState {
    /// Fetching and executing normally.
    #[default]
    Running,
    /// Stopped by `CWAI`. The machine state is already on the S stack, so the
    /// interrupt that wakes it must not stack it again.
    Waiting,
    /// Stopped by `SYNC`, waiting for an interrupt line to go low. If the
    /// interrupt turns out to be masked, execution resumes at the next
    /// instruction instead of vectoring.
    ///
    /// Real silicon wants the line held low for three cycles before it takes
    /// the interrupt, and one cycle to leave this state at all. We sample
    /// between instructions and cannot see a three-cycle window, so a line
    /// that is asserted when we look is taken as asserted long enough. It is
    /// a limitation, not a decision: a program that pulses a line for one or
    /// two cycles to break a `SYNC` without invoking the handler will be
    /// emulated as if it had invoked it.
    Synced,
}

/// The complete state of an MC6809.
///
/// A and B are stored separately rather than as a 16-bit D: 8-bit accesses
/// dominate by far in real code, and recomposing D in the rare instructions
/// that need it costs one shift.
///
/// With the `serde` feature it serializes whole, the three `NMI` fields that
/// are not `pub` included: a save state that dropped a latched edge or the
/// inhibit RESET put up would resume a different CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Cpu {
    /// Accumulator A (high byte of D).
    pub a: u8,
    /// Accumulator B (low byte of D).
    pub b: u8,
    /// Index register X.
    pub x: u16,
    /// Index register Y.
    pub y: u16,
    /// User stack pointer.
    pub u: u16,
    /// System stack pointer (the one interrupts use).
    pub s: u16,
    /// Program counter.
    pub pc: u16,
    /// Direct page register: supplies the high byte in direct mode.
    pub dp: u8,
    /// Condition code register.
    pub cc: Ccr,
    /// Cycle counter since power-on.
    ///
    /// At 64 bits, it will not overflow for several hundred thousand years at
    /// 1 MHz. It is the reference clock for the whole machine: it is what
    /// timestamps the writes to the audio DAC.
    pub cycles: u64,
    /// Whether the CPU is running or stopped by `CWAI` / `SYNC`.
    pub state: CpuState,
    /// The `NMI` line as it was last sampled.
    ///
    /// `NMI` is edge-triggered, so the level alone never says whether an
    /// interrupt is due: it takes the previous level to spot the transition.
    pub(crate) nmi_line: bool,
    /// An `NMI` edge that has been seen and not yet serviced.
    ///
    /// The latch is what makes the edge survive until the CPU is between
    /// instructions and willing to look at it. It is cleared when the `NMI`
    /// is taken, and nowhere else.
    pub(crate) nmi_latched: bool,
    /// Whether `NMI` is allowed at all.
    ///
    /// RESET blocks it until the program has loaded `S` once: an `NMI`
    /// arriving before that would push twelve bytes into whatever `S` happens
    /// to hold. [`Cpu::reset`] puts the inhibit up and `LDS` takes it down.
    pub(crate) nmi_armed: bool,
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}

impl Cpu {
    /// A CPU just after power-on, before RESET.
    ///
    /// The real 6809 guarantees nothing about A, B, X, Y, U and DP at startup:
    /// they are zeroed here so that tests are reproducible.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            a: 0,
            b: 0,
            x: 0,
            y: 0,
            u: 0,
            s: 0,
            pc: 0,
            dp: 0,
            cc: Ccr::RESET,
            cycles: 0,
            state: CpuState::Running,
            nmi_line: false,
            nmi_latched: false,
            nmi_armed: false,
        }
    }

    /// Applies a RESET: DP zeroed, IRQ and FIRQ masked, `NMI` inhibited until
    /// the first `LDS`, PC loaded from the `$FFFE` vector.
    ///
    /// The sampled `NMI` level survives on purpose. It is a fact about the
    /// wire, not about the CPU, and forgetting it would invent an edge out of
    /// a line that never moved.
    pub fn reset<B: Bus>(&mut self, bus: &mut B) {
        self.dp = 0;
        self.cc.set(Ccr::F | Ccr::I);
        self.state = CpuState::Running;
        self.nmi_armed = false;
        self.nmi_latched = false;
        self.pc = bus.read_u16(vectors::RESET);
    }

    /// The D accumulator, concatenation of A (high) and B (low).
    #[must_use]
    pub const fn d(&self) -> u16 {
        ((self.a as u16) << 8) | self.b as u16
    }

    /// Writes the D accumulator.
    pub const fn set_d(&mut self, value: u16) {
        self.a = (value >> 8) as u8;
        self.b = value as u8;
    }

    /// Reads one of the four registers usable as the base of an indexed mode.
    #[must_use]
    pub const fn index_reg(&self, reg: IndexReg) -> u16 {
        match reg {
            IndexReg::X => self.x,
            IndexReg::Y => self.y,
            IndexReg::U => self.u,
            IndexReg::S => self.s,
        }
    }

    /// Writes one of the four index registers.
    pub const fn set_index_reg(&mut self, reg: IndexReg, value: u16) {
        match reg {
            IndexReg::X => self.x = value,
            IndexReg::Y => self.y = value,
            IndexReg::U => self.u = value,
            IndexReg::S => self.s = value,
        }
    }

    /// Reads the byte pointed to by PC and advances PC.
    pub fn fetch_u8<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let byte = bus.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        byte
    }

    /// Reads the word pointed to by PC and advances PC by two.
    pub fn fetch_u16<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let hi = self.fetch_u8(bus);
        let lo = self.fetch_u8(bus);
        u16::from_be_bytes([hi, lo])
    }

    /// Effective address in direct mode: DP supplies the high byte.
    pub fn ea_direct<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let lo = self.fetch_u8(bus);
        u16::from_be_bytes([self.dp, lo])
    }

    /// Effective address in extended mode: two bytes in the stream.
    pub fn ea_extended<B: Bus>(&mut self, bus: &mut B) -> u16 {
        self.fetch_u16(bus)
    }

    /// Consumes an indexed postbyte and its operands, without evaluating them.
    ///
    /// Separate from evaluation because the disassembler needs it without
    /// wanting the side effects, and because it settles the ordering question
    /// cleanly: on return, PC points at the next instruction, which is exactly
    /// what the `,PCR` modes need.
    pub fn fetch_indexed<B: Bus>(&mut self, bus: &mut B) -> Indexed {
        let postbyte = self.fetch_u8(bus);
        let mut operands = [0u8; 2];
        for slot in operands
            .iter_mut()
            .take(Indexed::operand_len(postbyte) as usize)
        {
            *slot = self.fetch_u8(bus);
        }
        crate::indexed::decode(postbyte, operands)
    }

    /// Evaluates an already-fetched indexed mode, applying its side effects.
    ///
    /// Auto-increments and auto-decrements modify the base register here and
    /// nowhere else. Indirection triggers a 16-bit read.
    ///
    /// # Panics
    ///
    /// Never. An undefined postbyte returns address `$0000` rather than
    /// panicking: it is up to the caller to test [`Indexed::is_undefined`] and
    /// log it if it wants to.
    pub fn eval_indexed<B: Bus>(&mut self, ix: Indexed, bus: &mut B) -> u16 {
        let base = match ix.mode {
            IndexMode::NoOffset(r) => self.index_reg(r),
            IndexMode::Offset5(r, n) | IndexMode::Offset8(r, n) => {
                self.index_reg(r).wrapping_add(n as i16 as u16)
            }
            IndexMode::Offset16(r, n) => self.index_reg(r).wrapping_add(n as u16),
            // A and B are sign-extended to 16 bits before the addition.
            IndexMode::AccA(r) => self.index_reg(r).wrapping_add(self.a as i8 as i16 as u16),
            IndexMode::AccB(r) => self.index_reg(r).wrapping_add(self.b as i8 as i16 as u16),
            // D is a full word: signed or not, addition modulo 2^16 is the
            // same operation.
            IndexMode::AccD(r) => self.index_reg(r).wrapping_add(self.d()),
            IndexMode::PostInc1(r) => {
                let v = self.index_reg(r);
                self.set_index_reg(r, v.wrapping_add(1));
                v
            }
            IndexMode::PostInc2(r) => {
                let v = self.index_reg(r);
                self.set_index_reg(r, v.wrapping_add(2));
                v
            }
            IndexMode::PreDec1(r) => {
                let v = self.index_reg(r).wrapping_sub(1);
                self.set_index_reg(r, v);
                v
            }
            IndexMode::PreDec2(r) => {
                let v = self.index_reg(r).wrapping_sub(2);
                self.set_index_reg(r, v);
                v
            }
            // PC already points at the next instruction: that is the reference.
            IndexMode::PcRel8(n) => self.pc.wrapping_add(n as i16 as u16),
            IndexMode::PcRel16(n) => self.pc.wrapping_add(n as u16),
            IndexMode::ExtendedIndirect(addr) => addr,
            IndexMode::Invalid(_) => 0,
        };

        if ix.indirect {
            bus.read_u16(base)
        } else {
            base
        }
    }

    /// Fetches an indexed postbyte and returns the effective address, counting
    /// the extra cycles. The normal path during execution.
    pub fn ea_indexed<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let ix = self.fetch_indexed(bus);
        self.cycles += u64::from(ix.extra_cycles());
        self.eval_indexed(ix, bus)
    }
}
