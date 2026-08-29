//! Turning a MAME trace into corpus cases.
//!
//! [`crate::trace`] reads the lines; this module pairs them. The trace action
//! runs **before** the instruction its line disassembles, so a line carries
//! the state going *into* that instruction — which is what makes two
//! consecutive lines enough. For a case at `$6010`, the line whose `PC` is
//! `$6010` is the state before the instruction under test, and the next line —
//! the trampoline — is the state after it. The difference of the two
//! `totalcycles` is what MAME charged.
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
use crate::trace::TraceLine;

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

/// The corpus state one trace line records.
fn state(line: &TraceLine) -> State {
    State {
        a: line.a,
        b: line.b,
        x: line.x,
        y: line.y,
        u: line.u,
        s: line.s,
        dp: line.dp,
        cc: line.cc,
        pc: line.pc,
        scratch: line.scratch.clone(),
    }
}

/// No 6809 instruction takes this many cycles, so anything at or above it
/// means the two lines were not the two lines we thought.
const CYCLE_CEILING: u64 = 25;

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
        // A corpus trace carries the eight scratch words, and a line missing
        // one is an error rather than a shorter window nobody checked.
        let lines = crate::trace::parse(&text, SCRATCH_LEN / 2)?;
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
                initial: state(before),
                final_state: state(after),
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
