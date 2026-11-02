//! When the next frame is due, and what to do when the host has fallen behind.
//!
//! The TO7/70 runs at 1 MHz and a frame is 19 968 cycles, so 50.08 Hz. Frame
//! *n* is due at `n * FRAME` after the loop started, measured from one origin.
//! A frame more than one `FRAME` late is abandoned along with the ones in
//! between, and the loop resumes at the next frame still ahead. Design notes
//! are in `docs/to7-desktop.md`.

use std::time::Duration;

/// Cycles in one frame, from the machine rather than from a constant here.
pub const CYCLES_PER_FRAME: u32 = to7_core::frame::CYCLES_PER_FRAME;

/// How long one frame lasts on the wall clock.
///
/// One cycle is one microsecond at 1 MHz, so 19 968 cycles are 19.968 ms:
/// 50.08 Hz, not a rounded 50.
pub const FRAME: Duration = Duration::from_nanos(CYCLES_PER_FRAME as u64 * 1_000);

/// When frame `number` is due, measured from the moment the loop started.
///
/// A product of the frame number, not a running sum.
#[must_use]
pub fn due(number: u64) -> Duration {
    Duration::from_nanos(number.saturating_mul(FRAME.as_nanos() as u64))
}

/// What the loop should do about the frame it is holding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// Not due yet: there is this much time left to give back to the host.
    Wait(Duration),
    /// Due, or a little past due. Run it now.
    Run,
    /// So far past due that the frames in between are abandoned. The loop
    /// carries on at frame `resume`, and `dropped` is how many it gave up.
    Behind { resume: u64, dropped: u64 },
}

/// What to do about frame `number`, given how long the loop has been running.
///
/// The threshold for giving up is one whole frame; less late than that runs
/// at once.
#[must_use]
pub fn pace(elapsed: Duration, number: u64) -> Pace {
    let due = due(number);
    let Some(late) = elapsed.checked_sub(due) else {
        return Pace::Wait(due - elapsed);
    };
    if late < FRAME {
        return Pace::Run;
    }
    // Where the loop should be by now, plus one: the frame that is next due.
    let resume = (elapsed.as_nanos() / FRAME.as_nanos()) as u64 + 1;
    Pace::Behind {
        resume,
        dropped: resume - number,
    }
}

/// How much of a wait to hand to `thread::sleep`, and how much to spin out.
///
/// The sleep is `remaining` less [`SPIN_MARGIN`]. A wait shorter than the
/// margin is all spin, and a spin is never longer than the margin.
#[must_use]
pub fn split(remaining: Duration) -> (Duration, Duration) {
    let sleep = remaining.saturating_sub(SPIN_MARGIN);
    (sleep, remaining - sleep)
}

/// How much of a wait is spun rather than slept: two milliseconds.
pub const SPIN_MARGIN: Duration = Duration::from_millis(2);

/// Runs one frame's worth of cycles, `step` by `step`, and says how far the
/// last instruction ran past the frame's end.
///
/// `carry` is what the previous frame overran by, and it counts towards this
/// one. Over any number of frames the machine runs as many cycles as the
/// frames hold, to within one instruction.
///
/// `step` runs one instruction and returns what it cost. Its error stops the
/// frame where it is and is handed back: whatever stopped the CPU is the
/// caller's to report.
pub fn run_frame<E>(carry: u32, mut step: impl FnMut() -> Result<u32, E>) -> Result<u32, E> {
    let mut spent = carry;
    while spent < CYCLES_PER_FRAME {
        spent += step()?;
    }
    Ok(spent - CYCLES_PER_FRAME)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A loop of `NOP` and `BRA`, two cycles then three, for a thousand
    /// frames: carried over, the overruns never add up, and the machine has
    /// run exactly the frames' cycles plus what the last instruction ran past
    /// — under one instruction.
    #[test]
    fn a_frame_starts_where_the_last_one_overran() {
        let costs = [2u32, 3];
        let mut next = 0;
        let mut total = 0u64;
        let mut carry = 0;
        for _ in 0..1000 {
            carry = run_frame(carry, || {
                let cost = costs[next % 2];
                next += 1;
                total += u64::from(cost);
                Ok::<_, ()>(cost)
            })
            .unwrap();
            assert!(carry < 3, "a frame overruns by less than an instruction");
        }

        assert_eq!(
            total,
            1000 * u64::from(CYCLES_PER_FRAME) + u64::from(carry),
            "every cycle run is a frame's, or the overrun the next one starts with"
        );
    }

    /// Without the carry the same loop gains on the frames.
    #[test]
    fn starting_every_frame_from_zero_would_gain_on_the_clock() {
        let mut total = 0u64;
        let mut next = 0;
        for _ in 0..1000 {
            run_frame(0, || {
                let cost = [2u32, 3][next % 2];
                next += 1;
                total += u64::from(cost);
                Ok::<_, ()>(cost)
            })
            .unwrap();
        }

        assert!(total > 1000 * u64::from(CYCLES_PER_FRAME) + 1000, "{total}");
    }

    /// A step that fails stops the frame there, and the failure comes back.
    #[test]
    fn a_failing_step_stops_the_frame_and_is_handed_back() {
        let mut steps = 0;
        let result = run_frame(0, || {
            steps += 1;
            if steps == 10 { Err("trapped") } else { Ok(4) }
        });

        assert_eq!(result, Err("trapped"));
        assert_eq!(steps, 10, "nothing ran after it");
    }

    #[test]
    fn a_frame_is_the_machines_own_and_not_a_rounded_fifty_hertz() {
        assert_eq!(CYCLES_PER_FRAME, 19_968);
        assert_eq!(FRAME, Duration::from_micros(19_968));
        assert_ne!(FRAME, Duration::from_millis(20), "50 Hz is not 50.08 Hz");
    }

    #[test]
    fn frame_zero_is_due_at_once() {
        assert_eq!(due(0), Duration::ZERO);
    }

    /// The deadline is a product of the frame number, checked against an
    /// independent expression of the same quantity rather than against a
    /// second copy of the implementation.
    #[test]
    fn no_deadline_drifts_from_the_arithmetic_over_a_long_run() {
        // Twenty minutes of frames, at every step.
        for number in 0..60_000u64 {
            let expected = Duration::from_nanos(number * 19_968_000);
            assert_eq!(due(number), expected, "frame {number}");
        }
    }

    /// The product still holds far past a `u32` of frames.
    #[test]
    fn the_deadline_holds_far_past_a_thirty_two_bit_frame_count() {
        for number in [1_000_000u64, 3_000_000, 5_000_000_000] {
            assert_eq!(due(number), Duration::from_nanos(number * 19_968_000));
        }
    }

    #[test]
    fn a_frame_not_yet_due_reports_the_time_left() {
        let elapsed = due(10) - Duration::from_millis(5);

        assert_eq!(pace(elapsed, 10), Pace::Wait(Duration::from_millis(5)));
    }

    #[test]
    fn a_frame_exactly_due_runs() {
        assert_eq!(pace(due(10), 10), Pace::Run);
    }

    /// A little late is normal and is not a reason to drop anything: the next
    /// deadline is still where it always was, so the loop pulls itself back
    /// into step on its own.
    #[test]
    fn being_less_than_a_frame_late_runs_rather_than_dropping() {
        let elapsed = due(10) + FRAME - Duration::from_nanos(1);

        assert_eq!(pace(elapsed, 10), Pace::Run);
    }

    #[test]
    fn a_long_stall_drops_the_frames_it_missed() {
        // The host went away for a hundred frames.
        let elapsed = due(110);

        assert_eq!(
            pace(elapsed, 10),
            Pace::Behind {
                resume: 111,
                dropped: 101
            }
        );
    }

    /// What is resumed is the next frame that is *due*, so the very next call
    /// runs immediately rather than waiting out a frame that is already past.
    #[test]
    fn what_is_resumed_is_the_next_frame_still_ahead() {
        let elapsed = due(110) + Duration::from_millis(7);
        let Pace::Behind { resume, .. } = pace(elapsed, 10) else {
            panic!("a hundred frames late is behind");
        };

        assert!(due(resume) > elapsed, "the resumed frame is still ahead");
        assert!(
            due(resume) - elapsed < FRAME,
            "and it is the first one that is"
        );
    }

    #[test]
    fn a_wait_is_slept_a_margin_short_and_spun_out() {
        let (sleep, spin) = split(Duration::from_millis(15));

        assert_eq!(sleep, Duration::from_millis(13));
        assert_eq!(spin, SPIN_MARGIN);
        assert_eq!(sleep + spin, Duration::from_millis(15), "nothing is lost");
    }

    #[test]
    fn a_wait_shorter_than_the_margin_is_all_spin() {
        let (sleep, spin) = split(Duration::from_micros(500));

        assert_eq!(sleep, Duration::ZERO);
        assert_eq!(spin, Duration::from_micros(500));
    }
}
