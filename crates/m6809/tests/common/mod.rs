//! Helpers shared by the integration tests.
//!
//! # Initial state
//!
//! Both loaders leave the CPU exactly as [`Cpu::new`] makes it — every
//! register zero, `CC` at its reset value — except `PC`, which points at the
//! first byte of the program. Nothing else is assumed, and in particular
//! **there is no stack**: a test that pushes or calls sets `S` itself, so that
//! a test asserting a register never moved can still say "zero" and mean it.
//! `stack.rs` sets `S` and `U` once, in a local wrapper.
//!
//! Each test file declares `mod common;` and takes what it needs, so most of
//! this module is unused in any one of them — hence the `dead_code` allowance,
//! which is per-module and not a licence to leave dead helpers here.
#![allow(dead_code)]

use asm6809::{Assembled, assemble};
use m6809::{Bus, Cpu, FlatBus};

/// Where hand-written byte programs are loaded, and where `PC` starts.
pub const LOAD_ADDR: u16 = 0x1000;

/// Loads a program written as bytes at `$1000` and points `PC` at it.
///
/// This is for tests whose subject *is* a byte — an opcode, a postbyte, an
/// illegal encoding. A test about behaviour should use [`load_asm`] instead.
pub fn load_hex(program: &[u8]) -> (Cpu, FlatBus) {
    let mut bus = FlatBus::new();
    bus.load(LOAD_ADDR, program);
    let mut cpu = Cpu::new();
    cpu.pc = LOAD_ADDR;
    (cpu, bus)
}

/// Assembles `source`, loads it, and points `PC` at the first `ORG`.
///
/// The returned [`Assembled`] is what turns hand-computed addresses back into
/// names: `program.symbol("done")` instead of `0x100A`.
pub fn load_asm(source: &str) -> (Cpu, FlatBus, Assembled) {
    let program = assemble(source).unwrap_or_else(|e| panic!("{e}"));
    let mut bus = FlatBus::new();
    program.load(&mut bus);
    let mut cpu = Cpu::new();
    cpu.pc = program.origin();
    (cpu, bus, program)
}

/// Assembles `source` onto a [`TracingBus`], for the tests that care about
/// which bus accesses happen rather than about what they return.
///
/// The log starts empty: loading the program writes every byte through the
/// bus, and none of that is what the test is looking at.
pub fn load_asm_tracing(source: &str) -> (Cpu, TracingBus, Assembled) {
    let program = assemble(source).unwrap_or_else(|e| panic!("{e}"));
    let mut bus = TracingBus::new();
    program.load(&mut bus);
    bus.log.clear();
    let mut cpu = Cpu::new();
    cpu.pc = program.origin();
    (cpu, bus, program)
}

/// Runs one instruction, asserting it did not trap.
pub fn step<B: Bus>(cpu: &mut Cpu, bus: &mut B) -> u8 {
    cpu.step(bus).expect("should not trap").cycles
}

/// Steps until `PC` reaches `target`, or panics if it takes too long.
pub fn run_until<B: Bus>(cpu: &mut Cpu, bus: &mut B, target: u16) {
    for _ in 0..1000 {
        if cpu.pc == target {
            return;
        }
        step(cpu, bus);
    }
    panic!("never reached {target:#06X}, stopped at {:#06X}", cpu.pc);
}

/// Reads `len` bytes from `addr` upwards, for comparing against a layout.
pub fn read_bytes<B: Bus>(bus: &mut B, addr: u16, len: u16) -> Vec<u8> {
    (0..len).map(|i| bus.read(addr.wrapping_add(i))).collect()
}

/// One bus access: what it was, and where it went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read(u16),
    Write(u16),
}

impl Access {
    /// The address this access touched, whichever kind it is.
    pub const fn addr(self) -> u16 {
        match self {
            Self::Read(a) | Self::Write(a) => a,
        }
    }
}

/// A [`FlatBus`] that also records every access, in order.
///
/// Some 6809 instructions are defined by an access rather than by its result,
/// and `FlatBus` cannot tell a read that happened from one that did not.
/// `CLR` is the case that matters: it reads the location it is about to
/// overwrite, and on a TO7/70 that read is what acknowledges a PIA interrupt.
/// An emulator that treats `CLR` as a pure write passes every value-based test
/// there is and then hangs on real software.
///
/// The log includes instruction fetches, since those are reads too — use
/// [`TracingBus::accesses_to`] to look at one address in isolation.
///
/// It also holds the three interrupt lines, which is the other half of the
/// same idea: an `IRQ` that a handler never acknowledges keeps being taken,
/// and only a bus that can drop a line *because it was read* can show it.
#[derive(Debug)]
pub struct TracingBus {
    inner: FlatBus,
    pub log: Vec<Access>,
    nmi: bool,
    irq: bool,
    firq: bool,
    ack_addr: Option<u16>,
}

impl TracingBus {
    pub fn new() -> Self {
        Self {
            inner: FlatBus::new(),
            log: Vec::new(),
            nmi: false,
            irq: false,
            firq: false,
            ack_addr: None,
        }
    }

    /// Asserts or releases the `NMI` line.
    pub fn set_nmi(&mut self, asserted: bool) {
        self.nmi = asserted;
    }

    /// Asserts or releases the `IRQ` line.
    pub fn set_irq(&mut self, asserted: bool) {
        self.irq = asserted;
    }

    /// Asserts or releases the `FIRQ` line.
    pub fn set_firq(&mut self, asserted: bool) {
        self.firq = asserted;
    }

    /// Makes a read of `addr` release every line, the way reading a PIA's data
    /// register acknowledges its interrupt on a real TO7/70.
    pub fn acknowledge_on_read(&mut self, addr: u16) {
        self.ack_addr = Some(addr);
    }

    /// Loads `bytes` at `addr` without recording anything.
    pub fn load(&mut self, addr: u16, bytes: &[u8]) {
        self.inner.load(addr, bytes);
    }

    /// Reads a byte without recording it, for assertions after the run.
    pub fn peek(&mut self, addr: u16) -> u8 {
        self.inner.read(addr)
    }

    /// Every access that touched `addr`, in order — instruction fetches from
    /// elsewhere filtered out.
    pub fn accesses_to(&self, addr: u16) -> Vec<Access> {
        self.log
            .iter()
            .copied()
            .filter(|a| a.addr() == addr)
            .collect()
    }
}

impl Default for TracingBus {
    fn default() -> Self {
        Self::new()
    }
}

impl Bus for TracingBus {
    fn read(&mut self, addr: u16) -> u8 {
        self.log.push(Access::Read(addr));
        if self.ack_addr == Some(addr) {
            self.nmi = false;
            self.irq = false;
            self.firq = false;
        }
        self.inner.read(addr)
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.log.push(Access::Write(addr));
        self.inner.write(addr, value);
    }

    fn nmi(&self) -> bool {
        self.nmi
    }

    fn irq(&self) -> bool {
        self.irq
    }

    fn firq(&self) -> bool {
        self.firq
    }
}
