//! Replaying the corpus harvested from MAME.
//!
//! `corpus/smoke.json` holds, for each case, the machine state before an
//! instruction, the state after it, and what MAME charged in cycles. Nothing
//! in it was computed: both states were transcribed from a trace of a real
//! `to770` driver, so this is the first time an implementation other than ours
//! says what a 6809 does. See `crates/to7-tools/README.md` for how it is
//! regenerated.
//!
//! # What agreement here does and does not prove
//!
//! The corpus is an independent oracle **except** where `m6809` already took
//! its behaviour from MAME. The `NMI` latch is the one place that happened, so
//! agreement there proves nothing; nothing in this file touches it yet.
//!
//! Two disagreements are expected wherever they come up, and are ours to keep:
//! `SEX` leaves `V` alone, and `H` survives `SUB`, `CMP` and `NEG`. Both come
//! from hoglet67's logic-analyzer captures, which outrank MAME in `CLAUDE.md`'s
//! source hierarchy.
//!
//! # On failure
//!
//! Every case is replayed before anything is reported, and the report names
//! the case and diffs field by field. `assertion failed: left != right` is
//! useless at forty cases and worse at seven thousand.

use std::fmt::Write as _;

use m6809::{Bus, Ccr, Cpu, FlatBus};
use serde_json::Value;

/// Where the scratch window sits in the replayed machine.
///
/// The same address the generator used. It is the only memory the corpus
/// records, so it is the only memory this test restores.
const SCRATCH_BASE: u16 = 0x7000;

/// The machine at one instant, as the corpus records it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    a: u8,
    b: u8,
    x: u16,
    y: u16,
    u: u16,
    s: u16,
    dp: u8,
    cc: u8,
    pc: u16,
    scratch: Vec<u8>,
}

/// One harvested instruction.
#[derive(Debug, Clone)]
struct Case {
    name: String,
    bytes: Vec<u8>,
    initial: State,
    final_state: State,
    cycles: u64,
}

#[test]
fn the_corpus_replays() {
    let cases = load(include_str!("../../../corpus/smoke.json"));
    assert!(!cases.is_empty(), "the corpus is empty");

    let mut failures = Vec::new();
    for case in &cases {
        if let Some(report) = replay(case) {
            failures.push(report);
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {} corpus cases disagree with MAME\n\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

/// Runs one case and reports what differs, or `None` if nothing does.
fn replay(case: &Case) -> Option<String> {
    let mut bus = FlatBus::new();
    bus.load(SCRATCH_BASE, &case.initial.scratch);
    bus.load(case.initial.pc, &case.bytes);

    let mut cpu = Cpu::new();
    cpu.a = case.initial.a;
    cpu.b = case.initial.b;
    cpu.x = case.initial.x;
    cpu.y = case.initial.y;
    cpu.u = case.initial.u;
    cpu.s = case.initial.s;
    cpu.dp = case.initial.dp;
    cpu.cc = Ccr(case.initial.cc);
    cpu.pc = case.initial.pc;

    let cycles = match cpu.step(&mut bus) {
        Ok(cycles) => u64::from(cycles),
        Err(trap) => return Some(format!("{}: trapped with {trap:?}", header(case))),
    };

    let expected = &case.final_state;
    let mut diff = String::new();
    let mut differ = |name: &str, expected: String, got: String| {
        if expected != got {
            let _ = writeln!(diff, "  {name:<8} MAME {expected:<12} ours {got}");
        }
    };

    differ("a", byte(expected.a), byte(cpu.a));
    differ("b", byte(expected.b), byte(cpu.b));
    differ("x", word(expected.x), word(cpu.x));
    differ("y", word(expected.y), word(cpu.y));
    differ("u", word(expected.u), word(cpu.u));
    differ("s", word(expected.s), word(cpu.s));
    differ("dp", byte(expected.dp), byte(cpu.dp));
    differ("cc", flags(expected.cc), flags(cpu.cc.bits()));
    differ("pc", word(expected.pc), word(cpu.pc));
    differ("cycles", cycles_of(case.cycles), cycles_of(cycles));

    for (i, want) in expected.scratch.iter().enumerate() {
        let addr = SCRATCH_BASE + i as u16;
        differ(&format!("${addr:04X}"), byte(*want), byte(bus.read(addr)));
    }

    if diff.is_empty() {
        None
    } else {
        Some(format!("{}\n{diff}", header(case)))
    }
}

/// `ADDA direct #3  [9B 07]  at $6039`
fn header(case: &Case) -> String {
    let bytes: Vec<String> = case.bytes.iter().map(|b| format!("{b:02X}")).collect();
    format!(
        "{}  [{}]  at ${:04X}",
        case.name,
        bytes.join(" "),
        case.initial.pc
    )
}

fn byte(value: u8) -> String {
    format!("${value:02X}")
}

fn word(value: u16) -> String {
    format!("${value:04X}")
}

fn cycles_of(value: u64) -> String {
    value.to_string()
}

/// `$D1 EF---Z-C`, because a hex CC says nothing at a glance and a wrong flag
/// is the single most likely thing to be looking at here.
fn flags(cc: u8) -> String {
    let names = [
        (Ccr::E, 'E'),
        (Ccr::F, 'F'),
        (Ccr::H, 'H'),
        (Ccr::I, 'I'),
        (Ccr::N, 'N'),
        (Ccr::Z, 'Z'),
        (Ccr::V, 'V'),
        (Ccr::C, 'C'),
    ];
    let spelled: String = names
        .iter()
        .map(|(mask, name)| if cc & mask != 0 { *name } else { '-' })
        .collect();
    format!("${cc:02X} {spelled}")
}

/// Reads the corpus.
///
/// Deliberately not `serde`'s derive: the schema is written out here, in the
/// crate that consumes it, rather than shared with the crate that produces it.
/// A writer and a reader that agree because they are the same code agree about
/// nothing.
fn load(json: &str) -> Vec<Case> {
    let Value::Array(cases) = serde_json::from_str(json).expect("the corpus is valid JSON") else {
        panic!("the corpus is not an array of cases");
    };
    cases.iter().map(case).collect()
}

fn case(value: &Value) -> Case {
    Case {
        name: value["name"].as_str().expect("name").to_owned(),
        bytes: bytes(&value["bytes"]),
        initial: state(&value["initial"]),
        final_state: state(&value["final"]),
        cycles: value["cycles"].as_u64().expect("cycles"),
    }
}

fn state(value: &Value) -> State {
    let number = |key: &str| value[key].as_u64().unwrap_or_else(|| panic!("no `{key}`"));
    State {
        a: number("a") as u8,
        b: number("b") as u8,
        x: number("x") as u16,
        y: number("y") as u16,
        u: number("u") as u16,
        s: number("s") as u16,
        dp: number("dp") as u8,
        cc: number("cc") as u8,
        pc: number("pc") as u16,
        scratch: bytes(&value["scratch"]),
    }
}

fn bytes(value: &Value) -> Vec<u8> {
    value
        .as_array()
        .expect("an array of bytes")
        .iter()
        .map(|b| b.as_u64().expect("a byte") as u8)
        .collect()
}
