//! The speaker: two sources mixed, and the mix turned into samples.
//!
//! # Two sources, one speaker
//!
//! The TO7/70 makes sound two ways, and `thomson.cpp` mixes them equally into
//! one speaker — each at a volume of 0.5:
//!
//! | source | where | MAME |
//! |---|---|---|
//! | the buzzer, one bit | the MC6846's `CP2` | `DAC_1BIT` |
//! | a 6-bit DAC | the game PIA's port B, bits 0-5 | `DAC_6BIT_R2R` |
//!
//! [`level`] is that mix in whole numbers: the buzzer is worth a full-scale
//! DAC, so the speaker sees `0..=126`. There is no mute on this machine —
//! MAME's comes from the TO8's MC6846 and is not wired on a `to770`.
//!
//! # From a wire to samples
//!
//! The machine's levels change at instants counted in CPU cycles, a million a
//! second. A sound card wants numbers at a fixed rate of its own — 48 000 a
//! second, say — and the two do not divide: a sample is 20.833… cycles.
//!
//! **Each sample is the level averaged over its window**, not the level at
//! one instant in it. Picking one instant moves every edge to the next
//! sample, by a different amount each time, and a square wave whose edges
//! jitter like that grows frequencies that have nothing to do with its note:
//! aliasing, and it is audible. An average keeps an edge where it fell — an
//! edge in the middle of a window gives a value in between. That is a box
//! filter: not the best filter there is, but most of the way there, and
//! nothing beyond arithmetic.
//!
//! # Counting without a fraction
//!
//! The 20.833… cycles are never added up. Time is counted in a unit fine
//! enough for both a cycle and a sample to be whole: **a cycle is `rate`
//! units and a sample is a million** — [`crate::cassette`]'s trick, with a
//! unit that depends on the rate asked for. A sum of fractions drifts; this
//! cannot, and every cycle lands in exactly one sample.
//!
//! # When a level takes effect
//!
//! [`Sound::advance`] is told how many cycles have gone by and the level the
//! machine is at now. **The cycles are heard at the level from before**: an
//! instruction spends its cycles before its write takes effect, and the
//! machine reads the level at the instruction boundary, as it does
//! everything else — see [`crate::clock`]. Every change is therefore dated
//! to the end of the instruction that made it, a few microseconds late at
//! most and by the same rule for all of them.

/// The CPU's clock, which is the unit the machine counts time in.
const CYCLES_PER_SECOND: u64 = 1_000_000;

/// The 6-bit DAC at full scale, and the mask that keeps its six bits.
pub const DAC_MAX: u8 = 0x3F;

/// The loudest level: both sources full on. The buzzer weighs as much as the
/// whole DAC, as MAME's two equal volumes have it.
pub const MAX_LEVEL: u8 = 2 * DAC_MAX;

/// A window's sum with both sources full on for all of it.
const FULL_SCALE: u64 = CYCLES_PER_SECOND * MAX_LEVEL as u64;

/// What the speaker hears: the buzzer and the DAC, mixed equally.
///
/// `dac` is the port's whole byte; only its low six bits are wired.
#[must_use]
pub const fn level(buzzer: bool, dac: u8) -> u8 {
    (dac & DAC_MAX) + if buzzer { DAC_MAX } else { 0 }
}

/// The speaker's level, averaged into samples at the rate the host asks for.
///
/// Not part of a save state: the samples are on their way to the host's
/// sound card, and the window in progress is a fraction of a millisecond.
#[derive(Debug, Clone)]
pub struct Sound {
    /// Samples per second: the host's choice.
    rate: u32,
    /// The level the cycles to come are heard at.
    level: u8,
    /// Units already in the sample being built, below a million.
    filled: u64,
    /// The level times the units, over those.
    sum: u64,
    /// Finished samples, waiting for the frontend to take them.
    samples: Vec<f32>,
}

impl Sound {
    /// A silent speaker, producing `rate` samples per second.
    #[must_use]
    pub const fn new(rate: u32) -> Self {
        Self {
            rate,
            level: 0,
            filled: 0,
            sum: 0,
            samples: Vec::new(),
        }
    }

    /// Hears `cycles` at the level so far, then moves to `level`.
    ///
    /// Any number of cycles: a whole frame at once fills some 958 windows at
    /// 48 kHz, and two cycles fill none.
    pub fn advance(&mut self, cycles: u32, level: u8) {
        let mut units = u64::from(cycles) * u64::from(self.rate);
        while units > 0 {
            let free_space = CYCLES_PER_SECOND - self.filled;
            let take = units.min(free_space);
            self.sum += take * u64::from(self.level);
            units -= take;
            self.filled += take;
            // `==` and not `>=`: `take` never overfills the window, and if it
            // ever did, the subtraction above would panic rather than let a
            // wrong average through.
            if self.filled == CYCLES_PER_SECOND {
                self.samples.push(sample(self.sum));
                self.filled = 0;
                self.sum = 0;
            }
        }
        self.level = level;
    }

    /// The finished samples, oldest first, each between 0.0 and 1.0.
    ///
    /// Taking them empties the queue without giving its memory back, so a
    /// frontend draining it fifty times a second allocates nothing.
    pub fn drain(&mut self) -> std::vec::Drain<'_, f32> {
        self.samples.drain(..)
    }
}

/// A finished window's sum as a sample between 0.0 and 1.0.
///
/// `sum` is at most [`FULL_SCALE`], 126 million, past what an `f32` holds
/// exactly — so the cast can round, by six parts in a hundred million at
/// worst. A 16-bit sound card resolves one part in 65 536: the rounding is
/// 250 times below what any output can carry.
#[allow(clippy::cast_precision_loss)]
fn sample(sum: u64) -> f32 {
    sum as f32 / FULL_SCALE as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rates a host is likely to ask for, and one that divides nothing.
    const RATES: [u32; 4] = [22_050, 44_100, 48_000, 96_000];

    /// A speaker already sounding at `level`: zero cycles go by, and the
    /// level is taken.
    fn at(rate: u32, level: u8) -> Sound {
        let mut sound = Sound::new(rate);
        sound.advance(0, level);
        sound
    }

    /// A program for the speaker: `count` instructions of 2 to 20 cycles,
    /// each leaving a level behind. Irregular on purpose, and the same every
    /// run.
    fn program(count: u32) -> Vec<(u32, u8)> {
        (0..count)
            .map(|i| (2 + (i * 7) % 19, ((i * 37) % 127) as u8))
            .collect()
    }

    /// Every input, against the mix written as arithmetic on numbers rather
    /// than as a mask: the DAC's value is its byte modulo 64, the buzzer adds
    /// a full-scale DAC.
    #[test]
    fn the_mix_is_the_dacs_six_bits_plus_a_full_scale_buzzer() {
        for buzzer in [false, true] {
            for dac in 0..=255u8 {
                let expected = u32::from(dac) % 64 + if buzzer { 63 } else { 0 };
                assert_eq!(
                    u32::from(level(buzzer, dac)),
                    expected,
                    "buzzer {buzzer}, DAC ${dac:02X}"
                );
            }
        }
        assert_eq!(level(true, 0xFF), MAX_LEVEL, "the loudest is both, full on");
    }

    /// The worked example. At 48 kHz a window is 20.833 cycles. The level is
    /// 63 — the buzzer alone, half of full scale — for an instruction of 13
    /// cycles that leaves it at 0, and then 10 more cycles go by at 0. The
    /// window is high for 13 of its 20.833 cycles, so the sample is
    /// `0.5 × 13 / 20.833` = 0.312.
    ///
    /// It also pins *when* a level takes effect: had the 13 cycles been
    /// heard at the level the instruction left behind, the sample would be 0.
    #[test]
    fn an_edge_inside_a_window_weighs_by_the_time_on_each_side_of_it() {
        let mut sound = at(48_000, 63);

        sound.advance(13, 0);
        assert_eq!(sound.drain().count(), 0, "13 cycles do not fill a window");
        sound.advance(10, 0);

        let samples: Vec<f32> = sound.drain().collect();
        assert_eq!(
            samples.len(),
            1,
            "23 cycles fill one window and start another"
        );
        let expected = 0.5 * 13.0 / (1_000_000.0 / 48_000.0);
        assert!(
            (f64::from(samples[0]) - expected).abs() < 1e-6,
            "{} against {expected}",
            samples[0]
        );
    }

    /// A level held for a whole second gives a whole second of that level,
    /// exactly: full on is 1.0 and silence is 0.0, with no rounding in
    /// between.
    ///
    /// The floats are compared with `==` on purpose. Exactness is the claim:
    /// these three sums are whole numbers an `f32` holds without rounding,
    /// so a margin would only hide a sample that came out off.
    #[allow(clippy::float_cmp)]
    #[test]
    fn a_held_level_gives_a_constant_sample() {
        for rate in RATES {
            for (level, expected) in [(0, 0.0), (MAX_LEVEL, 1.0), (DAC_MAX, 0.5)] {
                let mut sound = at(rate, level);
                sound.advance(1_000_000, level);

                let samples: Vec<f32> = sound.drain().collect();
                assert_eq!(samples.len(), rate as usize, "one second at {rate} Hz");
                assert!(
                    samples.iter().all(|&s| s == expected),
                    "level {level} at {rate} Hz"
                );
            }
        }
    }

    /// Ten seconds of irregular instructions, at every rate: the number of
    /// samples is the duration times the rate, to the sample, whatever the
    /// instructions cost. A running sum of 20.833-cycle windows would have
    /// drifted.
    #[test]
    fn no_sample_is_gained_or_lost_over_a_long_run() {
        for rate in RATES {
            let mut sound = Sound::new(rate);
            let mut cycles = 0u64;
            let mut produced = 0u64;
            while cycles < 10_000_000 {
                for (cost, level) in program(1000) {
                    sound.advance(cost, level);
                    cycles += u64::from(cost);
                }
                produced += sound.drain().count() as u64;
            }

            assert_eq!(
                produced,
                cycles * u64::from(rate) / 1_000_000,
                "{cycles} cycles at {rate} Hz"
            );
        }
    }

    /// How the time is handed over does not matter. The same program is
    /// played once an instruction at a time, and once a cycle at a time —
    /// each instruction's cycles but the last heard at the level from
    /// before, the last one leaving the new level behind — and the samples
    /// are identical to the bit.
    #[test]
    fn splitting_the_cycles_changes_no_sample() {
        for rate in RATES {
            let mut whole = Sound::new(rate);
            let mut split = Sound::new(rate);
            let mut before = 0;
            for (cost, level) in program(20_000) {
                whole.advance(cost, level);
                for _ in 1..cost {
                    split.advance(1, before);
                }
                split.advance(1, level);
                before = level;
            }

            let whole: Vec<f32> = whole.drain().collect();
            let split: Vec<f32> = split.drain().collect();
            assert!(!whole.is_empty());
            assert_eq!(whole, split, "at {rate} Hz");
        }
    }

    /// Draining takes everything finished and leaves the window in progress
    /// alone.
    #[test]
    fn draining_empties_the_queue_and_keeps_the_window_in_progress() {
        let mut sound = at(48_000, MAX_LEVEL);
        sound.advance(30, MAX_LEVEL);

        assert_eq!(
            sound.drain().count(),
            1,
            "30 cycles are one window and a half"
        );
        assert_eq!(sound.drain().count(), 0, "and it was taken");

        sound.advance(12, MAX_LEVEL);
        assert_eq!(
            sound.drain().count(),
            1,
            "the half window carried over: 9.17 + 12 cycles fill the next one"
        );
    }
}
