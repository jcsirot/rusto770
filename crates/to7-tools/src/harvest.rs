//! Turning a MAME trace into corpus cases.
//!
//! # What a trace line is
//!
//! The trace action runs **before** the instruction the line disassembles, so
//! a line carries the state the machine was in *going into* that instruction:
//!
//! ```text
//! 6 A=00 B=60 X=0000 Y=0000 U=0000 S=0000 DP=00 CC=50 S0=FFFF ... SE=FFFF | F98F: TFR    B,DP
//! ```
//!
//! That is what makes two consecutive lines enough. For a case at `$6010`,
//! the line whose `PC` is `$6010` is the state before the instruction under
//! test, and the next line — the trampoline — is the state after it. The
//! difference of the two `totalcycles` is what MAME charged.
//!
//! # What is checked, and why loudly
//!
//! An interrupt taken between the two lines produces **no trace line at all**:
//! the vector fetch is not an instruction. The only evidence left behind is a
//! `PC` that went somewhere unexpected, so the trampoline check is the whole
//! interrupt detector. A case that fails it is discarded and named, never
//! skipped quietly.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::batch::Manifest;
use crate::corpus::{Case, Filed, SCRATCH_LEN, State};
use crate::coverage::{self, Coverage};

/// No 6809 instruction takes this many cycles, so anything at or above it
/// means the two lines were not the two lines we thought.
const CYCLE_CEILING: u64 = 25;

/// A trace line that does not say what it should.
#[derive(Debug)]
pub struct TraceError {
    pub line_number: usize,
    pub line: String,
    pub reason: String,
}

impl fmt::Display for TraceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "trace line {}: {}\n  {}",
            self.line_number, self.reason, self.line
        )
    }
}

impl std::error::Error for TraceError {}

/// One parsed trace line: the machine as it was before the instruction the
/// line disassembles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceLine {
    /// MAME's cumulative cycle counter.
    pub cycles: u64,
    /// The address of the instruction on this line.
    pub pc: u16,
    pub a: u8,
    pub b: u8,
    pub x: u16,
    pub y: u16,
    pub u: u16,
    pub s: u16,
    pub dp: u8,
    pub cc: u8,
    /// The scratch window, as the eight logged words flattened big-endian.
    pub scratch: Vec<u8>,
    /// MAME's own disassembly, kept only so an error message can quote it.
    pub disassembly: String,
}

impl TraceLine {
    /// The corpus state this line records.
    fn state(&self) -> State {
        State {
            a: self.a,
            b: self.b,
            x: self.x,
            y: self.y,
            u: self.u,
            s: self.s,
            dp: self.dp,
            cc: self.cc,
            pc: self.pc,
            scratch: self.scratch.clone(),
        }
    }
}

/// A case that was generated and did not survive the trace.
#[derive(Debug, Clone)]
pub struct Discard {
    pub name: String,
    pub address: u16,
    pub reason: String,
}

impl fmt::Display for Discard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "${:04X} {}: {}", self.address, self.name, self.reason)
    }
}

/// Parses one trace line, or `None` if it is not one.
///
/// # Errors
///
/// If the line looks like a trace line — it carries the ` | ` the action
/// prints — and then does not parse. Skipping those quietly is how a corpus
/// silently loses half its cases.
pub fn parse_line(line_number: usize, line: &str) -> Result<Option<TraceLine>, TraceError> {
    let Some((fields, tail)) = line.split_once(" | ") else {
        return Ok(None);
    };

    let fail = |reason: &str| TraceError {
        line_number,
        line: line.to_owned(),
        reason: reason.to_owned(),
    };

    let mut words = fields.split_whitespace();
    let cycles: u64 = words
        .next()
        .ok_or_else(|| fail("no totalcycles"))?
        .parse()
        .map_err(|_| fail("totalcycles is not a number"))?;

    let mut named = std::collections::HashMap::new();
    for word in words {
        let (key, value) = word
            .split_once('=')
            .ok_or_else(|| fail(&format!("`{word}` is not `KEY=VALUE`")))?;
        let value = u32::from_str_radix(value, 16)
            .map_err(|_| fail(&format!("`{word}` has a non-hex value")))?;
        named.insert(key.to_owned(), value);
    }

    let get = |key: &str| {
        named
            .get(key)
            .copied()
            .ok_or_else(|| fail(&format!("no `{key}` field")))
    };

    let mut scratch = Vec::with_capacity(SCRATCH_LEN);
    for offset in (0..SCRATCH_LEN).step_by(2) {
        let word = get(&format!("S{offset:X}"))? as u16;
        scratch.extend_from_slice(&word.to_be_bytes());
    }

    let (pc, disassembly) = tail
        .split_once(':')
        .ok_or_else(|| fail("no `PC:` after the separator"))?;
    let pc = u16::from_str_radix(pc.trim(), 16).map_err(|_| fail("PC is not hex"))?;

    Ok(Some(TraceLine {
        cycles,
        pc,
        a: get("A")? as u8,
        b: get("B")? as u8,
        x: get("X")? as u16,
        y: get("Y")? as u16,
        u: get("U")? as u16,
        s: get("S")? as u16,
        dp: get("DP")? as u8,
        cc: get("CC")? as u8,
        scratch,
        disassembly: disassembly.trim().to_owned(),
    }))
}

/// Parses a whole trace.
///
/// # Errors
///
/// If any line that looks like a trace line does not parse.
pub fn parse(trace: &str) -> Result<Vec<TraceLine>, TraceError> {
    let mut lines = Vec::new();
    for (n, line) in trace.lines().enumerate() {
        if let Some(parsed) = parse_line(n + 1, line)? {
            lines.push(parsed);
        }
    }
    Ok(lines)
}

/// What one batch's trace yielded, for the run's own report.
#[derive(Debug, Clone)]
pub struct BatchReport {
    pub batch: String,
    pub lines: usize,
    pub cases: usize,
    pub discards: usize,
    pub details: Vec<Discard>,
}

/// What the whole sweep yielded.
///
/// The expected discard count is zero. The monitor never runs, so the MC6846
/// timer is never armed and both PIA control registers stay at zero: nothing
/// on the machine can raise `IRQ` or `FIRQ` during a run.
#[derive(Debug, Clone, Default)]
pub struct Harvest {
    pub batches: Vec<BatchReport>,
    pub cases: Vec<Filed>,
    /// How rich the corpus is, as opposed to whether it is correct.
    ///
    /// Measured per batch and kept here because the corpus files cannot supply
    /// it afterwards: they are sorted by address, and a mnemonic's cases come
    /// from every batch. See [`crate::coverage`].
    pub coverage: Coverage,
}

/// Harvests every batch in `work_dir`.
///
/// A batch is a `<name>.manifest.json` and the `<name>.trace` beside it. A
/// manifest with no trace is an error rather than a batch to skip: it means
/// MAME did not run, and a corpus quietly missing a batch is worse than one
/// that fails to build.
///
/// # Errors
///
/// If a directory cannot be read, a trace is missing, or a line that looks
/// like a trace line does not parse.
pub fn all(work_dir: &Path) -> Result<Harvest, Box<dyn std::error::Error>> {
    let mut manifests: Vec<PathBuf> = std::fs::read_dir(work_dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().ends_with(".manifest.json"))
        .collect();
    manifests.sort();
    if manifests.is_empty() {
        return Err(format!("no batches in {}", work_dir.display()).into());
    }

    let mut harvest = Harvest::default();
    let mut per_batch = Vec::new();
    for path in manifests {
        let manifest: Manifest = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
        let trace = work_dir.join(format!("{}.trace", manifest.batch));
        let text =
            std::fs::read_to_string(&trace).map_err(|e| format!("{}: {e}", trace.display()))?;
        let lines = parse(&text)?;
        let (cases, discards) = one(&lines, &manifest);
        harvest.batches.push(BatchReport {
            batch: manifest.batch.clone(),
            lines: lines.len(),
            cases: cases.len(),
            discards: discards.len(),
            details: discards,
        });
        per_batch.push(cases.iter().map(|filed| filed.case.clone()).collect());
        harvest.cases.extend(cases);
    }
    harvest.coverage = coverage::measure(&per_batch);
    Ok(harvest)
}

/// Pairs each trace line that starts a case with the line that follows it.
///
/// Nothing here computes a 6809 result. Both states are transcribed from the
/// trace; only the bytes, the name and the group come from the manifest,
/// because the trace carries MAME's disassembly text and not the instruction
/// bytes.
#[must_use]
pub fn one(lines: &[TraceLine], manifest: &Manifest) -> (Vec<Filed>, Vec<Discard>) {
    let mut cases = Vec::new();
    let mut discards = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for pair in lines.windows(2) {
        let (before, after) = (&pair[0], &pair[1]);
        let Some(case) = manifest.case_at(before.pc) else {
            continue;
        };

        let discard = |reason: String| Discard {
            name: case.name.clone(),
            address: case.address,
            reason,
        };

        seen.insert(case.address);

        if after.pc != case.trampoline {
            // No trace line is emitted for a vector fetch, so a PC that went
            // somewhere unexpected is the only trace an interrupt leaves.
            discards.push(discard(format!(
                "landed on ${:04X}, not the trampoline at ${:04X} \
                 (an interrupt between the two lines would look exactly like this); \
                 totalcycles gap {}",
                after.pc,
                case.trampoline,
                after.cycles - before.cycles
            )));
            continue;
        }

        let advance = after.pc.wrapping_sub(before.pc) as usize;
        if advance != case.bytes.len() {
            discards.push(discard(format!(
                "PC advanced by {advance} bytes, the manifest says the instruction is {} long",
                case.bytes.len()
            )));
            continue;
        }

        let cycles = after.cycles - before.cycles;
        if cycles >= CYCLE_CEILING {
            discards.push(discard(format!(
                "{cycles} cycles, and no 6809 instruction takes {CYCLE_CEILING} or more"
            )));
            continue;
        }

        cases.push(Filed {
            group: case.group.clone(),
            mnemonic: case.mnemonic.clone(),
            case: Case {
                name: case.name.clone(),
                bytes: case.bytes.clone(),
                initial: before.state(),
                final_state: after.state(),
                cycles,
            },
        });
    }

    for case in &manifest.cases {
        if !seen.contains(&case.address) {
            discards.push(Discard {
                name: case.name.clone(),
                address: case.address,
                reason: "never reached: no trace line starts at its address".to_owned(),
            });
        }
    }

    (cases, discards)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "6 A=00 B=60 X=0000 Y=0000 U=0000 S=0000 DP=00 CC=50 \
                        S0=FFFF S2=FFFF S4=FFFF S6=FFFF S8=FFFF SA=FFFF SC=FFFF SE=FFFF \
                        | F98F: TFR    B,DP";

    #[test]
    fn a_real_trace_line_parses_field_by_field() {
        let line = parse_line(1, LINE).unwrap().unwrap();
        assert_eq!(line.cycles, 6);
        assert_eq!(line.pc, 0xF98F);
        assert_eq!(line.a, 0x00);
        assert_eq!(line.b, 0x60);
        assert_eq!(line.cc, 0x50);
        assert_eq!(line.scratch, vec![0xFF; SCRATCH_LEN]);
        assert_eq!(line.disassembly, "TFR    B,DP");
    }

    #[test]
    fn a_line_without_the_separator_is_not_a_trace_line() {
        assert!(parse_line(1, "some MAME banner").unwrap().is_none());
    }

    /// A line that looks like a trace line and does not parse must stop the
    /// run, not vanish from it.
    #[test]
    fn a_mangled_trace_line_is_an_error_not_a_skip() {
        let mangled = LINE.replace("CC=50", "CC=zz");
        assert!(parse_line(1, &mangled).is_err());
    }

    #[test]
    fn the_scratch_window_is_read_big_endian() {
        let line = LINE
            .replace("S0=FFFF", "S0=1234")
            .replace("S2=FFFF", "S2=5678");
        let parsed = parse_line(1, &line).unwrap().unwrap();
        assert_eq!(&parsed.scratch[0..4], &[0x12, 0x34, 0x56, 0x78]);
    }
}
