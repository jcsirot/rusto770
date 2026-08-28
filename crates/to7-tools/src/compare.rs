//! Walking our trace against MAME's, and saying where they part company.
//!
//! The comparison is a function over two iterators of parsed lines. Running a
//! machine is somebody else's job — [`crate::run`]'s — which is what lets this
//! be tested with two strings and no ROM at all.
//!
//! # Cycle deltas, never absolute counts
//!
//! MAME's first traced line already sits at `totalcycles = 6`: it charged the
//! reset sequence, and `Cpu::reset` charges nothing. The two counters are
//! therefore offset by a constant for ever, and comparing them would report a
//! divergence on line one and every line after it. What must agree is the
//! *difference between consecutive lines* — the cost of one instruction — so
//! that is what is compared. A test pins it: shifting every cycle count on one
//! side by a constant must change nothing.
//!
//! # The delta belongs to the instruction before it
//!
//! A line carries the state going *into* its instruction, so the gap between
//! line `i` and line `i+1` is what instruction `i` cost. When a delta
//! disagrees, the report names line `i` — the instruction that was mispriced —
//! and not the line the disagreement was noticed on.

use std::collections::VecDeque;
use std::fmt::Write as _;

use to7_core::region_of;

use crate::trace::TraceLine;

/// How many matching lines the report shows before the divergence.
pub const CONTEXT: usize = 5;

/// One line the two traces agreed on.
///
/// Both sides are kept: ours knows which peripheral address the instruction
/// touched, and MAME's carries the disassembly text that makes the context
/// readable.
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
    /// floor, not a result: the reference simply ran out.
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

/// No 6809 instruction costs fewer than two cycles, so a lower average is not
/// a slow machine — it is arithmetically impossible, and something is
/// miscounting.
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
    /// The last few matching lines, oldest first.
    pub context: Vec<Matched>,
    pub divergence: Divergence,
}

/// Walks the two traces together and stops at the first difference.
///
/// Neither side is required to know how long the other is: whichever ends
/// first says so in the [`Divergence`].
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

    let outcome = |matched, span, context: VecDeque<Matched>, divergence| Outcome {
        matched,
        span,
        context: context.into_iter().collect(),
        divergence,
    };

    loop {
        let (mine, theirs) = match (ours.next(), reference.next()) {
            (Some(mine), Some(theirs)) => (mine, theirs),
            // The reference ran out. Said out loud, because a short reference
            // must not read as a perfect score.
            (_, None) => return outcome(matched, span, context, Divergence::ReferenceExhausted),
            (None, Some(theirs)) => {
                return outcome(
                    matched,
                    span,
                    context,
                    Divergence::OursEnded { reference: theirs },
                );
            }
        };

        let fields = diff(&mine, &theirs);
        if !fields.is_empty() {
            return outcome(
                matched,
                span,
                context,
                Divergence::State {
                    ours: mine,
                    reference: theirs,
                    fields,
                },
            );
        }

        // The gap since the previous line is what the previous instruction
        // cost. Absolute counters are never compared: see the module docs.
        if let Some((last_mine, last_theirs)) = &previous {
            let ours_delta = mine.cycles - last_mine.cycles;
            let reference_delta = theirs.cycles - last_theirs.cycles;
            if ours_delta != reference_delta {
                return outcome(
                    matched,
                    span,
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
    /// The mean cost of the instructions that matched, in cycles.
    ///
    /// Measured over the *span* — the reference's cycle counter from the first
    /// matching line to the last — divided by the instructions in between. A
    /// line carries the state going into its instruction, so `n` lines bound
    /// `n - 1` instructions.
    ///
    /// `None` when fewer than two lines matched, which spans nothing.
    #[must_use]
    // A cycle count would have to reach 2^53 — nine hundred years at 1 MHz —
    // before an f64 lost a whole cycle of it, and this is a printed average.
    #[allow(clippy::cast_precision_loss)]
    pub fn cycles_per_instruction(&self) -> Option<f64> {
        let (first, last) = self.span?;
        let instructions = self.matched.checked_sub(1)?;
        if instructions == 0 {
            return None;
        }
        Some((last - first) as f64 / instructions as f64)
    }

    /// The ratio, when it is one no 6809 could produce.
    ///
    /// A mean below two cycles per instruction is not a fast machine, it is
    /// arithmetic that does not add up: a trace whose lines are not one per
    /// instruction, a cycle field read from the wrong column, two traces that
    /// slipped apart. This check costs one division and has no false
    /// positives, which is exactly the kind nobody should have to remember to
    /// run by hand.
    #[must_use]
    pub fn implausible_cycle_rate(&self) -> Option<f64> {
        self.cycles_per_instruction()
            .filter(|rate| *rate < MINIMUM_CYCLES_PER_INSTRUCTION)
    }

    /// The whole report: the score, the context, the difference field by
    /// field, and a hint when there is an obvious one.
    #[must_use]
    pub fn report(&self) -> String {
        // On its own line, and always spelled the same way, so that it can be
        // grepped out of a build log.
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

    /// What the divergence suggests, when it suggests something.
    ///
    /// At most three lines: where the value came from, what the machine was
    /// touching before, and what the shape of the difference means.
    /// Deliberately silent when there is nothing solid to say — a wrong hint
    /// costs more than no hint.
    #[must_use]
    pub fn hints(&self) -> Vec<String> {
        let mut hints = Vec::new();

        // Nothing to explain when the two traces never disagreed: one of them
        // simply ended. Saying where the last instruction read from would read
        // like a diagnosis of a divergence that did not happen.
        match self.divergence {
            Divergence::State { .. } | Divergence::Cycles { .. } => {}
            Divergence::ReferenceExhausted | Divergence::OursEnded { .. } => return hints,
        }
        let last = self.context.last();

        // Where the differing value was read from, named by the memory map.
        // This is the hint that points straight at the answer: a byte that
        // came back wrong out of the video window is a banking problem, and
        // one out of `$E7C8` is a chip that does not exist yet.
        let read = last.and_then(|m| m.ours.read);
        if let Some(addr) = read {
            hints.push(format!(
                "the last read of the instruction before the difference was \
                 ${addr:04X} — {}",
                region_of(addr)
            ));
        }

        // A peripheral access explains the divergences that are not at the
        // address they happen at: the monitor flips a bank bit, and the read
        // that comes back wrong is several instructions later. So the whole
        // context window is searched, not just the last line — and skipped
        // when it would only repeat the hint above.
        let touched = self
            .context
            .iter()
            .rev()
            .enumerate()
            .find_map(|(back, m)| m.ours.peripheral.map(|addr| (back, m, addr)));
        if let Some((back, m, addr)) = touched {
            if Some(addr) != read {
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

    /// A run that never disagreed has nothing to diagnose, and a hint there
    /// would read as a diagnosis of a divergence that did not happen.
    #[test]
    fn a_run_that_never_diverged_offers_no_hints() {
        let mut ours = lines(REFERENCE);
        ours[4].read = Some(0x414C);
        assert!(compare(ours, lines(REFERENCE)).hints().is_empty());
    }

    /// The arithmetic that caught a wrong unit in the documentation: cycles
    /// over instructions, which for a 6809 cannot be below two.
    #[test]
    fn the_cycle_rate_is_measured_over_the_span_of_the_matching_lines() {
        let outcome = compare(lines(REFERENCE), lines(REFERENCE));

        assert_eq!(outcome.span, Some((6, 27)));
        // Five instructions between the six lines, 21 cycles across them.
        assert_eq!(outcome.cycles_per_instruction(), Some(21.0 / 5.0));
        assert!(outcome.implausible_cycle_rate().is_none());
        assert!(outcome.report().contains("4.20 per instruction"));
    }

    /// A rate below two means something is miscounting — most likely two
    /// traces that are no longer one line per instruction.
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

    /// One line spans nothing, so there is no rate to report and nothing to
    /// declare implausible.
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

    /// The absolute counters are offset for ever — MAME charges the reset
    /// sequence and we do not — so only the deltas may be compared.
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

    /// The desynchronisation case, and the one that matters most: a step that
    /// emitted no line where MAME emitted one slips the two traces by one and
    /// every line after it is compared against the wrong instruction.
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

    /// A comparator that only looked at registers would call this a perfect
    /// run. Cycle counts are one of the things this project cares most about.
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

    /// The access that explains a divergence is rarely the instruction that
    /// diverged: the monitor flips a bank bit and the read that comes back
    /// wrong is several instructions later. That is what the boot trace
    /// actually does, so the hint has to look back over the whole context.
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

    /// The hint that points straight at the answer: not what the instruction
    /// was, but which part of the memory map the value came out of.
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

    /// One address, one hint. Saying it twice in different words reads like
    /// two clues.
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
