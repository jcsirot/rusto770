//! Measuring how rich the corpus is, as opposed to whether it is correct: the
//! share of operand bytes that are zero, how many distinct byte values appear,
//! and how far a batch drifts towards zeros between its start and its end.
//!
//! The counts here are byte counts in the low millions, so `usize as f64` is
//! exact. The design notes are in `docs/to7-dev-tools.md`.
#![allow(clippy::cast_precision_loss)]

use std::collections::{BTreeMap, BTreeSet};

use crate::catalog::{control_opcodes, is_branch, is_conditional_branch};
use crate::corpus::{Case, Filed, Route};
use crate::layout::{OPERANDS, SCRATCH};

/// What the harvest measured about the corpus it just built.
#[derive(Debug, Clone, Default)]
pub struct Coverage {
    /// How many operand bytes were looked at.
    pub bytes: usize,
    /// How many of them were zero.
    pub zeros: usize,
    /// How many distinct byte values appeared anywhere in the operand range.
    pub distinct: usize,
    /// The zero share over the opening fifth of a batch, averaged over
    /// batches.
    pub opening_zeros: f64,
    /// The same for the closing fifth.
    pub closing_zeros: f64,
}

impl Coverage {
    /// The share of operand bytes that were zero.
    #[must_use]
    pub fn zero_share(&self) -> f64 {
        if self.bytes == 0 {
            return 0.0;
        }
        self.zeros as f64 / self.bytes as f64
    }

    /// How much further towards zeros a batch has drifted by the time it ends,
    /// as a difference of shares.
    #[must_use]
    pub fn zero_drift(&self) -> f64 {
        self.closing_zeros - self.opening_zeros
    }
}

/// A uniform draw would put one byte in 256 at zero. This is the yardstick the
/// measured share is quoted against, not a target.
pub const UNIFORM_ZERO_SHARE: f64 = 1.0 / 256.0;

/// The bands, guards against a regression. Measured on the corpus they were
/// written against:
///
/// | figure | measured | band |
/// |---|---|---|
/// | zero share of operand bytes | 3.7 % | under 8 % |
/// | distinct byte values | 253 of 256 | at least 240 |
/// | zero drift across a batch | see below | under 10 points |
///
/// 96 of the corpus's cases are `CLR`, which accounts for a zero share nine
/// times a uniform draw's.
pub const MAX_ZERO_SHARE: f64 = 0.08;
pub const MIN_DISTINCT: usize = 240;
pub const MAX_ZERO_DRIFT: f64 = 0.10;

/// The slice of a batch each end of the retention figure is measured over.
const FIFTH: usize = 5;

/// Measures a corpus presented as one list of cases per batch.
///
/// Retention is a within-batch figure, so the corpus is presented as one list of
/// cases per batch.
#[must_use]
pub fn measure(batches: &[Vec<Case>]) -> Coverage {
    let lo = (OPERANDS.start() - SCRATCH.start()) as usize;
    let hi = (OPERANDS.end() - SCRATCH.start()) as usize + 1;
    let operands = |case: &Case| case.initial.scratch[lo..hi].to_vec();

    let mut coverage = Coverage::default();
    let mut seen = BTreeSet::new();
    let mut openings = Vec::new();
    let mut closings = Vec::new();

    for batch in batches {
        for case in batch {
            for byte in operands(case) {
                coverage.bytes += 1;
                coverage.zeros += usize::from(byte == 0);
                seen.insert(byte);
            }
        }
        // A batch too short to have two ends does not get a say in the drift.
        let span = batch.len() / FIFTH;
        if span == 0 {
            continue;
        }
        openings.push(zero_share(&batch[..span], &operands));
        closings.push(zero_share(&batch[batch.len() - span..], &operands));
    }

    coverage.distinct = seen.len();
    coverage.opening_zeros = mean(&openings);
    coverage.closing_zeros = mean(&closings);
    coverage
}

fn zero_share(cases: &[Case], operands: &impl Fn(&Case) -> Vec<u8>) -> f64 {
    let bytes: Vec<u8> = cases.iter().flat_map(operands).collect();
    if bytes.is_empty() {
        return 0.0;
    }
    // Summed, not filtered and counted.
    let zeros: usize = bytes.iter().map(|b| usize::from(*b == 0)).sum();
    zeros as f64 / bytes.len() as f64
}

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.iter().sum::<f64>() / values.len() as f64
}

/// The report, and whether it is inside the bands.
///
/// # Errors
///
/// If any figure has left its band.
pub fn check(coverage: &Coverage) -> Result<(), String> {
    let mut wrong = Vec::new();
    if coverage.zero_share() > MAX_ZERO_SHARE {
        wrong.push(format!(
            "{:.1}% of operand bytes are zero, over the {:.0}% band -- \
             something is writing zeros over the window faster than the rest \
             of the sweep refills it",
            100.0 * coverage.zero_share(),
            100.0 * MAX_ZERO_SHARE
        ));
    }
    if coverage.distinct < MIN_DISTINCT {
        wrong.push(format!(
            "only {} distinct byte values in the operand range, under the {MIN_DISTINCT} band",
            coverage.distinct
        ));
    }
    if coverage.zero_drift() > MAX_ZERO_DRIFT {
        wrong.push(format!(
            "a batch ends with {:.1} more points of zero operand bytes than it opened with, \
             over the {:.0}-point band -- the window is decaying as the batch runs, \
             which is what an ordering accident looks like",
            100.0 * coverage.zero_drift(),
            100.0 * MAX_ZERO_DRIFT
        ));
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("\n  "))
    }
}

impl std::fmt::Display for Coverage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "  zero operand bytes   {:>6.2}%   (uniform would be {:.2}%, band under {:.0}%)",
            100.0 * self.zero_share(),
            100.0 * UNIFORM_ZERO_SHARE,
            100.0 * MAX_ZERO_SHARE
        )?;
        writeln!(
            f,
            "  distinct values      {:>6}    of 256 (band at least {MIN_DISTINCT})",
            self.distinct
        )?;
        write!(
            f,
            "  zero drift           {:>+6.2}pt  ({:.2}% at a batch's open, {:.2}% at its close; \
             band under {:.0}pt)",
            100.0 * self.zero_drift(),
            100.0 * self.opening_zeros,
            100.0 * self.closing_zeros,
            100.0 * MAX_ZERO_DRIFT
        )
    }
}

/// How many taken and not-taken cases each conditional branch needs. The
/// condition of a branch is recorded from the trace: with `N`, `Z`, `V` and `C`
/// random most conditions go about half and half, `BHI` and `BGT` about one in
/// four, `BLS` and `BLE` about three in four.
pub const MIN_PER_PATH: usize = 4;

/// Which way the conditional branches went, and how far the branches reach.
#[derive(Debug, Clone, Default)]
pub struct Branches {
    /// Per conditional mnemonic: how many taken, how many not taken.
    pub paths: BTreeMap<String, (usize, usize)>,
    /// The smallest and largest offset of a short branch, from its bytes.
    pub short: Option<(i32, i32)>,
    /// The same for a long branch.
    pub long: Option<(i32, i32)>,
}

/// Measures the control cases of a corpus.
///
/// The offsets are read off the instruction's own bytes, so they cover every
/// branch whether or not it was taken, `BRN` included.
#[must_use]
pub fn measure_branches(cases: &[Filed]) -> Branches {
    let mut out = Branches::default();
    let widen = |range: &mut Option<(i32, i32)>, offset: i32| {
        *range = Some(range.map_or((offset, offset), |(lo, hi)| {
            (lo.min(offset), hi.max(offset))
        }));
    };
    for filed in cases {
        let name = filed.mnemonic.as_str();
        if !is_branch(name) {
            continue;
        }
        let bytes = &filed.case.bytes;
        match bytes.len() {
            2 => widen(&mut out.short, i32::from(bytes[1] as i8)),
            3 => widen(
                &mut out.long,
                i32::from(i16::from_be_bytes([bytes[1], bytes[2]])),
            ),
            4 => widen(
                &mut out.long,
                i32::from(i16::from_be_bytes([bytes[2], bytes[3]])),
            ),
            _ => {}
        }
        if is_conditional_branch(name) {
            let entry = out.paths.entry(name.to_owned()).or_default();
            match filed.case.path {
                Some(Route::Taken) => entry.0 += 1,
                Some(Route::NotTaken) => entry.1 += 1,
                None => {}
            }
        }
    }
    out
}

/// Whether every conditional branch went both ways often enough.
///
/// # Errors
///
/// If any of the 28 has fewer than [`MIN_PER_PATH`] cases on a path, or none at
/// all.
pub fn check_branches(branches: &Branches) -> Result<(), String> {
    let mut wrong = Vec::new();
    for op in control_opcodes() {
        if !is_conditional_branch(op.name) {
            continue;
        }
        let (taken, not_taken) = branches.paths.get(op.name).copied().unwrap_or_default();
        if taken < MIN_PER_PATH || not_taken < MIN_PER_PATH {
            wrong.push(format!(
                "{} was taken {taken} times and not taken {not_taken}, \
                 under the {MIN_PER_PATH} each way it needs",
                op.name
            ));
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("\n  "))
    }
}

impl std::fmt::Display for Branches {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "  conditional branches, taken / not taken (at least {MIN_PER_PATH} each way)"
        )?;
        for (name, (taken, not_taken)) in &self.paths {
            writeln!(f, "    {name:<5} {taken:>3} / {not_taken:<3}")?;
        }
        let range = |r: Option<(i32, i32)>| {
            r.map_or("none".to_owned(), |(lo, hi)| format!("{lo:+} .. {hi:+}"))
        };
        writeln!(f, "  short offsets        {}", range(self.short))?;
        write!(f, "  long offsets         {}", range(self.long))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corpus::State;

    fn case(scratch: Vec<u8>) -> Case {
        let state = |scratch: Vec<u8>| State {
            a: 0,
            b: 0,
            x: 0,
            y: 0,
            u: 0,
            s: 0,
            dp: 0x70,
            cc: 0xD0,
            pc: 0x6000,
            scratch,
        };
        Case {
            name: "test".to_owned(),
            bytes: vec![0x12],
            initial: state(scratch.clone()),
            final_state: state(scratch),
            cycles: 2,
            path: None,
        }
    }

    /// A batch of varied bytes, then the same batch decaying to zeros.
    fn batch(varied: usize, zeroed: usize) -> Vec<Case> {
        let mut cases = Vec::new();
        // A plain counter across the whole batch, so that enough cases cover
        // all 256 values. Stepping by 16 per case would never reach the four
        // values the operand slice cuts off.
        for i in 0..varied {
            cases.push(case((0..16).map(|k| (i * 12 + k) as u8).collect()));
        }
        for _ in 0..zeroed {
            cases.push(case(vec![0; 16]));
        }
        cases
    }

    #[test]
    fn a_healthy_batch_passes_every_band() {
        let coverage = measure(&[batch(200, 0)]);
        assert!(check(&coverage).is_ok(), "{coverage}");
    }

    /// A batch that starts varied and ends on zeros fails the drift band.
    #[test]
    fn a_batch_that_decays_to_zeros_is_caught() {
        let coverage = measure(&[batch(100, 100)]);
        let Err(reasons) = check(&coverage) else {
            panic!("a batch decaying to zeros passed the bands: {coverage}");
        };
        assert!(reasons.contains("of operand bytes are zero"), "{reasons}");
        assert!(reasons.contains("decaying"), "{reasons}");
    }

    /// The distinct count does not see decay: every batch starts from a fresh
    /// window.
    #[test]
    fn the_distinct_count_alone_would_miss_a_decaying_batch() {
        let coverage = measure(&[batch(30, 200), batch(30, 200)]);
        assert!(
            coverage.distinct >= MIN_DISTINCT,
            "the distinct count did see it, and this test is making the wrong point"
        );
        assert!(coverage.zero_drift() > MAX_ZERO_DRIFT);
    }

    #[test]
    fn a_batch_too_short_to_have_ends_does_not_skew_the_drift() {
        let coverage = measure(&[batch(2, 0)]);
        assert!(coverage.opening_zeros.abs() < f64::EPSILON);
        assert!(coverage.zero_drift().abs() < f64::EPSILON);
    }

    fn branch(name: &str, bytes: Vec<u8>, path: Route) -> Filed {
        let mut case = case(vec![0; 16]);
        case.bytes = bytes;
        case.path = Some(path);
        Filed {
            group: "control".to_owned(),
            mnemonic: name.to_owned(),
            case,
        }
    }

    /// Every conditional branch, `n` times each way.
    fn all_branches(n: usize) -> Vec<Filed> {
        let mut cases = Vec::new();
        for op in control_opcodes() {
            if !is_conditional_branch(op.name) {
                continue;
            }
            let bytes = if op.name.starts_with('L') {
                vec![0x10, 0x27, 0, 9]
            } else {
                vec![0x27, 9]
            };
            for _ in 0..n {
                cases.push(branch(op.name, bytes.clone(), Route::Taken));
                cases.push(branch(op.name, bytes.clone(), Route::NotTaken));
            }
        }
        cases
    }

    #[test]
    fn a_corpus_in_which_every_branch_goes_both_ways_passes() {
        let branches = measure_branches(&all_branches(MIN_PER_PATH));
        assert_eq!(branches.paths.len(), 28);
        assert!(check_branches(&branches).is_ok(), "{branches}");
    }

    /// A branch that is never taken fails the check.
    #[test]
    fn a_branch_that_is_never_taken_is_caught() {
        let mut cases = all_branches(MIN_PER_PATH);
        cases.retain(|c| !(c.mnemonic == "BHI" && c.case.path == Some(Route::Taken)));
        let Err(reasons) = check_branches(&measure_branches(&cases)) else {
            panic!("a BHI that is never taken passed");
        };
        assert!(reasons.contains("BHI was taken 0 times"), "{reasons}");
    }

    #[test]
    fn a_branch_that_is_missing_altogether_is_caught() {
        let mut cases = all_branches(MIN_PER_PATH);
        cases.retain(|c| c.mnemonic != "LBLE");
        let Err(reasons) = check_branches(&measure_branches(&cases)) else {
            panic!("a missing LBLE passed");
        };
        assert!(reasons.contains("LBLE"), "{reasons}");
    }

    /// `BRA` and `BRN` have one path and are not held to the rule.
    #[test]
    fn the_unconditional_branches_are_not_held_to_both_ways() {
        let mut cases = all_branches(MIN_PER_PATH);
        cases.push(branch("BRA", vec![0x20, 0x7F], Route::Taken));
        cases.push(branch(
            "LBRN",
            vec![0x10, 0x21, 0xFF, 0x80],
            Route::NotTaken,
        ));
        let branches = measure_branches(&cases);
        assert!(check_branches(&branches).is_ok());
        assert!(!branches.paths.contains_key("BRA"));
        assert_eq!(branches.short, Some((9, 127)));
        assert_eq!(branches.long, Some((-128, 9)));
    }
}
