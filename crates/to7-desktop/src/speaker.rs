//! The sound card: the host's default output device, through `cpal`.
//!
//! Part of the binary rather than the library, like the window and the menu: it
//! needs a device, so nothing here can be tested on a build machine. What can
//! be — the buffer between the machine and the card, and the filter in front
//! of it — is `to7_desktop::audio`, and this only plumbs it to the card.
//!
//! Two threads meet here. The event loop calls [`Speaker::play`] once a frame;
//! `cpal` calls [`fill`]'s closure on a thread of its own whenever the card
//! wants more. They share one `Buffer`, behind a mutex, and each holds it for
//! as little as it can: the event loop for one push a frame, the card's thread
//! for one pull a request.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use to7_desktop::audio::{Buffer, DcBlocker, Stats};

/// When the card's thread asked, and how low the buffer was when it did —
/// written by that thread without a lock, read and reset by each report.
#[derive(Debug)]
struct Timing {
    /// The longest gap between two of the card's requests, in microseconds.
    card_gap: AtomicU64,
    /// How many requests the card made.
    requests: AtomicU64,
    /// The fewest samples the buffer held when a request arrived.
    lowest: AtomicUsize,
}

impl Timing {
    const fn new() -> Self {
        Self {
            card_gap: AtomicU64::new(0),
            requests: AtomicU64::new(0),
            lowest: AtomicUsize::new(usize::MAX),
        }
    }
}

/// The sound card, playing whatever the machine hands it.
pub struct Speaker {
    /// Kept alive, and that is all: dropping the stream stops the sound.
    _stream: cpal::Stream,
    /// The reservoir the sound card drains, shared with its thread.
    buffer: Arc<Mutex<Buffer>>,
    /// The coupling capacitor, on the machine's side of the buffer.
    filter: DcBlocker,
    /// What the card plays at: the rate the machine must be asked for.
    rate: u32,
    /// Whether the sound is off. The filter keeps running while it is, and
    /// only its output is replaced by silence — see [`Speaker::play`].
    muted: bool,
    /// What the buffer had been through at the last report, so that the next
    /// one says what changed. `None` unless `RUSTO770_SOUND_STATS` is set.
    reported: Option<Stats>,
    /// The card's side of the report.
    timing: Arc<Timing>,
    /// When the machine last handed a frame over, and the longest gap between
    /// two since the last report: the machine's side of it.
    last_play: Option<Instant>,
    play_gap: Duration,
}

impl std::fmt::Debug for Speaker {
    /// By hand: `cpal::Stream` does not derive it, and the workspace warns
    /// on a missing one.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Speaker")
            .field("rate", &self.rate)
            .finish_non_exhaustive()
    }
}

impl Speaker {
    /// Opens the host's default output device, at its own rate and in its own
    /// sample format, and starts it playing — silence, until the buffer has a
    /// margin to play from.
    ///
    /// # Errors
    ///
    /// No output device, a device that will not say how it plays, a sample
    /// format [`fill`] does not write, or a stream that does not start within
    /// two seconds. The emulator then runs silent: two seconds is long enough
    /// for a healthy device by far, and short enough that a stuck one does not
    /// hold up the window.
    pub fn open() -> Result<Self, Box<dyn std::error::Error>> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no sound output device")?;
        let supported = device.default_output_config()?;
        let rate = supported.sample_rate();
        let channels = usize::from(supported.channels());
        // Said once, at start-up, like the save state directory: which device
        // the sound goes to and how it plays is the first thing to know when
        // it does not sound right.
        let name = device.description().map_or_else(
            |_| String::from("an unnamed device"),
            |d| d.name().to_string(),
        );
        let period = match supported.buffer_size() {
            cpal::SupportedBufferSize::Range { min, max } => {
                format!("{min} to {max} frames a request")
            }
            cpal::SupportedBufferSize::Unknown => String::from("an unknown request size"),
        };
        println!(
            "sound: {name}, {rate} Hz, {channels} channel(s), {}, {period}",
            supported.sample_format()
        );
        let buffer = Arc::new(Mutex::new(Buffer::new(rate)));
        let timing = Arc::new(Timing::new());

        let config = supported.config();
        let report = |err| eprintln!("the sound card: {err}");
        let timeout = Some(Duration::from_secs(2));
        let stream = match supported.sample_format() {
            SampleFormat::F32 => device.build_output_stream(
                config,
                fill::<f32>(Arc::clone(&buffer), Arc::clone(&timing), channels),
                report,
                timeout,
            )?,
            SampleFormat::F64 => device.build_output_stream(
                config,
                fill::<f64>(Arc::clone(&buffer), Arc::clone(&timing), channels),
                report,
                timeout,
            )?,
            SampleFormat::I16 => device.build_output_stream(
                config,
                fill::<i16>(Arc::clone(&buffer), Arc::clone(&timing), channels),
                report,
                timeout,
            )?,
            SampleFormat::I32 => device.build_output_stream(
                config,
                fill::<i32>(Arc::clone(&buffer), Arc::clone(&timing), channels),
                report,
                timeout,
            )?,
            SampleFormat::U16 => device.build_output_stream(
                config,
                fill::<u16>(Arc::clone(&buffer), Arc::clone(&timing), channels),
                report,
                timeout,
            )?,
            other => return Err(format!("a sample format this does not play: {other}").into()),
        };

        stream.play()?;

        Ok(Self {
            _stream: stream,
            buffer,
            filter: DcBlocker::new(rate),
            rate,
            muted: false,
            reported: std::env::var_os("RUSTO770_SOUND_STATS").map(|_| Stats::default()),
            timing,
            last_play: None,
            play_gap: Duration::ZERO,
        })
    }

    /// The device's rate, in samples per second: what the machine has to be
    /// asked for with `Machine::enable_sound`.
    #[must_use]
    pub const fn rate(&self) -> u32 {
        self.rate
    }

    /// Hands a frame's samples to the card: filtered, silenced if the sound is
    /// off, and pushed into the buffer under one lock.
    ///
    /// **The filter runs whether or not the sound is off.** Skipped, it would
    /// remember the level from before the mute, and the first sample after it
    /// would be a step from there — a click. And silence is pushed rather than
    /// nothing, so that the buffer stays primed and turning the sound back on
    /// waits for no margin.
    ///
    /// The samples are filtered lazily, as the push takes them, so no
    /// intermediate `Vec` is built. If the lock cannot be taken nothing is
    /// pushed, and the card runs dry, which it knows how to do.
    pub fn play(&mut self, samples: impl IntoIterator<Item = f32>) {
        let now = Instant::now();
        if let Some(last) = self.last_play {
            self.play_gap = self.play_gap.max(now - last);
        }
        self.last_play = Some(now);
        let muted = self.muted;
        let filtered = samples.into_iter().map(|input| {
            let output = self.filter.filter(input);
            if muted { 0.0 } else { output }
        });
        if let Ok(mut buffer) = self.buffer.lock() {
            buffer.push(filtered);
        }
    }

    /// Turns the sound off, or back on. It takes effect after the buffer's
    /// margin, some 60 ms, like everything else that is played.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Whether the sound is off.
    #[must_use]
    pub const fn muted(&self) -> bool {
        self.muted
    }

    /// Prints what the buffer went through since the last report, if
    /// `RUSTO770_SOUND_STATS` is set: underruns and waits mean it ran dry,
    /// cut samples mean it overflowed, and the largest request is how much
    /// the card asks for at once.
    ///
    /// The two gaps say whose fault a run dry was. The machine's is the
    /// longest wait between two frames, measured here; the card's is the
    /// longest between two requests, measured on its thread with atomics, so
    /// that measuring adds no lock to the thread that has to answer quickly.
    /// It is how the stutter in a pair of USB earphones was found to be one
    /// 100 ms stall of the event loop, and the rest of it to be the machine's
    /// own key click.
    pub fn report(&mut self) {
        let Some(last) = self.reported else {
            return;
        };
        let Ok(now) = self.buffer.lock().map(|buffer| buffer.stats()) else {
            return;
        };
        let card_gap = self.timing.card_gap.swap(0, Ordering::Relaxed);
        let requests = self.timing.requests.swap(0, Ordering::Relaxed);
        let lowest = self.timing.lowest.swap(usize::MAX, Ordering::Relaxed);
        eprintln!(
            "sound: {} buffered, lowest {}, {} underrun(s), {} wait(s), {} cut, \
             {} requests of up to {}, longest gap: machine {} ms, card {} ms",
            now.buffered,
            lowest,
            now.underruns - last.underruns,
            now.waits - last.waits,
            now.trimmed - last.trimmed,
            requests,
            now.largest_request,
            self.play_gap.as_millis(),
            card_gap / 1000,
        );
        self.reported = Some(now);
        self.play_gap = Duration::ZERO;
    }
}

/// What the sound card's thread runs whenever it wants more: the buffer's
/// samples, each copied to every channel, in whatever type the card takes.
///
/// One function, generic over the type, rather than one closure per format in
/// [`Speaker::open`]: `f32` on a Mac, often `i16` or `i32` elsewhere, and the
/// only difference between them is the conversion at the end.
///
/// The card's slice is interleaved — left, right, left, right in stereo — and
/// the machine is mono, so the buffer is drained into `mono`, one sample per
/// instant, and each is written to its instant's channels. `mono` lives in the
/// closure and only grows: the card's thread has to answer quickly, and
/// nothing is allocated there once the card has settled on a size.
///
/// The lock is held for the drain alone. If it cannot be taken at all — a
/// thread panicked holding it — the card gets silence rather than whatever
/// its slice held: its equilibrium, which for an unsigned format is mid-scale
/// and not zero.
fn fill<T>(
    buffer: Arc<Mutex<Buffer>>,
    timing: Arc<Timing>,
    channels: usize,
) -> impl FnMut(&mut [T], &cpal::OutputCallbackInfo) + Send + 'static
where
    T: SizedSample + FromSample<f32>,
{
    let mut mono = Vec::new();
    let mut last: Option<Instant> = None;
    move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
        let now = Instant::now();
        if let Some(last) = last {
            let gap = u64::try_from((now - last).as_micros()).unwrap_or(u64::MAX);
            timing.card_gap.fetch_max(gap, Ordering::Relaxed);
        }
        last = Some(now);
        timing.requests.fetch_add(1, Ordering::Relaxed);
        mono.resize(data.len() / channels, 0.0);
        let pulled = match buffer.lock() {
            Ok(mut buffer) => {
                timing
                    .lowest
                    .fetch_min(buffer.stats().buffered, Ordering::Relaxed);
                buffer.pull(&mut mono);
                true
            }
            Err(_) => false,
        };
        if pulled {
            for (&sample, frame) in mono.iter().zip(data.chunks_exact_mut(channels)) {
                frame.fill(T::from_sample(sample));
            }
        } else {
            data.fill(T::EQUILIBRIUM);
        }
    }
}
