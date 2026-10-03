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
use crate::catalog::swept_opcodes;
use crate::corpus::{Case, Filed, Route, SCRATCH_LEN, State};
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

/// The opcodes of the sweep that no harvested case stands for.
///
/// Empty for a complete harvest. A `work/` directory that holds only one of the
/// two sweeps is the usual reason it is not, and writing the corpus from it
/// would delete the other sweep's files.
#[must_use]
pub fn missing_opcodes(cases: &[Filed]) -> Vec<String> {
    let seen: std::collections::HashSet<&str> = cases.iter().map(|f| f.mnemonic.as_str()).collect();
    let mut missing: Vec<String> = swept_opcodes()
        .iter()
        .filter(|op| !seen.contains(op.name))
        .map(|op| op.name.to_owned())
        .collect();
    missing.sort();
    missing.dedup();
    missing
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

        // A case that only ever falls through has the trampoline for its one
        // landing; one that moves `PC` has a set of them.
        let control = !case.landings.is_empty();
        let allowed = case.allowed();
        if !allowed.contains(&after.pc) {
            // No trace line is emitted for a vector fetch, so a PC that went
            // somewhere unexpected is the only trace an interrupt leaves. For a
            // branch it also catches one that went somewhere nobody planned.
            let planned: Vec<String> = allowed.iter().map(|a| format!("${a:04X}")).collect();
            discards.push(discard(format!(
                "landed on ${:04X}, not {} {} \
                 (an interrupt between the two lines would look exactly like this); \
                 totalcycles gap {}",
                after.pc,
                if control {
                    "one of the planned landings"
                } else {
                    "the trampoline at"
                },
                planned.join(", "),
                after.cycles - before.cycles
            )));
            continue;
        }

        // Which way it went is read off the trace: `PC` either went on to the
        // next instruction or it did not. The layout guarantees no target is
        // the fall-through, so the two cannot be confused.
        let fall_through = before.pc.wrapping_add(case.bytes.len() as u16);
        let route = control.then_some({
            if after.pc == fall_through {
                Route::NotTaken
            } else {
                Route::Taken
            }
        });

        // The instruction's length is only meaningful on the way that falls
        // through, which is every path of a linear case.
        let advance = after.pc.wrapping_sub(before.pc) as usize;
        if route != Some(Route::Taken) && advance != case.bytes.len() {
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
                path: route,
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
    use crate::batch::ManifestCase;

    fn line(cycles: u64, pc: u16) -> TraceLine {
        TraceLine {
            cycles,
            pc,
            a: 0,
            b: 0,
            x: 0,
            y: 0,
            u: 0,
            s: 0x8000,
            dp: 0x70,
            cc: 0xD0,
            scratch: vec![0; SCRATCH_LEN],
            disassembly: String::new(),
            read: None,
            peripheral: None,
        }
    }

    fn case(address: u16, bytes: &[u8], trampoline: Option<u16>, landings: &[u16]) -> ManifestCase {
        ManifestCase {
            address,
            name: "case".to_owned(),
            mnemonic: "BEQ".to_owned(),
            group: "control".to_owned(),
            addressing_mode: "relative8".to_owned(),
            bytes: bytes.to_vec(),
            trampoline,
            landings: landings.to_vec(),
        }
    }

    fn manifest(cases: Vec<ManifestCase>) -> Manifest {
        Manifest {
            batch: "control-99".to_owned(),
            cases,
        }
    }

    /// A branch to a planned landing is `taken`, one that went on to the
    /// trampoline is `not taken`, and both come off the trace alone.
    #[test]
    fn the_path_is_read_off_where_the_trace_went() {
        let m = manifest(vec![case(
            0x6010,
            &[0x27, 0x10],
            Some(0x6012),
            &[0x6012, 0x6030],
        )]);
        let taken = [line(100, 0x6010), line(103, 0x6030)];
        let (cases, discards) = one(&taken, &m);
        assert!(discards.is_empty(), "{discards:?}");
        assert_eq!(cases[0].case.path, Some(Route::Taken));
        assert_eq!(cases[0].case.cycles, 3);

        let fell = [line(100, 0x6010), line(103, 0x6012)];
        let (cases, discards) = one(&fell, &m);
        assert!(discards.is_empty(), "{discards:?}");
        assert_eq!(cases[0].case.path, Some(Route::NotTaken));
    }

    /// A linear case has no path: the first sweep's files must not grow one.
    #[test]
    fn a_linear_case_has_no_path() {
        let m = manifest(vec![case(0x6010, &[0x8B, 0x01], Some(0x6012), &[])]);
        let (cases, discards) = one(&[line(10, 0x6010), line(12, 0x6012)], &m);
        assert!(discards.is_empty());
        assert_eq!(cases[0].case.path, None);
    }

    /// The one interrupt detector, and now also a branch that went somewhere
    /// nobody planned: still a discard, and a discard still fails the run.
    #[test]
    fn a_landing_outside_the_set_is_a_discard() {
        let m = manifest(vec![case(
            0x6010,
            &[0x27, 0x10],
            Some(0x6012),
            &[0x6012, 0x6030],
        )]);
        let (cases, discards) = one(&[line(100, 0x6010), line(103, 0x6040)], &m);
        assert!(cases.is_empty());
        assert_eq!(discards.len(), 1);
        assert!(
            discards[0].reason.contains("planned landings"),
            "{}",
            discards[0]
        );
    }

    /// `BRA` has no fall-through: reaching its trampoline is unplanned.
    #[test]
    fn falling_through_an_unconditional_branch_is_a_discard() {
        let m = manifest(vec![case(0x6010, &[0x20, 0x10], Some(0x6012), &[0x6030])]);
        let (cases, discards) = one(&[line(100, 0x6010), line(103, 0x6012)], &m);
        assert!(cases.is_empty());
        assert_eq!(discards.len(), 1);
    }

    /// An `RTS` is a case with no trampoline: it lands on its call's, which is
    /// not the next byte, and that is still a clean, taken path.
    #[test]
    fn an_rts_lands_on_the_trampoline_of_its_call() {
        let mut rts = case(0x6100, &[0x39], None, &[0x6022]);
        rts.mnemonic = "RTS".to_owned();
        let m = manifest(vec![rts]);
        let (cases, discards) = one(&[line(50, 0x6100), line(55, 0x6022)], &m);
        assert!(discards.is_empty(), "{discards:?}");
        assert_eq!(cases[0].case.path, Some(Route::Taken));
        assert_eq!(cases[0].case.cycles, 5);
    }

    fn filed(name: &str) -> Filed {
        Filed {
            group: "x".to_owned(),
            mnemonic: name.to_owned(),
            case: Case {
                name: name.to_owned(),
                bytes: vec![0],
                initial: state(&line(0, 0)),
                final_state: state(&line(1, 1)),
                cycles: 1,
                path: None,
            },
        }
    }

    /// A harvest with every opcode is complete, and one missing a whole sweep
    /// names what it lacks instead of letting the corpus be rewritten without it.
    #[test]
    fn a_harvest_missing_a_sweep_says_which_opcodes_it_lacks() {
        let all: Vec<Filed> = swept_opcodes().iter().map(|op| filed(op.name)).collect();
        assert!(missing_opcodes(&all).is_empty());

        let linear_only: Vec<Filed> = crate::catalog::linear_opcodes()
            .iter()
            .map(|op| filed(op.name))
            .collect();
        let missing = missing_opcodes(&linear_only);
        // 41 opcodes, 37 mnemonics: `JMP` and `JSR` have three modes each.
        assert_eq!(missing.len(), 37);
        assert!(missing.contains(&"RTS".to_owned()) && missing.contains(&"BEQ".to_owned()));
    }

    /// A case whose first line never shows up was never run.
    #[test]
    fn a_case_that_was_never_reached_is_a_discard() {
        let m = manifest(vec![case(
            0x6010,
            &[0x27, 0x10],
            Some(0x6012),
            &[0x6012, 0x6030],
        )]);
        let (_, discards) = one(&[line(1, 0x6000), line(3, 0x6005)], &m);
        assert_eq!(discards.len(), 1);
        assert!(discards[0].reason.contains("never reached"));
    }
}
