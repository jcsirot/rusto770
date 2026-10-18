//! Instruction execution.
//!
//! The dispatcher is an explicit `match` per page, one arm per opcode, each
//! delegating to a helper.
//!
//! There are three pages. Page 1 is unprefixed; `$10` escapes to page 2 and
//! `$11` escapes to page 3.
//!
//! Cycle accounting has two halves. The base cost comes from
//! [`OPCODES`][crate::opcodes::OPCODES]; anything an addressing mode adds on
//! top is added by the addressing code itself. Both land in [`Cpu::cycles`].

// One arm per opcode makes the dispatch functions long.
#![allow(clippy::too_many_lines)]

use crate::alu::{self, Alu8, Alu16};
use crate::bus::Bus;
use crate::cpu::{Cpu, CpuState, vectors};
use crate::flags::Ccr;
use crate::indexed::IndexReg;
use crate::opcodes::{MemMode, Page, Src8, Src16, lookup};
use crate::stack::{PUSH_ORDER, RegisterSet, StackReg, StackedReg};
use crate::transfer::{PairError, TransferReg};

/// What one [`Cpu::step`] did, and what it cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    /// Cycles charged by this step. Also added to [`Cpu::cycles`].
    pub cycles: u8,
    /// Which of the three things a step can do this one did.
    pub kind: StepKind,
}

/// The three things one [`Cpu::step`] can do.
///
/// A step does exactly one of them, and only [`StepKind::Instruction`]
/// corresponds to a line in an instruction trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    /// One instruction was fetched and executed.
    ///
    /// This includes a `SYNC` woken by a **masked** interrupt: no vector is
    /// taken, the CPU resumes, and the next instruction runs inside the same
    /// step, with the wait cycle folded into [`Step::cycles`].
    Instruction,
    /// A hardware interrupt was taken; no instruction ran.
    ///
    /// The frame, the masks and the vector fetch all happened, and the next
    /// step will execute the handler's first instruction.
    Interrupt,
    /// The CPU is stopped by `CWAI` or `SYNC` and burned a wait cycle.
    ///
    /// Nothing was fetched and no line was seen.
    Idle,
}

/// Something the CPU cannot carry out.
///
/// A trap is returned to the caller; the CPU is not halted. When one is
/// returned, PC has already moved past the offending opcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trap {
    /// An opcode with no implementation, and the page it was read from.
    ///
    /// The undocumented opcodes, except the aliases in
    /// [`ALIASES`][crate::opcodes::ALIASES].
    IllegalOpcode { page: Page, opcode: u8 },
    /// A `TFR` or `EXG` postbyte naming a transfer this CPU will not perform:
    /// two registers of different widths, or a code that names no register.
    ///
    /// The opcode is legal; it is the postbyte that is refused.
    ///
    /// `opcode` says whether it was `TFR` or `EXG`; `postbyte` is the byte as
    /// read, and `reason` says what is wrong with it. PC has moved past both
    /// bytes.
    IllegalRegisterPair {
        opcode: u8,
        postbyte: u8,
        reason: PairError,
    },
}

/// One of the three hardware interrupt lines, once the CPU has decided to
/// take it.
///
/// The three sequences differ in what they stack, what they leave in E, which
/// masks they set afterwards, and which vector they read; each is one method
/// here.
///
/// Source: MC6809 datasheet, "Interrupt Capabilities", and the programming
/// manual's section 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Interrupt {
    Nmi,
    Firq,
    Irq,
}

impl Interrupt {
    /// Where the handler's address is read from.
    const fn vector(self) -> u16 {
        match self {
            Self::Nmi => vectors::NMI,
            Self::Firq => vectors::FIRQ,
            Self::Irq => vectors::IRQ,
        }
    }

    /// What the sequence stacks: three bytes for `FIRQ`, twelve for the others.
    const fn frame(self) -> RegisterSet {
        match self {
            Self::Firq => RegisterSet::FAST,
            Self::Nmi | Self::Irq => RegisterSet::ALL,
        }
    }

    /// What E says about the frame this sequence leaves behind: clear for
    /// `FIRQ`, set for the others. `RTI` reads it to size the frame.
    const fn entire(self) -> bool {
        !matches!(self, Self::Firq)
    }

    /// The masks the sequence sets *after* stacking.
    ///
    /// `IRQ` sets `I` alone; `NMI` and `FIRQ` set `F` and `I`.
    const fn masks(self) -> u8 {
        match self {
            Self::Irq => Ccr::I,
            Self::Nmi | Self::Firq => Ccr::F | Ccr::I,
        }
    }

    /// The cost of the full sequence, stacking included.
    ///
    /// Datasheet: 19 cycles for the twelve-byte frames, 10 for `FIRQ`'s three
    /// (five cycles of overhead, one per byte stacked, two for the vector).
    const fn cycles(self) -> u8 {
        match self {
            Self::Firq => 10,
            Self::Nmi | Self::Irq => 19,
        }
    }
}

/// The three interrupt lines as sampled at one instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Lines {
    /// Whether anything at all is asking, mask or no mask. This is what
    /// `SYNC` waits for: a masked line still wakes it.
    any: bool,
    /// The interrupt the CPU would take right now, priority and masks
    /// applied. `None` when every asserted line is masked.
    taken: Option<Interrupt>,
}

/// Which 8-bit accumulator an instruction works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reg8 {
    A,
    B,
}

/// Which 16-bit register an instruction works on.
///
/// `D` is A and B read together, see [`Cpu::d`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reg16 {
    D,
    X,
    Y,
    U,
    S,
}

/// The three operations of the 16-bit ALU block.
///
/// There is no `Adc` or `Sbc`: the 6809 has no `ADCD` or `SBCD`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Alu16Op {
    Add,
    Sub,
    Cmp,
}

/// The nine operations of the 8-bit ALU block.
///
/// `Cmp` and `Bit` are `Sub` and `And` with the result discarded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AluOp {
    Add,
    Adc,
    Sub,
    Sbc,
    Cmp,
    And,
    Bit,
    Or,
    Eor,
}

/// The eleven operations of the read-modify-write block.
///
/// `Asl` covers `LSL` too: they are one opcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RmwOp {
    Neg,
    Com,
    Lsr,
    Ror,
    Asr,
    Asl,
    Rol,
    Dec,
    Inc,
    Tst,
    Clr,
}

impl RmwOp {
    /// True for the ten operations that store their result back.
    ///
    /// Only `TST` does not.
    const fn writes_back(self) -> bool {
        !matches!(self, Self::Tst)
    }
}

/// Which of the two register-pair instructions is running.
///
/// They share a postbyte and differ only in whether the source keeps its
/// value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pairwise {
    /// `TFR`: the source is copied to the destination and keeps its value.
    Transfer,
    /// `EXG`: the two registers swap.
    Exchange,
}

/// A branch condition, read straight off CC.
///
/// The order matches the low nibble of the short-branch opcodes `$20`-`$2F`,
/// and page 2's long forms use the same order one byte later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Condition {
    Always,
    Never,
    Hi,
    Ls,
    Cc,
    Cs,
    Ne,
    Eq,
    Vc,
    Vs,
    Pl,
    Mi,
    Ge,
    Lt,
    Gt,
    Le,
}

impl AluOp {
    /// True for the two operations that compute a result and discard it.
    const fn discards_result(self) -> bool {
        matches!(self, Self::Cmp | Self::Bit)
    }
}

impl Cpu {
    /// Fetches and executes one instruction, or takes an interrupt, or burns
    /// one wait cycle of a `CWAI` / `SYNC`.
    ///
    /// Returns what the step did and what it cost, or the trap that stopped
    /// it. [`Cpu::cycles`] is advanced either way.
    ///
    /// The [`kind`][Step::kind] says whether an instruction ran, an interrupt
    /// was taken, or the CPU idled.
    ///
    /// The three interrupt lines are sampled before the opcode fetch, between
    /// instructions. An `ANDCC` that unmasks an interrupt is followed
    /// immediately by it.
    pub fn step<B: Bus>(&mut self, bus: &mut B) -> Result<Step, Trap> {
        let before = self.cycles;
        let lines = self.sample_lines(bus);

        let vectored = |cpu: &Self| Step {
            cycles: (cpu.cycles - before) as u8,
            kind: StepKind::Interrupt,
        };

        match self.state {
            CpuState::Running => {
                if let Some(int) = lines.taken {
                    self.take_interrupt(bus, int);
                    return Ok(vectored(self));
                }
            }
            // The step costs a cycle whether or not it sees the line.
            CpuState::Waiting => {
                self.cycles += 1;
                let Some(int) = lines.taken else {
                    return Ok(Step {
                        cycles: 1,
                        kind: StepKind::Idle,
                    });
                };
                self.wake_from_cwai(bus, int);
                return Ok(vectored(self));
            }
            CpuState::Synced => {
                self.cycles += 1;
                if !lines.any {
                    return Ok(Step {
                        cycles: 1,
                        kind: StepKind::Idle,
                    });
                }
                self.state = CpuState::Running;
                if let Some(int) = lines.taken {
                    self.take_interrupt(bus, int);
                    return Ok(vectored(self));
                }
                // Masked: nothing is stacked, no vector is taken, and the next
                // instruction runs in this step, wait cycle included.
            }
        }

        let opcode = self.fetch_u8(bus);

        // `$10` and `$11` escape to pages 2 and 3 and charge nothing: those
        // counts include the prefix fetch.
        match opcode {
            0x10 => {
                let opcode = self.fetch_u8(bus);
                self.execute_page2(opcode, bus)?;
            }
            0x11 => {
                let opcode = self.fetch_u8(bus);
                self.execute_page3(opcode, bus)?;
            }
            _ => self.execute_page1(opcode, bus)?,
        }

        Ok(Step {
            cycles: (self.cycles - before) as u8,
            kind: StepKind::Instruction,
        })
    }

    /// Executes one already-fetched unprefixed opcode.
    fn execute_page1<B: Bus>(&mut self, opcode: u8, bus: &mut B) -> Result<(), Trap> {
        self.cycles += u64::from(lookup(Page::One, opcode).cycles);

        match opcode {
            // NOP; $1B is an alias, see `opcodes::ALIASES`.
            0x12 | 0x1B => {}

            0x16 => self.long_branch_always(bus), // LBRA

            0x0E => self.jmp(bus, MemMode::Direct),
            0x6E => self.jmp(bus, MemMode::Indexed),
            0x7E => self.jmp(bus, MemMode::Extended),

            0x8D => self.bsr(bus),
            0x17 => self.long_bsr(bus),
            0x9D => self.jsr(bus, MemMode::Direct),
            0xAD => self.jsr(bus, MemMode::Indexed),
            0xBD => self.jsr(bus, MemMode::Extended),
            0x39 => self.rts(bus),

            0x34 => self.push_instruction(bus, StackReg::S),
            0x35 => self.pull_instruction(bus, StackReg::S),
            0x36 => self.push_instruction(bus, StackReg::U),
            0x37 => self.pull_instruction(bus, StackReg::U),

            0x3B => self.rti(bus),
            0x3F => self.software_interrupt(bus, vectors::SWI, true),
            0x3C => self.cwai(bus),
            0x13 => self.state = CpuState::Synced, // SYNC

            0x20 => self.branch(bus, Condition::Always),
            0x21 => self.branch(bus, Condition::Never),
            0x22 => self.branch(bus, Condition::Hi),
            0x23 => self.branch(bus, Condition::Ls),
            0x24 => self.branch(bus, Condition::Cc),
            0x25 => self.branch(bus, Condition::Cs),
            0x26 => self.branch(bus, Condition::Ne),
            0x27 => self.branch(bus, Condition::Eq),
            0x28 => self.branch(bus, Condition::Vc),
            0x29 => self.branch(bus, Condition::Vs),
            0x2A => self.branch(bus, Condition::Pl),
            0x2B => self.branch(bus, Condition::Mi),
            0x2C => self.branch(bus, Condition::Ge),
            0x2D => self.branch(bus, Condition::Lt),
            0x2E => self.branch(bus, Condition::Gt),
            0x2F => self.branch(bus, Condition::Le),

            0x86 => self.ld8(bus, Src8::Immediate, Reg8::A),
            0x96 => self.ld8(bus, Src8::Direct, Reg8::A),
            0xA6 => self.ld8(bus, Src8::Indexed, Reg8::A),
            0xB6 => self.ld8(bus, Src8::Extended, Reg8::A),

            0xC6 => self.ld8(bus, Src8::Immediate, Reg8::B),
            0xD6 => self.ld8(bus, Src8::Direct, Reg8::B),
            0xE6 => self.ld8(bus, Src8::Indexed, Reg8::B),
            0xF6 => self.ld8(bus, Src8::Extended, Reg8::B),

            0x97 => self.st8(bus, MemMode::Direct, Reg8::A),
            0xA7 => self.st8(bus, MemMode::Indexed, Reg8::A),
            0xB7 => self.st8(bus, MemMode::Extended, Reg8::A),

            0xD7 => self.st8(bus, MemMode::Direct, Reg8::B),
            0xE7 => self.st8(bus, MemMode::Indexed, Reg8::B),
            0xF7 => self.st8(bus, MemMode::Extended, Reg8::B),

            0x80 => self.alu8(bus, Src8::Immediate, Reg8::A, AluOp::Sub),
            0x90 => self.alu8(bus, Src8::Direct, Reg8::A, AluOp::Sub),
            0xA0 => self.alu8(bus, Src8::Indexed, Reg8::A, AluOp::Sub),
            0xB0 => self.alu8(bus, Src8::Extended, Reg8::A, AluOp::Sub),

            0xC0 => self.alu8(bus, Src8::Immediate, Reg8::B, AluOp::Sub),
            0xD0 => self.alu8(bus, Src8::Direct, Reg8::B, AluOp::Sub),
            0xE0 => self.alu8(bus, Src8::Indexed, Reg8::B, AluOp::Sub),
            0xF0 => self.alu8(bus, Src8::Extended, Reg8::B, AluOp::Sub),

            0x81 => self.alu8(bus, Src8::Immediate, Reg8::A, AluOp::Cmp),
            0x91 => self.alu8(bus, Src8::Direct, Reg8::A, AluOp::Cmp),
            0xA1 => self.alu8(bus, Src8::Indexed, Reg8::A, AluOp::Cmp),
            0xB1 => self.alu8(bus, Src8::Extended, Reg8::A, AluOp::Cmp),

            0xC1 => self.alu8(bus, Src8::Immediate, Reg8::B, AluOp::Cmp),
            0xD1 => self.alu8(bus, Src8::Direct, Reg8::B, AluOp::Cmp),
            0xE1 => self.alu8(bus, Src8::Indexed, Reg8::B, AluOp::Cmp),
            0xF1 => self.alu8(bus, Src8::Extended, Reg8::B, AluOp::Cmp),

            0x82 => self.alu8(bus, Src8::Immediate, Reg8::A, AluOp::Sbc),
            0x92 => self.alu8(bus, Src8::Direct, Reg8::A, AluOp::Sbc),
            0xA2 => self.alu8(bus, Src8::Indexed, Reg8::A, AluOp::Sbc),
            0xB2 => self.alu8(bus, Src8::Extended, Reg8::A, AluOp::Sbc),

            0xC2 => self.alu8(bus, Src8::Immediate, Reg8::B, AluOp::Sbc),
            0xD2 => self.alu8(bus, Src8::Direct, Reg8::B, AluOp::Sbc),
            0xE2 => self.alu8(bus, Src8::Indexed, Reg8::B, AluOp::Sbc),
            0xF2 => self.alu8(bus, Src8::Extended, Reg8::B, AluOp::Sbc),

            0x84 => self.alu8(bus, Src8::Immediate, Reg8::A, AluOp::And),
            0x94 => self.alu8(bus, Src8::Direct, Reg8::A, AluOp::And),
            0xA4 => self.alu8(bus, Src8::Indexed, Reg8::A, AluOp::And),
            0xB4 => self.alu8(bus, Src8::Extended, Reg8::A, AluOp::And),

            0xC4 => self.alu8(bus, Src8::Immediate, Reg8::B, AluOp::And),
            0xD4 => self.alu8(bus, Src8::Direct, Reg8::B, AluOp::And),
            0xE4 => self.alu8(bus, Src8::Indexed, Reg8::B, AluOp::And),
            0xF4 => self.alu8(bus, Src8::Extended, Reg8::B, AluOp::And),

            0x85 => self.alu8(bus, Src8::Immediate, Reg8::A, AluOp::Bit),
            0x95 => self.alu8(bus, Src8::Direct, Reg8::A, AluOp::Bit),
            0xA5 => self.alu8(bus, Src8::Indexed, Reg8::A, AluOp::Bit),
            0xB5 => self.alu8(bus, Src8::Extended, Reg8::A, AluOp::Bit),

            0xC5 => self.alu8(bus, Src8::Immediate, Reg8::B, AluOp::Bit),
            0xD5 => self.alu8(bus, Src8::Direct, Reg8::B, AluOp::Bit),
            0xE5 => self.alu8(bus, Src8::Indexed, Reg8::B, AluOp::Bit),
            0xF5 => self.alu8(bus, Src8::Extended, Reg8::B, AluOp::Bit),

            0x88 => self.alu8(bus, Src8::Immediate, Reg8::A, AluOp::Eor),
            0x98 => self.alu8(bus, Src8::Direct, Reg8::A, AluOp::Eor),
            0xA8 => self.alu8(bus, Src8::Indexed, Reg8::A, AluOp::Eor),
            0xB8 => self.alu8(bus, Src8::Extended, Reg8::A, AluOp::Eor),

            0xC8 => self.alu8(bus, Src8::Immediate, Reg8::B, AluOp::Eor),
            0xD8 => self.alu8(bus, Src8::Direct, Reg8::B, AluOp::Eor),
            0xE8 => self.alu8(bus, Src8::Indexed, Reg8::B, AluOp::Eor),
            0xF8 => self.alu8(bus, Src8::Extended, Reg8::B, AluOp::Eor),

            0x89 => self.alu8(bus, Src8::Immediate, Reg8::A, AluOp::Adc),
            0x99 => self.alu8(bus, Src8::Direct, Reg8::A, AluOp::Adc),
            0xA9 => self.alu8(bus, Src8::Indexed, Reg8::A, AluOp::Adc),
            0xB9 => self.alu8(bus, Src8::Extended, Reg8::A, AluOp::Adc),

            0xC9 => self.alu8(bus, Src8::Immediate, Reg8::B, AluOp::Adc),
            0xD9 => self.alu8(bus, Src8::Direct, Reg8::B, AluOp::Adc),
            0xE9 => self.alu8(bus, Src8::Indexed, Reg8::B, AluOp::Adc),
            0xF9 => self.alu8(bus, Src8::Extended, Reg8::B, AluOp::Adc),

            0x8A => self.alu8(bus, Src8::Immediate, Reg8::A, AluOp::Or),
            0x9A => self.alu8(bus, Src8::Direct, Reg8::A, AluOp::Or),
            0xAA => self.alu8(bus, Src8::Indexed, Reg8::A, AluOp::Or),
            0xBA => self.alu8(bus, Src8::Extended, Reg8::A, AluOp::Or),

            0xCA => self.alu8(bus, Src8::Immediate, Reg8::B, AluOp::Or),
            0xDA => self.alu8(bus, Src8::Direct, Reg8::B, AluOp::Or),
            0xEA => self.alu8(bus, Src8::Indexed, Reg8::B, AluOp::Or),
            0xFA => self.alu8(bus, Src8::Extended, Reg8::B, AluOp::Or),

            0x8B => self.alu8(bus, Src8::Immediate, Reg8::A, AluOp::Add),
            0x9B => self.alu8(bus, Src8::Direct, Reg8::A, AluOp::Add),
            0xAB => self.alu8(bus, Src8::Indexed, Reg8::A, AluOp::Add),
            0xBB => self.alu8(bus, Src8::Extended, Reg8::A, AluOp::Add),

            0xCB => self.alu8(bus, Src8::Immediate, Reg8::B, AluOp::Add),
            0xDB => self.alu8(bus, Src8::Direct, Reg8::B, AluOp::Add),
            0xEB => self.alu8(bus, Src8::Indexed, Reg8::B, AluOp::Add),
            0xFB => self.alu8(bus, Src8::Extended, Reg8::B, AluOp::Add),

            0x83 => self.alu16(bus, Src16::Immediate, Reg16::D, Alu16Op::Sub),
            0x93 => self.alu16(bus, Src16::Direct, Reg16::D, Alu16Op::Sub),
            0xA3 => self.alu16(bus, Src16::Indexed, Reg16::D, Alu16Op::Sub),
            0xB3 => self.alu16(bus, Src16::Extended, Reg16::D, Alu16Op::Sub),

            0xC3 => self.alu16(bus, Src16::Immediate, Reg16::D, Alu16Op::Add),
            0xD3 => self.alu16(bus, Src16::Direct, Reg16::D, Alu16Op::Add),
            0xE3 => self.alu16(bus, Src16::Indexed, Reg16::D, Alu16Op::Add),
            0xF3 => self.alu16(bus, Src16::Extended, Reg16::D, Alu16Op::Add),

            0x8C => self.alu16(bus, Src16::Immediate, Reg16::X, Alu16Op::Cmp),
            0x9C => self.alu16(bus, Src16::Direct, Reg16::X, Alu16Op::Cmp),
            0xAC => self.alu16(bus, Src16::Indexed, Reg16::X, Alu16Op::Cmp),
            0xBC => self.alu16(bus, Src16::Extended, Reg16::X, Alu16Op::Cmp),

            0x8E => self.ld16(bus, Src16::Immediate, Reg16::X),
            0x9E => self.ld16(bus, Src16::Direct, Reg16::X),
            0xAE => self.ld16(bus, Src16::Indexed, Reg16::X),
            0xBE => self.ld16(bus, Src16::Extended, Reg16::X),

            0x9F => self.st16(bus, MemMode::Direct, Reg16::X),
            0xAF => self.st16(bus, MemMode::Indexed, Reg16::X),
            0xBF => self.st16(bus, MemMode::Extended, Reg16::X),

            0xCC => self.ld16(bus, Src16::Immediate, Reg16::D),
            0xDC => self.ld16(bus, Src16::Direct, Reg16::D),
            0xEC => self.ld16(bus, Src16::Indexed, Reg16::D),
            0xFC => self.ld16(bus, Src16::Extended, Reg16::D),

            0xDD => self.st16(bus, MemMode::Direct, Reg16::D),
            0xED => self.st16(bus, MemMode::Indexed, Reg16::D),
            0xFD => self.st16(bus, MemMode::Extended, Reg16::D),

            0xCE => self.ld16(bus, Src16::Immediate, Reg16::U),
            0xDE => self.ld16(bus, Src16::Direct, Reg16::U),
            0xEE => self.ld16(bus, Src16::Indexed, Reg16::U),
            0xFE => self.ld16(bus, Src16::Extended, Reg16::U),

            0xDF => self.st16(bus, MemMode::Direct, Reg16::U),
            0xEF => self.st16(bus, MemMode::Indexed, Reg16::U),
            0xFF => self.st16(bus, MemMode::Extended, Reg16::U),

            // $x1 is an alias of $x0, see `opcodes::ALIASES`.
            0x00 | 0x01 => self.rmw_mem(bus, MemMode::Direct, RmwOp::Neg),
            0x40 | 0x41 => self.rmw_reg(Reg8::A, RmwOp::Neg),
            0x50 | 0x51 => self.rmw_reg(Reg8::B, RmwOp::Neg),
            0x60 | 0x61 => self.rmw_mem(bus, MemMode::Indexed, RmwOp::Neg),
            0x70 | 0x71 => self.rmw_mem(bus, MemMode::Extended, RmwOp::Neg),

            0x03 => self.rmw_mem(bus, MemMode::Direct, RmwOp::Com),
            0x43 => self.rmw_reg(Reg8::A, RmwOp::Com),
            0x53 => self.rmw_reg(Reg8::B, RmwOp::Com),
            0x63 => self.rmw_mem(bus, MemMode::Indexed, RmwOp::Com),
            0x73 => self.rmw_mem(bus, MemMode::Extended, RmwOp::Com),

            // $x5 is an alias of $x4.
            0x04 | 0x05 => self.rmw_mem(bus, MemMode::Direct, RmwOp::Lsr),
            0x44 | 0x45 => self.rmw_reg(Reg8::A, RmwOp::Lsr),
            0x54 | 0x55 => self.rmw_reg(Reg8::B, RmwOp::Lsr),
            0x64 | 0x65 => self.rmw_mem(bus, MemMode::Indexed, RmwOp::Lsr),
            0x74 | 0x75 => self.rmw_mem(bus, MemMode::Extended, RmwOp::Lsr),

            0x06 => self.rmw_mem(bus, MemMode::Direct, RmwOp::Ror),
            0x46 => self.rmw_reg(Reg8::A, RmwOp::Ror),
            0x56 => self.rmw_reg(Reg8::B, RmwOp::Ror),
            0x66 => self.rmw_mem(bus, MemMode::Indexed, RmwOp::Ror),
            0x76 => self.rmw_mem(bus, MemMode::Extended, RmwOp::Ror),

            0x07 => self.rmw_mem(bus, MemMode::Direct, RmwOp::Asr),
            0x47 => self.rmw_reg(Reg8::A, RmwOp::Asr),
            0x57 => self.rmw_reg(Reg8::B, RmwOp::Asr),
            0x67 => self.rmw_mem(bus, MemMode::Indexed, RmwOp::Asr),
            0x77 => self.rmw_mem(bus, MemMode::Extended, RmwOp::Asr),

            0x08 => self.rmw_mem(bus, MemMode::Direct, RmwOp::Asl),
            0x48 => self.rmw_reg(Reg8::A, RmwOp::Asl),
            0x58 => self.rmw_reg(Reg8::B, RmwOp::Asl),
            0x68 => self.rmw_mem(bus, MemMode::Indexed, RmwOp::Asl),
            0x78 => self.rmw_mem(bus, MemMode::Extended, RmwOp::Asl),

            0x09 => self.rmw_mem(bus, MemMode::Direct, RmwOp::Rol),
            0x49 => self.rmw_reg(Reg8::A, RmwOp::Rol),
            0x59 => self.rmw_reg(Reg8::B, RmwOp::Rol),
            0x69 => self.rmw_mem(bus, MemMode::Indexed, RmwOp::Rol),
            0x79 => self.rmw_mem(bus, MemMode::Extended, RmwOp::Rol),

            0x0A => self.rmw_mem(bus, MemMode::Direct, RmwOp::Dec),
            0x4A => self.rmw_reg(Reg8::A, RmwOp::Dec),
            0x5A => self.rmw_reg(Reg8::B, RmwOp::Dec),
            0x6A => self.rmw_mem(bus, MemMode::Indexed, RmwOp::Dec),
            0x7A => self.rmw_mem(bus, MemMode::Extended, RmwOp::Dec),

            0x0C => self.rmw_mem(bus, MemMode::Direct, RmwOp::Inc),
            0x4C => self.rmw_reg(Reg8::A, RmwOp::Inc),
            0x5C => self.rmw_reg(Reg8::B, RmwOp::Inc),
            0x6C => self.rmw_mem(bus, MemMode::Indexed, RmwOp::Inc),
            0x7C => self.rmw_mem(bus, MemMode::Extended, RmwOp::Inc),

            0x0D => self.rmw_mem(bus, MemMode::Direct, RmwOp::Tst),
            0x4D => self.rmw_reg(Reg8::A, RmwOp::Tst),
            0x5D => self.rmw_reg(Reg8::B, RmwOp::Tst),
            0x6D => self.rmw_mem(bus, MemMode::Indexed, RmwOp::Tst),
            0x7D => self.rmw_mem(bus, MemMode::Extended, RmwOp::Tst),

            0x0F => self.rmw_mem(bus, MemMode::Direct, RmwOp::Clr),
            0x4F => self.rmw_reg(Reg8::A, RmwOp::Clr),
            0x5F => self.rmw_reg(Reg8::B, RmwOp::Clr),
            0x6F => self.rmw_mem(bus, MemMode::Indexed, RmwOp::Clr),
            0x7F => self.rmw_mem(bus, MemMode::Extended, RmwOp::Clr),
            0x19 => self.daa(),
            0x1A => self.or_cc(bus),
            0x1C => self.and_cc(bus),
            0x1D => self.sex(),
            0x1E => self.register_pair(bus, opcode, Pairwise::Exchange)?,
            0x1F => self.register_pair(bus, opcode, Pairwise::Transfer)?,
            0x3A => self.abx(),
            0x3D => self.mul(),

            0x30 => self.lea(bus, IndexReg::X),
            0x31 => self.lea(bus, IndexReg::Y),
            0x32 => self.lea(bus, IndexReg::S),
            0x33 => self.lea(bus, IndexReg::U),

            _ => {
                return Err(Trap::IllegalOpcode {
                    page: Page::One,
                    opcode,
                });
            }
        }

        Ok(())
    }

    /// Executes one opcode that followed a `$10` prefix.
    fn execute_page2<B: Bus>(&mut self, opcode: u8, bus: &mut B) -> Result<(), Trap> {
        self.cycles += u64::from(lookup(Page::Two, opcode).cycles);

        match opcode {
            0x21 => self.long_branch(bus, Condition::Never),
            0x22 => self.long_branch(bus, Condition::Hi),
            0x23 => self.long_branch(bus, Condition::Ls),
            0x24 => self.long_branch(bus, Condition::Cc),
            0x25 => self.long_branch(bus, Condition::Cs),
            0x26 => self.long_branch(bus, Condition::Ne),
            0x27 => self.long_branch(bus, Condition::Eq),
            0x28 => self.long_branch(bus, Condition::Vc),
            0x29 => self.long_branch(bus, Condition::Vs),
            0x2A => self.long_branch(bus, Condition::Pl),
            0x2B => self.long_branch(bus, Condition::Mi),
            0x2C => self.long_branch(bus, Condition::Ge),
            0x2D => self.long_branch(bus, Condition::Lt),
            0x2E => self.long_branch(bus, Condition::Gt),
            0x2F => self.long_branch(bus, Condition::Le),

            // SWI2 and SWI3 stack everything like SWI but leave F and I alone.
            0x3F => self.software_interrupt(bus, vectors::SWI2, false),

            0x83 => self.alu16(bus, Src16::Immediate, Reg16::D, Alu16Op::Cmp),
            0x93 => self.alu16(bus, Src16::Direct, Reg16::D, Alu16Op::Cmp),
            0xA3 => self.alu16(bus, Src16::Indexed, Reg16::D, Alu16Op::Cmp),
            0xB3 => self.alu16(bus, Src16::Extended, Reg16::D, Alu16Op::Cmp),

            0x8C => self.alu16(bus, Src16::Immediate, Reg16::Y, Alu16Op::Cmp),
            0x9C => self.alu16(bus, Src16::Direct, Reg16::Y, Alu16Op::Cmp),
            0xAC => self.alu16(bus, Src16::Indexed, Reg16::Y, Alu16Op::Cmp),
            0xBC => self.alu16(bus, Src16::Extended, Reg16::Y, Alu16Op::Cmp),

            0x8E => self.ld16(bus, Src16::Immediate, Reg16::Y),
            0x9E => self.ld16(bus, Src16::Direct, Reg16::Y),
            0xAE => self.ld16(bus, Src16::Indexed, Reg16::Y),
            0xBE => self.ld16(bus, Src16::Extended, Reg16::Y),

            0x9F => self.st16(bus, MemMode::Direct, Reg16::Y),
            0xAF => self.st16(bus, MemMode::Indexed, Reg16::Y),
            0xBF => self.st16(bus, MemMode::Extended, Reg16::Y),

            // `ld16` arms NMI when loading S.
            0xCE => self.ld16(bus, Src16::Immediate, Reg16::S),
            0xDE => self.ld16(bus, Src16::Direct, Reg16::S),
            0xEE => self.ld16(bus, Src16::Indexed, Reg16::S),
            0xFE => self.ld16(bus, Src16::Extended, Reg16::S),

            0xDF => self.st16(bus, MemMode::Direct, Reg16::S),
            0xEF => self.st16(bus, MemMode::Indexed, Reg16::S),
            0xFF => self.st16(bus, MemMode::Extended, Reg16::S),

            _ => {
                return Err(Trap::IllegalOpcode {
                    page: Page::Two,
                    opcode,
                });
            }
        }

        Ok(())
    }

    /// Executes one opcode that followed a `$11` prefix.
    fn execute_page3<B: Bus>(&mut self, opcode: u8, bus: &mut B) -> Result<(), Trap> {
        self.cycles += u64::from(lookup(Page::Three, opcode).cycles);

        match opcode {
            0x3F => self.software_interrupt(bus, vectors::SWI3, false),

            0x83 => self.alu16(bus, Src16::Immediate, Reg16::U, Alu16Op::Cmp),
            0x93 => self.alu16(bus, Src16::Direct, Reg16::U, Alu16Op::Cmp),
            0xA3 => self.alu16(bus, Src16::Indexed, Reg16::U, Alu16Op::Cmp),
            0xB3 => self.alu16(bus, Src16::Extended, Reg16::U, Alu16Op::Cmp),

            0x8C => self.alu16(bus, Src16::Immediate, Reg16::S, Alu16Op::Cmp),
            0x9C => self.alu16(bus, Src16::Direct, Reg16::S, Alu16Op::Cmp),
            0xAC => self.alu16(bus, Src16::Indexed, Reg16::S, Alu16Op::Cmp),
            0xBC => self.alu16(bus, Src16::Extended, Reg16::S, Alu16Op::Cmp),

            _ => {
                return Err(Trap::IllegalOpcode {
                    page: Page::Three,
                    opcode,
                });
            }
        }

        Ok(())
    }

    // ---------------------------------------------------------- instructions

    /// `LDA` / `LDB`.
    fn ld8<B: Bus>(&mut self, bus: &mut B, src: Src8, reg: Reg8) {
        let value = self.read_src8(bus, src);
        self.set_nz8_clear_v(value);
        self.set_reg8(reg, value);
    }

    /// `STA` / `STB`.
    ///
    /// Takes a [`MemMode`], not a [`Src8`]: there is no immediate store.
    fn st8<B: Bus>(&mut self, bus: &mut B, mode: MemMode, reg: Reg8) {
        let value = self.reg8(reg);
        let addr = self.ea_mem(bus, mode);
        self.set_nz8_clear_v(value);
        bus.write(addr, value);
    }

    /// The whole 8-bit ALU block: `ADD`, `ADC`, `SUB`, `SBC`, `CMP`, `AND`,
    /// `BIT`, `OR`, `EOR`, on either accumulator, in any of the four modes.
    fn alu8<B: Bus>(&mut self, bus: &mut B, src: Src8, reg: Reg8, op: AluOp) {
        let m = self.read_src8(bus, src);
        let a = self.reg8(reg);
        let carry = self.cc.carry();

        let result = match op {
            AluOp::Add => alu::add8(a, m, false),
            AluOp::Adc => alu::add8(a, m, carry),
            AluOp::Sub | AluOp::Cmp => alu::sub8(a, m, false),
            AluOp::Sbc => alu::sub8(a, m, carry),
            AluOp::And | AluOp::Bit => alu::and8(a, m),
            AluOp::Or => alu::or8(a, m),
            AluOp::Eor => alu::eor8(a, m),
        };

        self.apply_alu8(result);
        if !op.discards_result() {
            self.set_reg8(reg, result.value);
        }
    }

    // ------------------------------------------------------- the 16-bit block

    /// `LDD`, `LDX`, `LDY`, `LDU` and `LDS`.
    ///
    /// The 8-bit rule one bit higher: N from bit 15, Z from the whole word,
    /// V cleared, C and H untouched.
    fn ld16<B: Bus>(&mut self, bus: &mut B, src: Src16, reg: Reg16) {
        let value = self.read_src16(bus, src);
        self.set_nz16_clear_v(value);
        self.set_reg16(reg, value);

        // `LDS` alone arms NMI.
        if matches!(reg, Reg16::S) {
            self.nmi_armed = true;
        }
    }

    /// `STD`, `STX`, `STY`, `STU` and `STS`.
    ///
    /// Takes a [`MemMode`], not a [`Src16`]: there is no immediate store.
    ///
    /// The effective address is computed first and the register read
    /// afterwards, so `STX ,X++` stores the `X` from after the increment.
    /// N and Z follow the stored value.
    fn st16<B: Bus>(&mut self, bus: &mut B, mode: MemMode, reg: Reg16) {
        let addr = self.ea_mem(bus, mode);
        let value = self.reg16(reg);
        self.set_nz16_clear_v(value);
        bus.write_u16(addr, value);
    }

    /// `ADDD`, `SUBD`, and the five 16-bit compares.
    ///
    /// H is left untouched.
    fn alu16<B: Bus>(&mut self, bus: &mut B, src: Src16, reg: Reg16, op: Alu16Op) {
        let m = self.read_src16(bus, src);
        let a = self.reg16(reg);

        let result = match op {
            Alu16Op::Add => alu::add16(a, m),
            Alu16Op::Sub | Alu16Op::Cmp => alu::sub16(a, m),
        };

        self.apply_alu16(result);
        if op != Alu16Op::Cmp {
            self.set_reg16(reg, result.value);
        }
    }

    // --------------------------------------- the read-modify-write block

    /// The inherent forms: `NEGA`, `CLRB`, `RORA` and their kin.
    fn rmw_reg(&mut self, reg: Reg8, op: RmwOp) {
        let value = self.reg8(reg);
        let result = self.rmw(value, op);
        self.apply_alu8(result);
        if op.writes_back() {
            self.set_reg8(reg, result.value);
        }
    }

    /// The memory forms, in direct, indexed or extended mode.
    ///
    /// The location is always read, `CLR` included, and written back unless
    /// the operation is `TST`.
    fn rmw_mem<B: Bus>(&mut self, bus: &mut B, mode: MemMode, op: RmwOp) {
        let addr = self.ea_mem(bus, mode);
        let value = bus.read(addr);
        let result = self.rmw(value, op);
        self.apply_alu8(result);
        if op.writes_back() {
            bus.write(addr, result.value);
        }
    }

    /// Applies one read-modify-write operation to a value.
    ///
    /// `CLR` ignores the value it is given.
    const fn rmw(&self, value: u8, op: RmwOp) -> Alu8 {
        let carry = self.cc.carry();

        match op {
            RmwOp::Neg => alu::neg8(value),
            RmwOp::Com => alu::com8(value),
            RmwOp::Lsr => alu::lsr8(value),
            RmwOp::Ror => alu::ror8(value, carry),
            RmwOp::Asr => alu::asr8(value),
            RmwOp::Asl => alu::asl8(value),
            RmwOp::Rol => alu::rol8(value, carry),
            RmwOp::Dec => alu::dec8(value),
            RmwOp::Inc => alu::inc8(value),
            RmwOp::Tst => alu::tst8(value),
            RmwOp::Clr => alu::clr8(),
        }
    }

    /// `LEAX`, `LEAY`, `LEAS` and `LEAU`.
    ///
    /// Puts the effective address in the register instead of loading from it,
    /// through [`Cpu::ea_indexed`]:
    ///
    /// * the indirect forms load the address found through the pointer;
    /// * auto-increments happen and are then overwritten, so `LEAX ,X+` leaves
    ///   X unchanged.
    ///
    /// `LEAX` and `LEAY` set Z from the computed address and nothing else;
    /// `LEAS` and `LEAU` set no flag.
    fn lea<B: Bus>(&mut self, bus: &mut B, reg: IndexReg) {
        let addr = self.ea_indexed(bus);
        if matches!(reg, IndexReg::X | IndexReg::Y) {
            self.cc.set_to(Ccr::Z, addr == 0);
        }
        self.set_index_reg(reg, addr);
    }

    // ------------------------------------- transfers, CC masks, and the odd ones

    /// `TFR` and `EXG`.
    ///
    /// Neither sets flags, but CC is itself a register a pair can name, and is
    /// then written wholesale.
    ///
    /// A refused postbyte leaves every register untouched and returns
    /// [`Trap::IllegalRegisterPair`], with PC already past the postbyte.
    fn register_pair<B: Bus>(
        &mut self,
        bus: &mut B,
        opcode: u8,
        what: Pairwise,
    ) -> Result<(), Trap> {
        let postbyte = self.fetch_u8(bus);
        let (source, destination) =
            crate::transfer::decode(postbyte).map_err(|reason| Trap::IllegalRegisterPair {
                opcode,
                postbyte,
                reason,
            })?;

        let from = self.transfer_reg(source);
        let to = self.transfer_reg(destination);
        self.set_transfer_reg(destination, from);
        if what == Pairwise::Exchange {
            self.set_transfer_reg(source, to);
        }
        Ok(())
    }

    /// Reads one register a transfer postbyte can name.
    ///
    /// The four 8-bit registers are widened to 16 bits.
    const fn transfer_reg(&self, reg: TransferReg) -> u16 {
        match reg {
            TransferReg::D => self.d(),
            TransferReg::X => self.x,
            TransferReg::Y => self.y,
            TransferReg::U => self.u,
            TransferReg::S => self.s,
            TransferReg::Pc => self.pc,
            TransferReg::A => self.a as u16,
            TransferReg::B => self.b as u16,
            TransferReg::Cc => self.cc.bits() as u16,
            TransferReg::Dp => self.dp as u16,
        }
    }

    /// Writes one register a transfer postbyte can name.
    const fn set_transfer_reg(&mut self, reg: TransferReg, value: u16) {
        match reg {
            TransferReg::D => self.set_d(value),
            TransferReg::X => self.x = value,
            TransferReg::Y => self.y = value,
            TransferReg::U => self.u = value,
            TransferReg::S => self.s = value,
            TransferReg::Pc => self.pc = value,
            TransferReg::A => self.a = value as u8,
            TransferReg::B => self.b = value as u8,
            TransferReg::Cc => self.cc = Ccr(value as u8),
            TransferReg::Dp => self.dp = value as u8,
        }
    }

    /// `ORCC #n`: sets the CC bits named by the operand.
    fn or_cc<B: Bus>(&mut self, bus: &mut B) {
        let mask = self.fetch_u8(bus);
        self.cc.set(mask);
    }

    /// `ANDCC #n`: clears the CC bits the operand does not name.
    fn and_cc<B: Bus>(&mut self, bus: &mut B) {
        let mask = self.fetch_u8(bus);
        self.cc = Ccr(self.cc.bits() & mask);
    }

    /// `ABX`: `X = X + B`, with **B unsigned**.
    ///
    /// Unlike `LEAX B,X`, which sign-extends B: with `B = $FF`, `ABX` gives
    /// `X + 255` and `LEAX B,X` gives `X − 1`. Affects no flags.
    const fn abx(&mut self) {
        self.x = self.x.wrapping_add(self.b as u16);
    }

    /// `MUL`: `D = A × B`, unsigned, 8×8 into 16.
    ///
    /// Z comes from the whole 16-bit product and C from bit 7 of its low byte.
    /// N, V and H are unaffected.
    const fn mul(&mut self) {
        let product = (self.a as u16) * (self.b as u16);
        self.set_d(product);
        self.cc.set_to(Ccr::Z, product == 0);
        self.cc.set_to(Ccr::C, product & 0x0080 != 0);
    }

    /// `SEX`: sign-extends B into A, making D the signed value B stood for.
    ///
    /// N and Z come from the resulting 16-bit D. C is unaffected, and so is V
    /// (6809Decoder notes; the datasheet says V is cleared).
    const fn sex(&mut self) {
        self.a = if self.b & 0x80 != 0 { 0xFF } else { 0x00 };
        let d = self.d();
        self.cc.set_to(Ccr::N, d & 0x8000 != 0);
        self.cc.set_to(Ccr::Z, d == 0);
    }

    /// `DAA`: the packed-BCD fixup. The correction and every flag come from
    /// [`alu::daa`].
    const fn daa(&mut self) {
        let result = alu::daa(self.a, self.cc.contains(Ccr::H), self.cc.carry());
        self.apply_alu8(result);
        self.a = result.value;
    }

    // --------------------------------------------------- jumps and subroutines

    /// `JMP`.
    fn jmp<B: Bus>(&mut self, bus: &mut B, mode: MemMode) {
        self.pc = self.ea_mem(bus, mode);
    }

    /// `JSR`.
    ///
    /// The effective address is computed first, so PC is the return address.
    fn jsr<B: Bus>(&mut self, bus: &mut B, mode: MemMode) {
        let target = self.ea_mem(bus, mode);
        let return_address = self.pc;
        self.push16(bus, StackReg::S, return_address);
        self.pc = target;
    }

    /// `BSR`.
    fn bsr<B: Bus>(&mut self, bus: &mut B) {
        let offset = self.fetch_u8(bus) as i8;
        let return_address = self.pc;
        self.push16(bus, StackReg::S, return_address);
        self.pc = return_address.wrapping_add(offset as i16 as u16);
    }

    /// `LBSR`.
    fn long_bsr<B: Bus>(&mut self, bus: &mut B) {
        let offset = self.fetch_u16(bus) as i16;
        let return_address = self.pc;
        self.push16(bus, StackReg::S, return_address);
        self.pc = return_address.wrapping_add(offset as u16);
    }

    /// `RTS`.
    fn rts<B: Bus>(&mut self, bus: &mut B) {
        self.pc = self.pull16(bus, StackReg::S);
    }

    // ------------------------------------------------------------ the stacks

    /// `PSHS` and `PSHU`.
    fn push_instruction<B: Bus>(&mut self, bus: &mut B, stack: StackReg) {
        let set = RegisterSet(self.fetch_u8(bus));
        self.cycles += u64::from(set.byte_count());
        self.push_registers(bus, set, stack);
    }

    /// `PULS` and `PULU`.
    fn pull_instruction<B: Bus>(&mut self, bus: &mut B, stack: StackReg) {
        let set = RegisterSet(self.fetch_u8(bus));
        self.cycles += u64::from(set.byte_count());
        self.pull_registers(bus, set, stack);
    }

    /// Stacks a set of registers, highest postbyte bit first.
    fn push_registers<B: Bus>(&mut self, bus: &mut B, set: RegisterSet, stack: StackReg) {
        for reg in PUSH_ORDER {
            if !set.contains(reg) {
                continue;
            }
            match reg {
                StackedReg::Pc => {
                    let v = self.pc;
                    self.push16(bus, stack, v);
                }
                StackedReg::OtherStack => {
                    let v = self.stack_ptr(stack.other());
                    self.push16(bus, stack, v);
                }
                StackedReg::Y => {
                    let v = self.y;
                    self.push16(bus, stack, v);
                }
                StackedReg::X => {
                    let v = self.x;
                    self.push16(bus, stack, v);
                }
                StackedReg::Dp => {
                    let v = self.dp;
                    self.push8(bus, stack, v);
                }
                StackedReg::B => {
                    let v = self.b;
                    self.push8(bus, stack, v);
                }
                StackedReg::A => {
                    let v = self.a;
                    self.push8(bus, stack, v);
                }
                StackedReg::Cc => {
                    let v = self.cc.bits();
                    self.push8(bus, stack, v);
                }
            }
        }
    }

    /// Restores a set of registers, walking the push order backwards.
    fn pull_registers<B: Bus>(&mut self, bus: &mut B, set: RegisterSet, stack: StackReg) {
        for reg in PUSH_ORDER.iter().rev().copied() {
            if !set.contains(reg) {
                continue;
            }
            match reg {
                StackedReg::Cc => self.cc = Ccr(self.pull8(bus, stack)),
                StackedReg::A => self.a = self.pull8(bus, stack),
                StackedReg::B => self.b = self.pull8(bus, stack),
                StackedReg::Dp => self.dp = self.pull8(bus, stack),
                StackedReg::X => self.x = self.pull16(bus, stack),
                StackedReg::Y => self.y = self.pull16(bus, stack),
                StackedReg::OtherStack => {
                    let v = self.pull16(bus, stack);
                    self.set_stack_ptr(stack.other(), v);
                }
                StackedReg::Pc => self.pc = self.pull16(bus, stack),
            }
        }
    }

    /// Pushes one byte: the stack grows downwards, pointer first.
    fn push8<B: Bus>(&mut self, bus: &mut B, stack: StackReg, value: u8) {
        let sp = self.stack_ptr(stack).wrapping_sub(1);
        self.set_stack_ptr(stack, sp);
        bus.write(sp, value);
    }

    /// Pushes a word, low byte first, so it reads back big-endian.
    fn push16<B: Bus>(&mut self, bus: &mut B, stack: StackReg, value: u16) {
        let [hi, lo] = value.to_be_bytes();
        self.push8(bus, stack, lo);
        self.push8(bus, stack, hi);
    }

    fn pull8<B: Bus>(&mut self, bus: &mut B, stack: StackReg) -> u8 {
        let sp = self.stack_ptr(stack);
        let value = bus.read(sp);
        self.set_stack_ptr(stack, sp.wrapping_add(1));
        value
    }

    fn pull16<B: Bus>(&mut self, bus: &mut B, stack: StackReg) -> u16 {
        let hi = self.pull8(bus, stack);
        let lo = self.pull8(bus, stack);
        u16::from_be_bytes([hi, lo])
    }

    const fn stack_ptr(&self, stack: StackReg) -> u16 {
        match stack {
            StackReg::S => self.s,
            StackReg::U => self.u,
        }
    }

    const fn set_stack_ptr(&mut self, stack: StackReg, value: u16) {
        match stack {
            StackReg::S => self.s = value,
            StackReg::U => self.u = value,
        }
    }

    // -------------------------------------------------------- interrupt shapes

    /// The shape every interrupt has, hardware or software.
    ///
    /// E is set or cleared before the push, so the stacked CC records the
    /// frame shape; the masks are set after it, so the stacked CC keeps the
    /// mask state to return to.
    fn interrupt_sequence<B: Bus>(
        &mut self,
        bus: &mut B,
        frame: RegisterSet,
        entire: bool,
        masks: u8,
        vector: u16,
    ) {
        self.cc.set_to(Ccr::E, entire);
        self.push_registers(bus, frame, StackReg::S);
        self.cc.set(masks);
        self.pc = bus.read_u16(vector);
    }

    /// `SWI`, `SWI2` and `SWI3`.
    ///
    /// They stack the entire state, so E is always set. Only `SWI` masks
    /// interrupts: `SWI2` and `SWI3` leave F and I alone.
    fn software_interrupt<B: Bus>(&mut self, bus: &mut B, vector: u16, mask_interrupts: bool) {
        let masks = if mask_interrupts { Ccr::F | Ccr::I } else { 0 };
        self.interrupt_sequence(bus, RegisterSet::ALL, true, masks, vector);
    }

    // ------------------------------------------------ the hardware lines

    /// Samples the three lines and works out what, if anything, to take.
    ///
    /// `FIRQ` and `IRQ` are level-triggered: while the line is asserted and
    /// the mask is clear, the interrupt keeps being taken. `NMI` is
    /// edge-triggered: an edge is latched until serviced, and an edge seen
    /// while `NMI` is not armed is lost.
    fn sample_lines<B: Bus>(&mut self, bus: &B) -> Lines {
        let nmi = bus.nmi();
        self.nmi_latched |= nmi && !self.nmi_line && self.nmi_armed;
        self.nmi_line = nmi;

        let firq = bus.firq();
        let irq = bus.irq();

        // NMI > FIRQ > IRQ, and only NMI ignores the masks.
        let taken = if self.nmi_latched {
            Some(Interrupt::Nmi)
        } else if firq && !self.cc.firq_masked() {
            Some(Interrupt::Firq)
        } else if irq && !self.cc.irq_masked() {
            Some(Interrupt::Irq)
        } else {
            None
        };

        Lines {
            any: nmi || firq || irq || self.nmi_latched,
            taken,
        }
    }

    /// Takes a hardware interrupt from a running or `SYNC`-stopped CPU: the
    /// frame, the masks, the vector.
    fn take_interrupt<B: Bus>(&mut self, bus: &mut B, int: Interrupt) {
        self.acknowledge(int);
        self.interrupt_sequence(bus, int.frame(), int.entire(), int.masks(), int.vector());
        self.cycles += u64::from(int.cycles());
    }

    /// The same interrupt arriving at a CPU stopped by `CWAI`.
    ///
    /// Nothing is stacked, and E keeps the value `CWAI` gave it, so a `FIRQ`
    /// waking a `CWAI` leaves a twelve-byte frame. It costs nothing beyond the
    /// wait cycle the step already charged.
    fn wake_from_cwai<B: Bus>(&mut self, bus: &mut B, int: Interrupt) {
        self.acknowledge(int);
        self.state = CpuState::Running;
        self.cc.set(int.masks());
        self.pc = bus.read_u16(int.vector());
    }

    /// Clears the `NMI` latch as its interrupt is taken. `FIRQ` and `IRQ` are
    /// levels and have nothing to clear.
    const fn acknowledge(&mut self, int: Interrupt) {
        if matches!(int, Interrupt::Nmi) {
            self.nmi_latched = false;
        }
    }

    /// `RTI`.
    ///
    /// CC comes off the stack first, and its E bit says whether the rest of
    /// the machine state is there too (twelve bytes) or only PC (three).
    fn rti<B: Bus>(&mut self, bus: &mut B) {
        self.cc = Ccr(self.pull8(bus, StackReg::S));

        if self.cc.entire() {
            self.pull_registers(bus, RegisterSet::ALL.without(StackedReg::Cc), StackReg::S);
            // 15 cycles in total for the full state; the table charges 6.
            self.cycles += 9;
        } else {
            self.pc = self.pull16(bus, StackReg::S);
        }
    }

    /// `CWAI`.
    ///
    /// Clears the CC bits its operand does not name, sets E, stacks the entire
    /// machine state, then stops until an interrupt wakes it.
    fn cwai<B: Bus>(&mut self, bus: &mut B) {
        let mask = self.fetch_u8(bus);
        self.cc = Ccr(self.cc.bits() & mask);
        self.cc.set(Ccr::E);
        self.push_registers(bus, RegisterSet::ALL, StackReg::S);
        self.state = CpuState::Waiting;
    }

    // -------------------------------------------------------------- branches

    /// A short branch: one signed byte of reach.
    ///
    /// The offset is read whether or not the branch is taken, and the cost is
    /// 3 cycles either way.
    fn branch<B: Bus>(&mut self, bus: &mut B, cond: Condition) {
        let offset = self.fetch_u8(bus) as i8;
        if self.test(cond) {
            self.pc = self.pc.wrapping_add(offset as i16 as u16);
        }
    }

    /// `LBRA`: an unconditional long branch.
    fn long_branch_always<B: Bus>(&mut self, bus: &mut B) {
        let offset = self.fetch_u16(bus) as i16;
        self.pc = self.pc.wrapping_add(offset as u16);
    }

    /// A page 2 long conditional branch: 5 cycles, 6 when taken. The table
    /// holds the 5; the extra cycle is added here.
    fn long_branch<B: Bus>(&mut self, bus: &mut B, cond: Condition) {
        let offset = self.fetch_u16(bus) as i16;
        if self.test(cond) {
            self.pc = self.pc.wrapping_add(offset as u16);
            self.cycles += 1;
        }
    }

    /// Evaluates a branch condition against CC.
    ///
    const fn test(&self, cond: Condition) -> bool {
        let n = self.cc.negative();
        let z = self.cc.zero();
        let v = self.cc.overflow();
        let c = self.cc.carry();

        match cond {
            Condition::Always => true,
            Condition::Never => false,
            // Unsigned: C is the borrow from the compare.
            Condition::Hi => !c && !z,
            Condition::Ls => c || z,
            Condition::Cc => !c,
            Condition::Cs => c,
            Condition::Ne => !z,
            Condition::Eq => z,
            Condition::Vc => !v,
            Condition::Vs => v,
            Condition::Pl => !n,
            Condition::Mi => n,
            // Signed: N compared against V.
            Condition::Ge => n == v,
            Condition::Lt => n != v,
            Condition::Gt => !z && n == v,
            Condition::Le => z || n != v,
        }
    }

    // --------------------------------------------------------------- helpers

    /// Copies an ALU result's flags into CC.
    ///
    /// A `None` flag is left as it was — see [`Alu8`].
    const fn apply_alu8(&mut self, r: Alu8) {
        if let Some(h) = r.h {
            self.cc.set_to(Ccr::H, h);
        }
        self.cc.set_to(Ccr::N, r.n);
        self.cc.set_to(Ccr::Z, r.z);
        if let Some(v) = r.v {
            self.cc.set_to(Ccr::V, v);
        }
        if let Some(c) = r.c {
            self.cc.set_to(Ccr::C, c);
        }
    }

    /// Copies a 16-bit ALU result's flags into CC.
    ///
    /// H is not touched.
    const fn apply_alu16(&mut self, r: Alu16) {
        self.cc.set_to(Ccr::N, r.n);
        self.cc.set_to(Ccr::Z, r.z);
        self.cc.set_to(Ccr::V, r.v);
        self.cc.set_to(Ccr::C, r.c);
    }

    /// Reads an 8-bit operand from wherever the addressing mode says it lives.
    fn read_src8<B: Bus>(&mut self, bus: &mut B, src: Src8) -> u8 {
        match src {
            Src8::Immediate => self.fetch_u8(bus),
            Src8::Direct => {
                let addr = self.ea_direct(bus);
                bus.read(addr)
            }
            Src8::Indexed => {
                let addr = self.ea_indexed(bus);
                bus.read(addr)
            }
            Src8::Extended => {
                let addr = self.ea_extended(bus);
                bus.read(addr)
            }
        }
    }

    /// Reads a 16-bit operand from wherever the addressing mode says it lives.
    fn read_src16<B: Bus>(&mut self, bus: &mut B, src: Src16) -> u16 {
        match src {
            Src16::Immediate => self.fetch_u16(bus),
            Src16::Direct => {
                let addr = self.ea_direct(bus);
                bus.read_u16(addr)
            }
            Src16::Indexed => {
                let addr = self.ea_indexed(bus);
                bus.read_u16(addr)
            }
            Src16::Extended => {
                let addr = self.ea_extended(bus);
                bus.read_u16(addr)
            }
        }
    }

    /// Computes the effective address of a memory addressing mode.
    fn ea_mem<B: Bus>(&mut self, bus: &mut B, mode: MemMode) -> u16 {
        match mode {
            MemMode::Direct => self.ea_direct(bus),
            MemMode::Indexed => self.ea_indexed(bus),
            MemMode::Extended => self.ea_extended(bus),
        }
    }

    const fn reg8(&self, reg: Reg8) -> u8 {
        match reg {
            Reg8::A => self.a,
            Reg8::B => self.b,
        }
    }

    const fn set_reg8(&mut self, reg: Reg8, value: u8) {
        match reg {
            Reg8::A => self.a = value,
            Reg8::B => self.b = value,
        }
    }

    const fn reg16(&self, reg: Reg16) -> u16 {
        match reg {
            Reg16::D => self.d(),
            Reg16::X => self.x,
            Reg16::Y => self.y,
            Reg16::U => self.u,
            Reg16::S => self.s,
        }
    }

    const fn set_reg16(&mut self, reg: Reg16, value: u16) {
        match reg {
            Reg16::D => self.set_d(value),
            Reg16::X => self.x = value,
            Reg16::Y => self.y = value,
            Reg16::U => self.u = value,
            Reg16::S => self.s = value,
        }
    }

    /// The flag rule shared by every 8-bit load, store and transfer: N and Z
    /// from the value, V cleared, C and H untouched.
    const fn set_nz8_clear_v(&mut self, value: u8) {
        self.cc.set_to(Ccr::N, value & 0x80 != 0);
        self.cc.set_to(Ccr::Z, value == 0);
        self.cc.clear(Ccr::V);
    }

    /// The same rule for the 16-bit loads and stores: N from bit 15, Z from
    /// the whole word, V cleared, C and H untouched.
    const fn set_nz16_clear_v(&mut self, value: u16) {
        self.cc.set_to(Ccr::N, value & 0x8000 != 0);
        self.cc.set_to(Ccr::Z, value == 0);
        self.cc.clear(Ccr::V);
    }
}
