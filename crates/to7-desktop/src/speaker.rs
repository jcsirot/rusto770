use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use to7_desktop::audio::{Buffer, DcBlocker};

pub struct Speaker {
    /// Kept alive, and that is all: dropping the stream stops the sound.
    _stream: cpal::Stream,
    /// The reservoir the sound card drains, shared with its thread.
    buffer: Arc<Mutex<Buffer>>,
    /// The coupling capacitor, on the machine's side of the buffer.
    filter: DcBlocker,
    /// What the card plays at: the rate the machine must be asked for.
    rate: u32,
    /// Indicates if the speaker is muted.
    muted: bool,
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
    pub fn open() -> Result<Self, Box<dyn std::error::Error>> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no sound output device")?;
        let supported = device.default_output_config()?;
        let rate = supported.sample_rate();
        let channels = usize::from(supported.channels());
        let buffer = Arc::new(Mutex::new(Buffer::new(rate)));

        let config = supported.config();
        let report = |err| eprintln!("the sound card: {err}");
        let timeout = Some(Duration::from_secs(2));
        let stream = match supported.sample_format() {
            SampleFormat::F32 => device.build_output_stream(
                config,
                fill::<f32>(Arc::clone(&buffer), channels),
                report,
                timeout,
            )?,
            SampleFormat::F64 => device.build_output_stream(
                config,
                fill::<f64>(Arc::clone(&buffer), channels),
                report,
                timeout,
            )?,
            SampleFormat::I16 => device.build_output_stream(
                config,
                fill::<i16>(Arc::clone(&buffer), channels),
                report,
                timeout,
            )?,
            SampleFormat::I32 => device.build_output_stream(
                config,
                fill::<i32>(Arc::clone(&buffer), channels),
                report,
                timeout,
            )?,
            SampleFormat::U16 => device.build_output_stream(
                config,
                fill::<u16>(Arc::clone(&buffer), channels),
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
        })
    }

    #[must_use]
    pub const fn rate(&self) -> u32 {
        self.rate
    }

    pub fn play(&mut self, samples: impl IntoIterator<Item = f32>) {
        let muted = self.muted;
        let filtered = samples.into_iter().map(|input| {
            let output = self.filter.filter(input);
            if muted { 0.0 } else { output }
        });
        if let Ok(mut buffer) = self.buffer.lock() {
            buffer.push(filtered);
        }
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    #[must_use]
    pub const fn muted(&self) -> bool {
        self.muted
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
    channels: usize,
) -> impl FnMut(&mut [T], &cpal::OutputCallbackInfo) + Send + 'static
where
    T: SizedSample + FromSample<f32>,
{
    let mut mono = Vec::new();
    move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
        mono.resize(data.len() / channels, 0.0);
        let pulled = match buffer.lock() {
            Ok(mut buffer) => {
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
