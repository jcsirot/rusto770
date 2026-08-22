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

/// Runs one instruction, asserting it did not trap.
pub fn step(cpu: &mut Cpu, bus: &mut FlatBus) -> u8 {
    cpu.step(bus).expect("should not trap")
}

/// Steps until `PC` reaches `target`, or panics if it takes too long.
pub fn run_until(cpu: &mut Cpu, bus: &mut FlatBus, target: u16) {
    for _ in 0..1000 {
        if cpu.pc == target {
            return;
        }
        step(cpu, bus);
    }
    panic!("never reached {target:#06X}, stopped at {:#06X}", cpu.pc);
}

/// Reads `len` bytes from `addr` upwards, for comparing against a layout.
pub fn read_bytes(bus: &mut FlatBus, addr: u16, len: u16) -> Vec<u8> {
    (0..len).map(|i| bus.read(addr.wrapping_add(i))).collect()
}
