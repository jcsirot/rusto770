//! Between the machine's samples and the sound card: a filter and a buffer.
//!
//! Neither touches a sound card. Opening one is the binary's job, through
//! `cpal`; what is decided about the samples on their way there is here, where
//! it can be tested without a device — the same split as [`crate::pace`] and
//! [`crate::scale`].
//!
//! # Two clocks that never quite agree
//!
//! The machine is paced on the host's clock: [`crate::pace`] runs a frame
//! every 19.968 ms, and the frame hands over its 958-odd samples at once. The
//! sound card plays on a quartz of its own, a few hundred samples at a time,
//! whenever it is ready for more. The two rates are the same on paper and
//! differ by some tens of parts per million in fact — 50 ppm at 48 kHz is 2.4
//! samples a second, and 60 ms after twenty minutes.
//!
//! [`Buffer`] is the reservoir between them. It absorbs the lumps — a frame's
//! worth, then nothing for 20 ms — and the slow drift, and it decides what to
//! do at the two edges:
//!
//! - **It runs dry** when the machine falls behind: a window dragged, a modal
//!   dialog, frames `pace` gave up. The last sample fades to silence over a
//!   few milliseconds — dropped to zero at once it would click, and held it
//!   would leave a standing level on the speaker for as long as the stall
//!   lasts — and nothing new plays until a margin of three frames has built
//!   up again. Without that margin a buffer refilled
//!   a frame at a time would run dry between every two frames.
//! - **It overflows** when the drift goes the other way, over a long session.
//!   Past six frames the oldest samples go, back down to the margin: one cut,
//!   and then room for tens of minutes of drift, rather than a cut at every
//!   frame.
//!
//! **Both grow with the card's requests.** A card asks for what it asks for —
//! 512 samples on a Mac, several thousand on some others — and a margin smaller
//! than one request would run dry at every request. So the margin is three
//! frames or the largest request seen and a frame, whichever is more, and the
//! ceiling twice that.
//!
//! Pacing the machine on the sound card instead is the other school, and a
//! defensible one. It is not this one because everything in `pace` is built
//! and tested on the host's clock, and because the sound is optional: a
//! machine with no sound card has to run as well.
//!
//! # The level the speaker would never see
//!
//! The machine's samples run from 0.0 to 1.0, and at rest the buzzer is high:
//! the monitor leaves `CP2` up, so a silent machine sits at 0.5. On the real
//! one a coupling capacitor between the board and the amplifier passes the
//! vibration and blocks the standing level. [`DcBlocker`] is that capacitor.

use std::collections::VecDeque;

/// How fast a held sample fades to silence once the buffer has run dry: the
/// time it takes to fall to about a third, in seconds.
///
/// Five milliseconds: slow enough that the fade is not itself a click, and
/// fast enough that a stall leaves no standing level on the speaker.
const FADE_SECONDS: f64 = 0.005;

/// Where the filter starts to let sound through. 20 Hz is the bottom of human
/// hearing: anything slower than that is an offset, not a sound.
const CUTOFF_HZ: f32 = 20.0;

/// A one-pole high-pass filter: the coupling capacitor between the machine and
/// its speaker.
///
/// `y[n] = x[n] − x[n−1] + r × y[n−1]`. A constant input makes the difference
/// zero and the output dies away; a vibration passes almost untouched.
#[derive(Debug)]
pub struct DcBlocker {
    /// How much of the last output carries over: `e^(−2π × cutoff / rate)`,
    /// just under 1.
    r: f32,
    /// The input before this one. `None` until the first sample, which is
    /// then taken as its own past — see [`DcBlocker::filter`].
    last_in: Option<f32>,
    /// The output before this one.
    last_out: f32,
}

impl DcBlocker {
    /// A filter for samples at `rate` per second.
    #[must_use]
    pub fn new(rate: u32) -> Self {
        Self {
            r: (-2.0 * std::f32::consts::PI * CUTOFF_HZ / f64::from(rate) as f32).exp(),
            last_in: None,
            last_out: 0.0,
        }
    }

    /// The next sample, filtered.
    ///
    /// **The first sample is its own past.** The machine is already at 0.5
    /// when sound starts — at start-up, and after a save state is loaded — and
    /// a filter that assumed a past of 0.0 would see a step from silence and
    /// pass it on: a click every time. Taken as its own past, a level held from
    /// the start comes out as silence from the start.
    pub fn filter(&mut self, x: f32) -> f32 {
        let y = x - self.last_in.unwrap_or(x) + self.r * self.last_out;
        self.last_out = y;
        self.last_in = Some(x);
        y
    }
}

/// What a [`Buffer`] has been through, counted since it was made: enough to
/// tell a sound that stutters because it runs dry from one that stutters
/// because it overflows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    /// How many times the samples ran out part-way through a request.
    pub underruns: u64,
    /// How many requests were answered with the held sample because the
    /// margin was not built up yet.
    pub waits: u64,
    /// How many samples overflow cut away, never played.
    pub trimmed: u64,
    /// The largest request the sound card made, in samples of one channel.
    pub largest_request: usize,
    /// How many samples are waiting right now.
    pub buffered: usize,
}

/// The reservoir between the machine's frames and the sound card.
///
/// The machine's side calls [`Buffer::push`] once a frame and the sound card's
/// calls [`Buffer::pull`] whenever it wants more. Those are two threads, and
/// this type knows nothing about it: sharing it between them is the caller's
/// business, so everything here can be tested by calling the two in whatever
/// order a test likes.
#[derive(Debug)]
pub struct Buffer {
    /// The samples waiting to be played, oldest first.
    samples: VecDeque<f32>,
    /// The last sample played, which an underrun starts from and fades out.
    last: f32,
    /// How much of `last` is left after one more sample of fading:
    /// `e^(−1 / (rate × FADE_SECONDS))`, just under 1.
    fade: f32,
    /// Whether the margin has been built up since the buffer last ran dry.
    /// False until then, and nothing is played while it is.
    primed: bool,
    /// One frame's worth of samples at this rate: the unit the margin and the
    /// ceiling are counted in.
    frame: usize,
    /// What has happened so far, for a frontend that wants to say.
    stats: Stats,
}

impl Buffer {
    /// An empty buffer for samples at `rate` per second.
    ///
    /// The margin and the ceiling are counted in frames, and a frame in
    /// samples depends on the rate — 880 at 44.1 kHz, 1917 at 96 kHz — so it
    /// is worked out here from [`crate::pace::FRAME`] rather than fixed.
    #[must_use]
    pub fn new(rate: u32) -> Self {
        Self {
            samples: VecDeque::new(),
            last: 0.0,
            fade: (-1.0 / (f64::from(rate) * FADE_SECONDS)).exp() as f32,
            primed: false,
            frame: (crate::pace::FRAME.as_secs_f64() * f64::from(rate)).round() as usize,
            stats: Stats::default(),
        }
    }

    /// The margin to build up before playing: three frames, or one request of
    /// the card's and a frame, whichever is more.
    ///
    /// Three frames ride out a late frame. But a card asks for what it asks
    /// for — 512 samples on a Mac, and up to several thousand elsewhere — and
    /// a margin smaller than one request runs dry at every request however
    /// well the machine keeps up. So the margin grows to the largest request
    /// seen, plus a frame for the machine's own lumps.
    fn target(&self) -> usize {
        (3 * self.frame).max(self.stats.largest_request + self.frame)
    }

    /// Past this, the oldest samples go: twice the margin. Between two
    /// requests the buffer gains up to a request's worth on top of the
    /// margin, and that must not count as overflow.
    fn ceiling(&self) -> usize {
        2 * self.target()
    }

    /// Adds a frame's samples at the end.
    ///
    /// Past the ceiling, the oldest go until the buffer is back at its margin
    /// — at the margin rather than at the ceiling, so that one overflow is one
    /// cut and not a cut at every frame that follows.
    pub fn push(&mut self, samples: impl IntoIterator<Item = f32>) {
        self.samples.extend(samples);
        if self.samples.len() > self.ceiling() {
            let cut = self.samples.len() - self.target();
            self.samples.drain(..cut);
            self.stats.trimmed += cut as u64;
        }
    }

    /// Fills `out` with the oldest samples, for the sound card.
    ///
    /// Until the margin has been built up, nothing is played: the last sample
    /// fades to silence over a few milliseconds. If the samples run out
    /// part-way, the rest of `out` fades the same way, and the margin has to be
    /// built up again before anything new plays.
    ///
    /// **Faded, not held.** The samples are already filtered, so the last one
    /// is near zero at rest — but in the middle of a note it can be a quarter
    /// of full scale, and holding it would leave that standing on the speaker
    /// for as long as the machine stalls, and click when it came back. Dropping
    /// straight to zero would click at once. A five-millisecond fade does
    /// neither.
    pub fn pull(&mut self, out: &mut [f32]) {
        self.stats.largest_request = self.stats.largest_request.max(out.len());
        // Not primed: wait for the margin, repeating the last sample meanwhile.
        if !self.primed {
            if self.samples.len() < self.target() {
                for slot in out.iter_mut() {
                    self.last *= self.fade;
                    *slot = self.last;
                }
                self.stats.waits += 1;
                return;
            }
            self.primed = true;
        }

        // Every slot gets `last`: a sample that is there becomes it first, and
        // one that is not fades it a little further. One write, so the two
        // cases cannot drift apart.
        for slot in out.iter_mut() {
            if let Some(sample) = self.samples.pop_front() {
                self.last = sample;
            } else {
                // Ran dry part-way: fade out from the last sample and build
                // the margin up again before playing on.
                self.last *= self.fade;
                if self.primed {
                    self.stats.underruns += 1;
                }
                self.primed = false;
            }
            *slot = self.last;
        }
    }

    /// What has happened so far, and how many samples are waiting.
    #[must_use]
    pub fn stats(&self) -> Stats {
        Stats {
            buffered: self.samples.len(),
            ..self.stats
        }
    }
}

#[cfg(test)]
mod tests {
    // Every sample here is either copied through untouched or computed from
    // whole numbers an `f32` holds exactly, so `==` is the claim being made:
    // a margin would hide a sample that came out wrong.
    #![allow(clippy::float_cmp)]

    use super::*;

    const RATE: u32 = 48_000;

    /// `n` distinct samples, `1.0, 2.0, …`, so that the order and the count
    /// of what comes out can be read off the values.
    fn ramp(n: usize) -> Vec<f32> {
        (1..=n)
            .map(|i| f32::from(u16::try_from(i).expect("a ramp this short fits a u16")))
            .collect()
    }

    /// Pulls `n` samples in one request.
    fn pull(buffer: &mut Buffer, n: usize) -> Vec<f32> {
        let mut out = vec![f32::NAN; n];
        buffer.pull(&mut out);
        out
    }

    /// What a small sound card asks for at a time: a Mac's is 512.
    const CHUNK: usize = 64;

    /// Pulls `n` samples the way a card does, a request of [`CHUNK`] at a
    /// time, so that no request is large enough to move the margin.
    fn drain(buffer: &mut Buffer, n: usize) -> Vec<f32> {
        let mut played = Vec::with_capacity(n);
        while played.len() < n {
            played.extend(pull(buffer, CHUNK.min(n - played.len())));
        }
        played
    }

    // --- The filter ---

    /// The buzzer rests high, so the very first sample the filter sees is
    /// already 0.5. Taken as its own past, it gives no step to pass on: a
    /// level held from the start comes out as silence from the start, with
    /// no click.
    #[test]
    fn a_level_held_from_the_first_sample_is_silence_from_the_first_sample() {
        let mut filter = DcBlocker::new(RATE);

        for _ in 0..RATE {
            assert_eq!(filter.filter(0.5), 0.0);
        }
    }

    /// A step does get through — it is a change, and a change is sound — and
    /// then dies away. A 20 Hz cutoff is a time constant of 8 ms, so 100 ms
    /// later it is gone.
    #[test]
    fn a_step_passes_and_then_dies_away() {
        let mut filter = DcBlocker::new(RATE);
        filter.filter(0.0);

        assert_eq!(filter.filter(0.5), 0.5, "the step itself");
        let tenth_of_a_second = RATE / 10;
        let mut last = 0.0;
        for _ in 1..tenth_of_a_second {
            last = filter.filter(0.5);
        }
        assert!(last.abs() < 1e-3, "{last} after 100 ms");
    }

    /// A note far above the cutoff goes through at its own amplitude: a
    /// 1 kHz sine riding on an offset loses the offset and keeps its swing,
    /// to within a percent.
    #[test]
    fn a_note_above_the_cutoff_keeps_its_amplitude() {
        let mut filter = DcBlocker::new(RATE);
        let sine = |n: u32| {
            let phase = 2.0 * std::f64::consts::PI * 1000.0 * f64::from(n) / f64::from(RATE);
            (0.25 + 0.25 * phase.sin()) as f32
        };

        // Let the offset die away, then look at a whole number of periods.
        for n in 0..RATE / 5 {
            filter.filter(sine(n));
        }
        let settled: Vec<f32> = (RATE / 5..RATE / 5 + RATE / 100)
            .map(|n| filter.filter(sine(n)))
            .collect();

        let peak = settled.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
        let mean = settled.iter().sum::<f32>() / f32::from(u16::try_from(settled.len()).unwrap());
        assert!((peak - 0.25).abs() < 0.0025, "a peak of {peak}");
        assert!(mean.abs() < 0.0025, "a mean of {mean}: the offset is gone");
    }

    // --- The buffer ---

    /// Three frames of margin and six of ceiling, at any rate the host may
    /// ask for, as long as the card asks for less than two frames at a time: a frame is 19 968 µs, so `19 968 × rate / 1 000 000`
    /// samples, rounded.
    #[test]
    fn the_margin_is_three_frames_and_the_ceiling_six_at_any_rate() {
        for rate in [44_100u32, 48_000, 96_000] {
            let frame = (19_968 * u64::from(rate) + 500_000) / 1_000_000;
            let buffer = Buffer::new(rate);

            assert_eq!(buffer.target() as u64, 3 * frame, "at {rate} Hz");
            assert_eq!(buffer.ceiling() as u64, 6 * frame, "at {rate} Hz");
        }
    }

    /// Nothing pushed, nothing to play: silence, not garbage.
    #[test]
    fn a_new_buffer_plays_silence() {
        let mut buffer = Buffer::new(RATE);

        assert!(pull(&mut buffer, 512).iter().all(|&s| s == 0.0));
    }

    /// Short of the margin, nothing pushed is served yet: playing it would
    /// run dry again within the frame.
    #[test]
    fn nothing_is_played_until_the_margin_is_built_up() {
        let mut buffer = Buffer::new(RATE);
        buffer.push(ramp(buffer.target() - 1));

        assert!(pull(&mut buffer, 512).iter().all(|&s| s == 0.0));
        assert_eq!(
            buffer.samples.len(),
            buffer.target() - 1,
            "and nothing was taken"
        );
    }

    /// Once primed, every sample comes out once, in order, whatever size the
    /// sound card asks for at a time.
    #[test]
    fn once_primed_every_sample_comes_out_once_and_in_order() {
        let mut buffer = Buffer::new(RATE);
        let pushed = ramp(buffer.target());
        buffer.push(pushed.iter().copied());

        let mut played = Vec::new();
        for size in [1, 100, 441, 512].iter().cycle() {
            if played.len() + size > pushed.len() {
                break;
            }
            played.extend(pull(&mut buffer, *size));
        }

        assert_eq!(played, pushed[..played.len()]);
    }

    /// Running dry part-way through a request fades out from the last sample
    /// played: no drop to zero, which would click, and no level left standing
    /// once the fade is over — 50 ms is ten time constants.
    #[test]
    fn running_dry_fades_out_from_the_last_sample() {
        let mut buffer = Buffer::new(RATE);
        let pushed = ramp(buffer.target());
        let last = *pushed.last().unwrap();
        buffer.push(pushed);

        let target = buffer.target();
        let fifty_ms = RATE as usize / 20;
        let played = drain(&mut buffer, target + fifty_ms);

        assert_eq!(played[target - 1], last);
        let faded = &played[target..];
        assert!(
            faded[0] < last && faded[0] > 0.99 * last,
            "no drop: {}",
            faded[0]
        );
        assert!(faded.windows(2).all(|w| w[1] < w[0]), "always falling");
        let end = *faded.last().unwrap();
        assert!(end < 1e-4 * last, "{end} left after 50 ms");
    }

    /// After running dry, the margin has to be built up again before
    /// anything new is played: one sample short of it, the fade goes on and
    /// none of the new samples is served; at it, they play.
    #[test]
    fn after_running_dry_the_margin_is_built_up_again() {
        let mut buffer = Buffer::new(RATE);
        buffer.push(ramp(buffer.target()));
        let target = buffer.target();
        let fading = *drain(&mut buffer, target + 1).last().unwrap();

        buffer.push(vec![-1.0; target - 1]);
        let waiting = pull(&mut buffer, 64);
        assert!(
            waiting.iter().all(|&s| s > 0.0 && s < fading),
            "still fading"
        );
        assert_eq!(buffer.samples.len(), target - 1, "and nothing was taken");

        buffer.push([-1.0]);
        assert!(pull(&mut buffer, 64).iter().all(|&s| s == -1.0));
    }

    /// Past the ceiling, the oldest samples go and the buffer is back at its
    /// margin: one cut, and then room for the drift to build up again rather
    /// than a cut at every frame.
    #[test]
    fn past_the_ceiling_the_oldest_go_and_the_margin_is_kept() {
        let mut buffer = Buffer::new(RATE);
        let pushed = ramp(buffer.ceiling() + 1);
        buffer.push(pushed.iter().copied());

        let target = buffer.target();
        assert_eq!(buffer.samples.len(), target);
        let played = drain(&mut buffer, target);
        assert_eq!(
            played,
            pushed[pushed.len() - target..],
            "the newest are kept"
        );
    }

    /// At the ceiling exactly, nothing goes.
    #[test]
    fn up_to_the_ceiling_nothing_is_dropped() {
        let mut buffer = Buffer::new(RATE);
        buffer.push(ramp(buffer.ceiling()));

        assert_eq!(buffer.samples.len(), buffer.ceiling());
    }

    // --- The counters ---

    /// Each kind of trouble is counted as what it is: a request answered while
    /// the margin builds up is a wait, running out part-way is an underrun,
    /// and overflow counts the samples it cut.
    #[test]
    fn the_counters_tell_running_dry_from_overflowing() {
        let mut buffer = Buffer::new(RATE);
        let target = buffer.target();
        let ceiling = buffer.ceiling();

        pull(&mut buffer, 100);
        assert_eq!(buffer.stats().waits, 1, "nothing to play yet");

        buffer.push(ramp(target));
        drain(&mut buffer, target + 1);
        assert_eq!(buffer.stats().underruns, 1, "ran out one sample short");
        pull(&mut buffer, 10);
        assert_eq!(
            buffer.stats().underruns,
            1,
            "waiting again is not a second underrun"
        );

        buffer.push(ramp(ceiling + 1));
        assert_eq!(buffer.stats().trimmed, (ceiling + 1 - target) as u64);
        assert_eq!(buffer.stats().buffered, target);
        assert_eq!(buffer.stats().largest_request, 100);
    }

    /// A card that asks for 8 192 samples at a time — more than three frames —
    /// is kept fed: the margin grows to one request and a frame, and with the
    /// machine producing at the card's rate nothing runs dry and nothing is
    /// cut. With a margin of three frames, every request would run dry.
    #[test]
    fn a_card_that_asks_for_more_than_the_margin_is_kept_fed() {
        const REQUEST: usize = 8192;
        let mut buffer = Buffer::new(RATE);
        let frame = buffer.frame;
        let mut out = vec![0.0; REQUEST];

        // Ten seconds, a sample at a time: a frame arrives every `frame`
        // samples, and the card takes a request every `REQUEST`.
        let mut primed_once = false;
        let mut underruns_after = 0;
        let mut trimmed_before = 0;
        for t in 1..=10 * RATE as usize {
            if t % frame == 0 {
                buffer.push(vec![0.25; frame]);
            }
            if t % REQUEST == 0 {
                let before = buffer.stats().underruns;
                buffer.pull(&mut out);
                if primed_once {
                    underruns_after += buffer.stats().underruns - before;
                }
                if !primed_once && buffer.primed {
                    primed_once = true;
                    trimmed_before = buffer.stats().trimmed;
                }
            }
        }

        assert!(primed_once, "the margin was reached");
        assert_eq!(buffer.target(), REQUEST + frame);
        assert_eq!(underruns_after, 0);
        // Before the card's first request its size is unknown, and the frames
        // that arrive meanwhile can overflow the three-frame ceiling: silence
        // at start-up, cut once. After that, nothing.
        assert_eq!(buffer.stats().trimmed, trimmed_before);
    }
}
