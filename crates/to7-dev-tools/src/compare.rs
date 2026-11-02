//! Walking our trace against MAME's, and saying where they part company.
//!
//! The comparison is a function over two iterators of parsed lines; running a
//! machine is [`crate::run`]'s job.
//!
//! Cycle counts are compared as deltas between consecutive lines, never as
//! absolute counts, and a delta belongs to the instruction before it: a line
//! carries the state going into its instruction, so the gap between line `i`
//! and line `i+1` is what instruction `i` cost, and a disagreement is reported
//! on line `i`.
//!
//! The design notes are in `docs/to7-dev-tools.md`.

use std::collections::VecDeque;
use std::fmt::Write as _;

use to7_core::region_of;

use crate::trace::TraceLine;

/// The cycle span of the matching lines on both clocks: the reference's, then
/// ours. Two `Option`s because one line spans nothing.
type Spans = (Option<(u64, u64)>, Option<(u64, u64)>);

/// How many matching lines the report shows before the divergence.
pub const CONTEXT: usize = 5;

/// One line the two traces agreed on.
///
/// Both sides are kept: ours knows which peripheral address the instruction
/// touched, and MAME's carries the disassembly text.
#[derive(Debug, Clone)]
pub struct Matched {
    pub ours: TraceLine,
    pub reference: TraceLine,
}

/// A field the two traces disagree on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldDiff {
    pub name: &'static str,
    pub ours: u16,
    pub reference: u16,
    /// Hex digits to print: two for a byte, four for a word.
    pub digits: usize,
}

impl std::fmt::Display for FieldDiff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:<3} ours ${:0>width$X}   MAME ${:0>width$X}",
            self.name,
            self.ours,
            self.reference,
            width = self.digits
        )
    }
}

/// Why the two traces stopped agreeing.
#[derive(Debug, Clone)]
pub enum Divergence {
    /// They agreed all the way to the end of MAME's trace. The score is a
    /// floor: the reference ran out.
    ReferenceExhausted,
    /// Our machine stopped first — it trapped, or it hit the instruction
    /// limit — while the reference still had lines to give.
    OursEnded { reference: TraceLine },
    /// `PC` or a register differs.
    State {
        ours: TraceLine,
        reference: TraceLine,
        fields: Vec<FieldDiff>,
    },
    /// Every register agrees and one instruction did not cost the same.
    Cycles {
        /// The instruction that was mispriced: the line *before* the one where
        /// the counters drifted apart.
        instruction: TraceLine,
        ours: u64,
        reference: u64,
    },
}

/// No 6809 instruction costs fewer than two cycles, so a lower average is
/// impossible.
pub const MINIMUM_CYCLES_PER_INSTRUCTION: f64 = 2.0;

/// How far the two traces agreed, and what went wrong where they stopped.
#[derive(Debug, Clone)]
pub struct Outcome {
    /// The score: trace lines that agreed in full — same `PC`, same eight
    /// registers, and reached at the same cost as MAME reached them.
    pub matched: usize,
    /// The reference's cycle counter at the first and last matching line.
    ///
    /// `None` until two lines have matched, because one line spans nothing.
    pub span: Option<(u64, u64)>,
    /// The same two lines on **our** counter, which reads lower: MAME charges
    /// the reset sequence and `Cpu::reset` charges nothing.
    pub ours_span: Option<(u64, u64)>,
    /// The last few matching lines, oldest first.
    pub context: Vec<Matched>,
    pub divergence: Divergence,
}

/// Walks the two traces together and stops at the first difference.
///
/// Whichever trace ends first says so in the [`Divergence`].
pub fn compare<O, R>(ours: O, reference: R) -> Outcome
where
    O: IntoIterator<Item = TraceLine>,
    R: IntoIterator<Item = TraceLine>,
{
    let mut ours = ours.into_iter();
    let mut reference = reference.into_iter();

    let mut matched = 0usize;
    let mut context: VecDeque<Matched> = VecDeque::with_capacity(CONTEXT + 1);
    let mut previous: Option<(TraceLine, TraceLine)> = None;
    let mut span: Option<(u64, u64)> = None;
    let mut ours_span: Option<(u64, u64)> = None;

    let outcome =
        |matched, (span, ours_span): Spans, context: VecDeque<Matched>, divergence| Outcome {
            matched,
            span,
            ours_span,
            context: context.into_iter().collect(),
            divergence,
        };

    loop {
        let (mine, theirs) = match (ours.next(), reference.next()) {
            (Some(mine), Some(theirs)) => (mine, theirs),
            // The reference ran out.
            (_, None) => {
                return outcome(
                    matched,
                    (span, ours_span),
                    context,
                    Divergence::ReferenceExhausted,
                );
            }
            (None, Some(theirs)) => {
                return outcome(
                    matched,
                    (span, ours_span),
                    context,
                    Divergence::OursEnded { reference: theirs },
                );
            }
        };

        let fields = diff(&mine, &theirs);
        if !fields.is_empty() {
            return outcome(
                matched,
                (span, ours_span),
                context,
                Divergence::State {
                    ours: mine,
                    reference: theirs,
                    fields,
                },
            );
        }

        // The gap since the previous line is what the previous instruction
        // cost.
        if let Some((last_mine, last_theirs)) = &previous {
            let ours_delta = mine.cycles - last_mine.cycles;
            let reference_delta = theirs.cycles - last_theirs.cycles;
            if ours_delta != reference_delta {
                return outcome(
                    matched,
                    (span, ours_span),
                    context,
                    Divergence::Cycles {
                        instruction: last_theirs.clone(),
                        ours: ours_delta,
                        reference: reference_delta,
                    },
                );
            }
        }

        matched += 1;
        span = Some(match span {
            None => (theirs.cycles, theirs.cycles),
            Some((first, _)) => (first, theirs.cycles),
        });
        ours_span = Some(match ours_span {
            None => (mine.cycles, mine.cycles),
            Some((first, _)) => (first, mine.cycles),
        });
        context.push_back(Matched {
            ours: mine.clone(),
            reference: theirs.clone(),
        });
        if context.len() > CONTEXT {
            context.pop_front();
        }
        previous = Some((mine, theirs));
    }
}

/// Why a window could not be compared.
#[derive(Debug, Clone)]
pub enum WindowError {
    /// We arrived at the window's cycle in a different state.
    /// We arrived at the window's cycle in a different state.
    NotAligned {
        expected: TraceLine,
        /// Where we were at that cycle, or `None` if we never got there.
        found: Option<TraceLine>,
    },
    /// The window starts after the last cycle we are known to agree through.
    Gap { start: u64, verified_through: u64 },
}

impl std::fmt::Display for WindowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAligned {
                expected,
                found: Some(found),
            } => write!(
                f,
                "the window could not be aligned. at that cycle:\n                   ours {}\n  MAME {}",
                line(found),
                line(expected)
            ),
            Self::NotAligned {
                expected,
                found: None,
            } => write!(
                f,
                "the window could not be aligned: our machine stopped before \
                 reaching its cycle\n  MAME {}",
                line(expected)
            ),
            Self::Gap {
                start,
                verified_through,
            } => write!(
                f,
                "the window starts at cycle {start} and we are only verified through \
                 {verified_through}: comparing it would leave {} cycles nobody checked",
                start - verified_through
            ),
        }
    }
}

impl std::error::Error for WindowError {}

/// How far from the cycle it claims a window may open, by default. MAME's cycle
/// counter comes back from a state reload a few cycles adrift (four, on a real
/// capture); the counter locates the window and the state identifies it.
pub const ALIGNMENT_TOLERANCE: u64 = 256;

/// A window compared, and where it sits on the timeline.
#[derive(Debug, Clone)]
pub struct WindowOutcome {
    pub outcome: Outcome,
    /// Where the window opens, on **our** clock read in MAME's units, the clock
    /// the high-water mark is kept in.
    pub start: u64,
    /// Where the last matching line sits on the same clock. The new high-water
    /// mark when the window agrees all through.
    pub end: u64,
    /// What the window's own counter said, minus what ours did: the drift the
    /// state reload introduced. Reported only.
    pub skew: i64,
}

/// Compares a window of MAME's trace, which starts somewhere other than reset.
///
/// Our machine runs from reset and discards its own lines until it reaches the
/// window's start. It runs to the window's **cycle** and then checks that the
/// state there is the state the window opens on: `PC` and all eight registers.
/// A window starting past `verified_through` — the cycle we are known to agree
/// through, in MAME's counting — is refused; starting before it is accepted.
///
/// `our_offset` is what to add to our cycle counter to read it in MAME's.
///
/// # Errors
///
/// If the window cannot be aligned, or starts past `verified_through`.
#[allow(clippy::result_large_err)]
pub fn compare_window<O, R>(
    ours: O,
    window: R,
    verified_through: u64,
    our_offset: u64,
    tolerance: u64,
) -> Result<WindowOutcome, WindowError>
where
    O: IntoIterator<Item = TraceLine>,
    R: IntoIterator<Item = TraceLine>,
{
    let mut window = window.into_iter().peekable();
    let Some(first) = window.peek().cloned() else {
        return Err(WindowError::NotAligned {
            expected: TraceLine::default(),
            found: None,
        });
    };

    if first.cycles > verified_through {
        return Err(WindowError::Gap {
            start: first.cycles,
            verified_through,
        });
    }

    // Run to where the window claims to open, and look for its state within a
    // narrow band around it.
    let target = first.cycles;
    let mut ours = ours
        .into_iter()
        .skip_while(|l| l.cycles + our_offset + tolerance < target)
        .peekable();

    // Where we were at the cycle the window claims, for the error message.
    let mut at_the_cycle = None;
    let start = loop {
        let Some(line) = ours.peek() else {
            return Err(WindowError::NotAligned {
                expected: first,
                found: at_the_cycle,
            });
        };
        if line.cycles + our_offset > target + tolerance {
            return Err(WindowError::NotAligned {
                expected: first,
                found: at_the_cycle.or_else(|| ours.next()),
            });
        }
        if same_state(line, &first) {
            break ours.next().expect("just peeked");
        }
        let line = ours.next().expect("just peeked");
        if line.cycles + our_offset <= target {
            at_the_cycle = Some(line);
        }
    };

    let start_cycle = start.cycles + our_offset;
    let skew = target as i64 - start_cycle as i64;

    // The line that aligned belongs to both sides: it is the window's first.
    let outcome = compare(std::iter::once(start).chain(ours), window);

    // On our clock, not the window's.
    let end = outcome
        .span
        .map_or(start_cycle, |(first, last)| start_cycle + (last - first));

    Ok(WindowOutcome {
        outcome,
        start: start_cycle,
        end,
        skew,
    })
}

/// Whether two lines describe the same machine: `PC` and the eight registers.
/// Cycle counters are not part of it.
#[must_use]
pub fn same_state(a: &TraceLine, b: &TraceLine) -> bool {
    diff(a, b).is_empty()
}

/// Which of `PC` and the eight registers differ, in the order a report reads
/// best: the program counter first, then the registers.
fn diff(ours: &TraceLine, reference: &TraceLine) -> Vec<FieldDiff> {
    let word = |name, ours: u16, reference: u16| FieldDiff {
        name,
        ours,
        reference,
        digits: 4,
    };
    let byte = |name, ours: u8, reference: u8| FieldDiff {
        name,
        ours: u16::from(ours),
        reference: u16::from(reference),
        digits: 2,
    };

    [
        word("PC", ours.pc, reference.pc),
        byte("A", ours.a, reference.a),
        byte("B", ours.b, reference.b),
        word("X", ours.x, reference.x),
        word("Y", ours.y, reference.y),
        word("U", ours.u, reference.u),
        word("S", ours.s, reference.s),
        byte("DP", ours.dp, reference.dp),
        byte("CC", ours.cc, reference.cc),
    ]
    .into_iter()
    .filter(|f| f.ours != f.reference)
    .collect()
}

impl Outcome {
    /// The mean cost of the instructions that matched, in cycles: the
    /// reference's cycle counter from the first matching line to the last,
    /// divided by the instructions in between (`n` lines bound `n - 1`
    /// instructions).
    ///
    /// `None` when fewer than two lines matched.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn cycles_per_instruction(&self) -> Option<f64> {
        let (first, last) = self.span?;
        let instructions = self.matched.checked_sub(1)?;
        if instructions == 0 {
            return None;
        }
        Some((last - first) as f64 / instructions as f64)
    }

    /// The ratio, when it is one no 6809 could produce: a mean below two cycles
    /// per instruction.
    #[must_use]
    pub fn implausible_cycle_rate(&self) -> Option<f64> {
        self.cycles_per_instruction()
            .filter(|rate| *rate < MINIMUM_CYCLES_PER_INSTRUCTION)
    }

    /// The whole report: the score, the context, the difference field by
    /// field, and a hint when there is an obvious one.
    #[must_use]
    pub fn report(&self) -> String {
        // On its own line, and always spelled the same way.
        let mut s = format!("score: {} instructions matched\n", self.matched);
        if let (Some((first, last)), Some(rate)) = (self.span, self.cycles_per_instruction()) {
            let _ = writeln!(s, "cycles: {first} to {last}, {rate:.2} per instruction");
        }

        if !self.context.is_empty() {
            s.push_str("\nlast matching lines:\n");
            for m in &self.context {
                let _ = writeln!(s, "  {}", line(&m.reference));
            }
        }

        match &self.divergence {
            Divergence::ReferenceExhausted => {
                s.push_str(
                    "\nthe reference ran out: MAME's trace ends here and we were still \
                     agreeing.\nthe score is a floor, not a result — capture a longer trace.\n",
                );
            }
            Divergence::OursEnded { reference } => {
                let _ = write!(
                    s,
                    "\nwe stopped first. MAME's next line:\n  {}\n",
                    line(reference)
                );
            }
            Divergence::State { ours, fields, .. } => {
                let _ = write!(s, "\nline {} differs:\n", self.matched);
                for f in fields {
                    let _ = writeln!(s, "  {f}");
                }
                let _ = write!(s, "\nours: {}\n", line(ours));
            }
            Divergence::Cycles {
                instruction,
                ours,
                reference,
            } => {
                let _ = write!(
                    s,
                    "\nevery register agrees and one instruction did not cost the same:\n  \
                     {}\n  cost ours {ours} cycles, MAME {reference}\n",
                    line(instruction)
                );
            }
        }

        let hints = self.hints();
        if !hints.is_empty() {
            s.push('\n');
            for hint in hints {
                let _ = writeln!(s, "hint: {hint}");
            }
        }
        s
    }

    /// What the divergence suggests, when it suggests something: at most three
    /// lines (where the value came from, what the machine was touching before,
    /// and what the shape of the difference means), and none when there is
    /// nothing solid to say.
    #[must_use]
    pub fn hints(&self) -> Vec<String> {
        let mut hints = Vec::new();

        // Nothing to explain when the two traces never disagreed.
        match self.divergence {
            Divergence::State { .. } | Divergence::Cycles { .. } => {}
            Divergence::ReferenceExhausted | Divergence::OursEnded { .. } => return hints,
        }
        let last = self.context.last();

        // Where the differing value was read from, named by the memory map.
        let read = last.and_then(|m| m.ours.read);
        if let Some(addr) = read {
            hints.push(format!(
                "the last read of the instruction before the difference was \
                 ${addr:04X} — {}",
                region_of(addr)
            ));
        }

        // A peripheral access may be several instructions before the
        // divergence, so the whole context window is searched, and skipped when
        // it would only repeat the hint above.
        let touched = self
            .context
            .iter()
            .rev()
            .enumerate()
            .find_map(|(back, m)| m.ours.peripheral.map(|addr| (back, m, addr)));
        if let Some((back, m, addr)) = touched
            && Some(addr) != read
        {
            let when = match back {
                0 => "the last matching instruction".to_owned(),
                n => format!("{} instructions before the difference", n + 1),
            };
            hints.push(format!(
                "${:04X} touched ${addr:04X} — {when}: {}",
                m.ours.pc,
                region_of(addr)
            ));
        }

        match &self.divergence {
            Divergence::State { ours, fields, .. } => {
                let previous = self.context.last().map(|m| m.reference.pc);
                if fields.iter().any(|f| f.name == "PC") {
                    hints.push(format!(
                        "the flow diverged{}: the instruction before this one either \
                         branched differently or left the wrong CC behind",
                        previous.map_or(String::new(), |pc| format!(" after ${pc:04X}"))
                    ));
                } else if touched.is_none() {
                    hints.push(format!(
                        "PC agrees at ${:04X}, so the machine is in step and one \
                         instruction computed the wrong result: an instruction bug, not \
                         a missing peripheral{}",
                        ours.pc,
                        previous.map_or(String::new(), |pc| format!(" — look at ${pc:04X}"))
                    ));
                } else {
                    hints.push(format!(
                        "PC agrees at ${:04X}: the flow is still in step, so what \
                         differs is a value read back, not a branch taken",
                        ours.pc
                    ));
                }
            }
            Divergence::Cycles { .. } => hints.push(
                "the registers are right and the clock is not: a cycle count in the \
                 opcode table, or an addressing mode not charging its extra cycles"
                    .to_owned(),
            ),
            Divergence::ReferenceExhausted | Divergence::OursEnded { .. } => {}
        }

        hints
    }
}

/// One line, formatted the way MAME's trace reads.
fn line(l: &TraceLine) -> String {
    let mut s = format!(
        "${:04X}  A={:02X} B={:02X} X={:04X} Y={:04X} U={:04X} S={:04X} DP={:02X} CC={:02X}",
        l.pc, l.a, l.b, l.x, l.y, l.u, l.s, l.dp, l.cc
    );
    if !l.disassembly.is_empty() {
        let _ = write!(s, "  {}", l.disassembly);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trace;

    /// Six lines of a boot trace, in MAME's own format. Deltas of 6, 3, 3, 6
    /// and 3 cycles, so that a mispriced instruction has somewhere to hide.
    const REFERENCE: &str = "\
6 A=00 B=60 X=0000 Y=0000 U=0000 S=0000 DP=00 CC=50 | F98F: TFR    B,DP
12 A=00 B=60 X=0000 Y=0000 U=0000 S=0000 DP=60 CC=50 | F991: LDU    #$E7C0
15 A=00 B=60 X=0000 Y=0000 U=E7C0 S=0000 DP=60 CC=58 | F994: LDX    #$A55A
18 A=00 B=60 X=A55A Y=0000 U=E7C0 S=0000 DP=60 CC=58 | F997: CMPX   <$FE
24 A=00 B=60 X=A55A Y=0000 U=E7C0 S=0000 DP=60 CC=59 | F999: BEQ    $F9A1
27 A=00 B=60 X=A55A Y=0000 U=E7C0 S=0000 DP=60 CC=59 | F99B: STX    <$FE
";

    fn lines(text: &str) -> Vec<TraceLine> {
        trace::parse(text, 0).expect("the fixtures are well formed")
    }

    /// Rebuilds a trace with one line dropped, the way a machine that skipped
    /// an instruction would produce it.
    fn without_line(text: &str, n: usize) -> String {
        let mut kept: Vec<&str> = text.lines().collect();
        kept.remove(n);
        kept.join("\n") + "\n"
    }

    // ===================================== windows

    /// The verified high-water mark the window tests use, in MAME's counting.
    const VERIFIED: u64 = 100;

    /// A tolerance to scale with these six lines and their twenty-one cycles.
    /// The real one absorbs a state reload's drift; here it must be smaller
    /// than the gap between two lines.
    const TOLERANCE: u64 = 2;

    /// Our side of the same run: the same lines with cycle counters offset the
    /// way ours really are — MAME charges the reset sequence, we do not.
    fn ours_offset_by(offset: u64) -> Vec<TraceLine> {
        lines(REFERENCE)
            .into_iter()
            .map(|mut l| {
                l.cycles -= offset;
                l
            })
            .collect()
    }

    /// A window is a slice of the reference starting somewhere other than the
    /// beginning, with MAME's own cycle counter.
    fn window_from(n: usize) -> Vec<TraceLine> {
        lines(REFERENCE)[n..].to_vec()
    }

    #[test]
    fn a_window_aligns_at_its_cycle_and_checks_the_state_there() {
        let window = window_from(2);

        let run = compare_window(ours_offset_by(6), window, VERIFIED, 6, TOLERANCE)
            .expect("we pass through that cycle in that state");

        assert_eq!(
            run.start, 15,
            "the window's first cycle, in MAME's counting"
        );
        assert_eq!(run.outcome.matched, 4, "the window's four lines");
        assert!(matches!(
            run.outcome.divergence,
            Divergence::ReferenceExhausted
        ));
    }

    /// Comparing from a point our machine is not at is refused.
    #[test]
    fn a_window_whose_state_we_do_not_share_is_not_compared_at_all() {
        let mut window = window_from(2);
        window[0].x = 0xDEAD;

        let error = compare_window(ours_offset_by(6), window, VERIFIED, 6, TOLERANCE)
            .expect_err("our X at that cycle is not $DEAD");

        let WindowError::NotAligned { expected, found } = error else {
            panic!("expected an alignment failure, got {error:?}");
        };
        assert_eq!(expected.x, 0xDEAD);
        assert_eq!(
            found.expect("we did reach the cycle").x,
            0x0000,
            "what we really had there"
        );
    }

    /// Matching on state alone is not enough: the monitor's delay loops
    /// re-enter with identical registers, so the state a window opens on occurs
    /// many times.
    #[test]
    fn a_window_does_not_align_on_the_same_state_at_the_wrong_cycle() {
        // The same state as line 2, reached again much later: exactly the
        // shape of a loop coming round again.
        let mut window = window_from(2);
        let repeat = window[0].cycles + 60;
        for line in &mut window {
            line.cycles += 60;
        }

        let error = compare_window(ours_offset_by(6), window, VERIFIED, 6, TOLERANCE)
            .expect_err("we are somewhere else by that cycle");

        let WindowError::NotAligned { found, .. } = error else {
            panic!("expected an alignment failure, got {error:?}");
        };
        assert!(
            found.is_none() || found.unwrap().cycles + 6 >= repeat,
            "it must not have wound back to the earlier occurrence"
        );
    }

    /// A window past the high-water mark is refused.
    #[test]
    fn a_window_starting_past_the_verified_mark_is_refused() {
        let error = compare_window(ours_offset_by(6), window_from(2), 10, 6, TOLERANCE)
            .expect_err("the window starts at cycle 15, past 10");

        let WindowError::Gap {
            start,
            verified_through,
        } = error
        else {
            panic!("expected a gap, got {error:?}");
        };
        assert_eq!((start, verified_through), (15, 10));
    }

    /// Overlap is fine, gaps are not: a window starting exactly at the mark is
    /// accepted, and so is one starting before it.
    #[test]
    fn a_window_starting_at_or_before_the_verified_mark_is_accepted() {
        for verified in [15, 100] {
            let run = compare_window(ours_offset_by(6), window_from(2), verified, 6, TOLERANCE)
                .unwrap_or_else(|e| panic!("verified through {verified}: {e}"));
            assert_eq!(run.start, 15);
        }
    }

    /// Where the high-water mark moves to, in MAME's counting.
    #[test]
    fn a_window_that_agrees_all_through_reports_where_it_ended() {
        let run = compare_window(ours_offset_by(6), window_from(2), VERIFIED, 6, TOLERANCE)
            .expect("aligned");

        assert_eq!(run.end, 27, "the reference's last cycle");
    }

    /// A divergence inside a window is reported like any other, with the score
    /// counted from the window's start.
    #[test]
    fn a_divergence_inside_a_window_is_reported_from_the_windows_start() {
        let mut window = window_from(2);
        window[2].b = 0x42;

        let run =
            compare_window(ours_offset_by(6), window, VERIFIED, 6, TOLERANCE).expect("aligned");

        assert_eq!(run.outcome.matched, 2);
        let Divergence::State { fields, .. } = &run.outcome.divergence else {
            panic!("expected a state divergence");
        };
        assert_eq!(fields[0].name, "B");
    }

    /// A run that never disagreed has nothing to diagnose.
    #[test]
    fn a_run_that_never_diverged_offers_no_hints() {
        let mut ours = lines(REFERENCE);
        ours[4].read = Some(0x414C);
        assert!(compare(ours, lines(REFERENCE)).hints().is_empty());
    }

    /// Cycles over instructions, which for a 6809 cannot be below two.
    #[test]
    fn the_cycle_rate_is_measured_over_the_span_of_the_matching_lines() {
        let outcome = compare(lines(REFERENCE), lines(REFERENCE));

        assert_eq!(outcome.span, Some((6, 27)));
        // Five instructions between the six lines, 21 cycles across them.
        assert_eq!(outcome.cycles_per_instruction(), Some(21.0 / 5.0));
        assert!(outcome.implausible_cycle_rate().is_none());
        assert!(outcome.report().contains("4.20 per instruction"));
    }

    /// A rate below two is declared implausible.
    #[test]
    fn a_cycle_rate_no_6809_could_produce_is_caught() {
        let one_cycle_each: Vec<TraceLine> = lines(REFERENCE)
            .into_iter()
            .enumerate()
            .map(|(i, mut l)| {
                l.cycles = 6 + i as u64;
                l
            })
            .collect();

        let outcome = compare(one_cycle_each.clone(), one_cycle_each);
        assert_eq!(outcome.cycles_per_instruction(), Some(1.0));
        assert_eq!(outcome.implausible_cycle_rate(), Some(1.0));
    }

    /// One line spans nothing, so there is no rate to report.
    #[test]
    fn a_single_matching_line_has_no_rate() {
        let mut ours = lines(REFERENCE);
        ours[1].a = 0x42;

        let outcome = compare(ours, lines(REFERENCE));
        assert_eq!(outcome.matched, 1);
        assert_eq!(outcome.cycles_per_instruction(), None);
        assert!(outcome.implausible_cycle_rate().is_none());
    }

    #[test]
    fn two_identical_traces_agree_until_the_reference_runs_out() {
        let outcome = compare(lines(REFERENCE), lines(REFERENCE));

        assert_eq!(outcome.matched, 6);
        assert!(
            matches!(outcome.divergence, Divergence::ReferenceExhausted),
            "{:?}",
            outcome.divergence
        );
        assert!(
            outcome.report().contains("the reference ran out"),
            "a short reference must not read as a perfect score"
        );
    }

    /// The absolute counters are offset by a constant, so only the deltas are
    /// compared.
    #[test]
    fn a_constant_cycle_offset_changes_nothing() {
        let shifted: Vec<TraceLine> = lines(REFERENCE)
            .into_iter()
            .map(|mut l| {
                l.cycles -= 6;
                l
            })
            .collect();

        let outcome = compare(shifted, lines(REFERENCE));
        assert_eq!(outcome.matched, 6);
        assert!(matches!(outcome.divergence, Divergence::ReferenceExhausted));
    }

    #[test]
    fn one_altered_register_diverges_at_that_line_and_names_only_it() {
        let mut ours = lines(REFERENCE);
        ours[3].a = 0x42;

        let outcome = compare(ours, lines(REFERENCE));

        assert_eq!(outcome.matched, 3, "the three lines before it matched");
        let Divergence::State { fields, .. } = &outcome.divergence else {
            panic!("expected a state divergence, got {:?}", outcome.divergence);
        };
        assert_eq!(fields.len(), 1, "{fields:?}");
        assert_eq!(fields[0].name, "A");
        assert_eq!((fields[0].ours, fields[0].reference), (0x42, 0x00));
    }

    /// A step that emitted no line where MAME emitted one slips the two traces
    /// by one.
    #[test]
    fn a_missing_instruction_diverges_where_it_was_missing() {
        let ours = lines(&without_line(REFERENCE, 3));

        let outcome = compare(ours, lines(REFERENCE));

        assert_eq!(outcome.matched, 3);
        let Divergence::State { fields, .. } = &outcome.divergence else {
            panic!("expected a state divergence, got {:?}", outcome.divergence);
        };
        assert!(
            fields.iter().any(|f| f.name == "PC"),
            "a dropped line shows up as a PC that jumped ahead: {fields:?}"
        );
    }

    /// A mispriced instruction is reported although every register agrees.
    #[test]
    fn a_wrong_cycle_count_is_caught_even_though_every_register_matches() {
        let ours: Vec<TraceLine> = lines(REFERENCE)
            .into_iter()
            .enumerate()
            .map(|(i, mut l)| {
                // One cycle too many for the instruction on line 2, and every
                // line after it carries the same offset.
                if i >= 3 {
                    l.cycles += 1;
                }
                l
            })
            .collect();

        let outcome = compare(ours, lines(REFERENCE));

        assert_eq!(outcome.matched, 3);
        let Divergence::Cycles {
            instruction,
            ours,
            reference,
        } = &outcome.divergence
        else {
            panic!("expected a cycle divergence, got {:?}", outcome.divergence);
        };
        assert_eq!(
            instruction.pc, 0xF994,
            "the mispriced instruction is the one before the drift, not the line \
             the drift was noticed on"
        );
        assert_eq!((*ours, *reference), (4, 3));
    }

    #[test]
    fn our_machine_stopping_first_is_not_a_match() {
        let ours: Vec<TraceLine> = lines(REFERENCE).into_iter().take(2).collect();

        let outcome = compare(ours, lines(REFERENCE));

        assert_eq!(outcome.matched, 2);
        assert!(
            matches!(outcome.divergence, Divergence::OursEnded { .. }),
            "{:?}",
            outcome.divergence
        );
    }

    /// The hint looks back over the whole context: the access that explains a
    /// divergence may be several instructions earlier.
    #[test]
    fn a_peripheral_touched_a_few_instructions_earlier_is_still_named() {
        let mut ours = lines(REFERENCE);
        ours[1].peripheral = Some(0xE7C3);
        ours[4].b = 0x42;

        let hints = compare(ours, lines(REFERENCE)).hints();
        assert!(
            hints[0].contains("$E7C3") && hints[0].contains("MC6846"),
            "{hints:?}"
        );
        assert!(
            hints[0].contains("$F991"),
            "and where it happened: {hints:?}"
        );
        assert!(
            !hints.iter().any(|h| h.contains("instruction bug")),
            "a peripheral was touched, so this is not the moment to blame an \
             instruction: {hints:?}"
        );
    }

    /// The hint names the part of the memory map the value came out of.
    #[test]
    fn the_hint_names_the_region_the_differing_value_came_from() {
        let mut ours = lines(REFERENCE);
        ours[3].read = Some(0x414C);
        ours[4].b = 0x42;

        let hints = compare(ours, lines(REFERENCE)).hints();
        assert!(
            hints[0].contains("$414C") && hints[0].contains("video window"),
            "{hints:?}"
        );
    }

    /// One address, one hint.
    #[test]
    fn a_read_from_the_peripheral_it_just_touched_is_said_once() {
        let mut ours = lines(REFERENCE);
        ours[3].read = Some(0xE7C8);
        ours[3].peripheral = Some(0xE7C8);
        ours[4].b = 0x42;

        let hints = compare(ours, lines(REFERENCE)).hints();
        let named = hints.iter().filter(|h| h.contains("$E7C8")).count();
        assert_eq!(named, 1, "{hints:?}");
        assert!(hints[0].contains("system PIA"), "{hints:?}");
    }

    #[test]
    fn an_instruction_bug_and_a_flow_divergence_get_different_hints() {
        let mut wrong_result = lines(REFERENCE);
        wrong_result[3].b = 0x42;
        let hints = compare(wrong_result, lines(REFERENCE)).hints();
        assert!(
            hints.iter().any(|h| h.contains("instruction bug")),
            "{hints:?}"
        );

        let mut wrong_flow = lines(REFERENCE);
        wrong_flow[3].pc = 0x1234;
        let hints = compare(wrong_flow, lines(REFERENCE)).hints();
        assert!(
            hints.iter().any(|h| h.contains("flow diverged")),
            "{hints:?}"
        );
    }
}
