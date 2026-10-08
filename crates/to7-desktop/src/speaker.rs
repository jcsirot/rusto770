use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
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

        let buffer_audio_card = Arc::clone(&buffer);
        let mut mono = Vec::new();
        let stream = device.build_output_stream(
            supported.config(),
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                mono.resize(data.len() / channels, 0.0);
                let pulled = match buffer_audio_card.lock() {
                    Ok(mut buffer) => {
                        buffer.pull(&mut mono);
                        true
                    }
                    Err(_) => false,
                };
                if pulled {
                    for (val, chunk) in mono.iter().zip(data.chunks_exact_mut(channels)) {
                        chunk.fill(*val);
                    }
                } else {
                    data.fill(0.0);
                }
            },
            move |err| {
                eprintln!("the sound card: {err}");
            },
            Some(Duration::from_secs(2)),
        )?;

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
