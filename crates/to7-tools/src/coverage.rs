//! Measuring how *rich* the corpus is, not whether it is correct.
//!
//! Every other assertion in this pipeline is about correctness — addresses
//! inside the window, the assembler agreeing with the layout, the corpus
//! round-tripping. None of them is about richness, and richness is where the
//! `CLR` incident lived.
//!
//! The read-modify-writes sit together at the bottom of page one, so an
//! unshuffled sweep ran every `CLR` before every `TST`. `CLR` zeroes its
//! operand and nothing re-randomises the window inside a batch, so the tail of
//! each batch read almost nothing but zeros. **Every one of those cases was
//! correct. Every one would have passed.** They tested very little, and it
//! took a human reading the last line of a trace to notice.
//!
//! The shuffle that fixed it was applied by reasoning and never verified by
//! measurement. This module is the measurement, so that the next accident of
//! that shape is caught by the harvest rather than by someone's eye.
//!
//! The counts here are byte counts in the low millions, so `usize as f64` is
//! exact — nothing approaches the 2^53 where it would stop being.
#![allow(clippy::cast_precision_loss)]

use std::collections::BTreeSet;

use crate::corpus::Case;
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

    /// How much further towards zeros a batch has drifted by the time it ends.
    ///
    /// A batch starts from a freshly randomised window and is never refreshed,
    /// so this is the figure that sees decay. It is stated as a difference of
    /// shares rather than a ratio: near zero the ratio is unstable, and what
    /// matters is how many more bytes went dead, not by what factor.
    #[must_use]
    pub fn zero_drift(&self) -> f64 {
        self.closing_zeros - self.opening_zeros
    }
}

/// A uniform draw would put one byte in 256 at zero.
///
/// Nothing here demands uniformity — the window is written by real
/// instructions storing real register values, and `CLR` legitimately writes
/// zeros. This is the yardstick the measured share is quoted against, not a
/// target.
pub const UNIFORM_ZERO_SHARE: f64 = 1.0 / 256.0;

/// The bands, chosen so today's corpus passes comfortably.
///
/// These are guards against a future regression, not demands that the current
/// corpus improve. Measured on the corpus this was written against:
///
/// | figure | measured | band |
/// |---|---|---|
/// | zero share of operand bytes | 3.7 % | under 8 % |
/// | distinct byte values | 253 of 256 | at least 240 |
/// | zero drift across a batch | see below | under 10 points |
///
/// The zero share is nine times what a uniform draw would give, and that is
/// expected rather than alarming: `CLR` writes zeros for a living, and 96 of
/// the corpus's cases are `CLR`. What the band catches is that figure moving
/// by a factor of two, which is what an ordering accident does.
///
/// **The drift is the load-bearing one.** The distinct count is taken over the
/// whole corpus, and every batch starts from a freshly randomised window — so
/// it would stay near 253 even if every batch decayed completely. Only a
/// comparison between the opening and the closing of a batch can see decay at
/// all, which is exactly what went wrong before the shuffle.
pub const MAX_ZERO_SHARE: f64 = 0.08;
pub const MIN_DISTINCT: usize = 240;
pub const MAX_ZERO_DRIFT: f64 = 0.10;

/// The slice of a batch each end of the retention figure is measured over.
const FIFTH: usize = 5;

/// Measures a corpus presented as one list of cases per batch.
///
/// The batch grouping matters: retention is a within-batch figure, and the
/// corpus files alone cannot supply it, because they are sorted by address and
/// a mnemonic's cases come from every batch.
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
    // Summed rather than filtered-and-counted: clippy reads the latter as a
    // job for the `bytecount` crate, and a dependency for one line of a test
    // tool is not a trade this repository makes.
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
/// If any figure has left its band. The harvest fails rather than printing a
/// warning nobody reads: the whole point is that the next `CLR`-shaped
/// accident does not need a human to spot it.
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
        }
    }

    /// A batch of varied bytes, then the same batch decaying to zeros --
    /// exactly the shape the `CLR` incident had.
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

    /// The failure the bands exist for: a batch that starts varied and ends on
    /// zeros. Every case in it is correct and every one would replay.
    #[test]
    fn a_batch_that_decays_to_zeros_is_caught() {
        let coverage = measure(&[batch(100, 100)]);
        let Err(reasons) = check(&coverage) else {
            panic!("a batch decaying to zeros passed the bands: {coverage}");
        };
        assert!(reasons.contains("of operand bytes are zero"), "{reasons}");
        assert!(reasons.contains("decaying"), "{reasons}");
    }

    /// Retention is the load-bearing figure precisely because the distinct
    /// count cannot see decay: every batch starts from a fresh window, so the
    /// whole-corpus count stays high however badly each batch ends.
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
}
