//! Turning a recorded cassette back into a `.k7`.
//!
//! A tape recorded from a TO7/70 — by a real machine through a sound card, or
//! by an emulator writing the cassette output to a `.wav` — carries the
//! frequency-modulated signal described in `docs/cassette.md`: each bit a
//! burst of 4.5 kHz (a 0) or 6.3 kHz (a 1), each byte a start bit, eight data
//! bits least significant first, and two stop bits. A `.k7` is the byte
//! stream that signal carries. This module goes from one to the other.
//!
//! # Three steps, and the middle one is the machine's own
//!
//! 1. **Transitions.** The samples are reduced to the instants the signal
//!    crosses from one level to the other. A hysteresis band around zero
//!    keeps noise from counting as a crossing.
//! 2. **Levels.** The crossings are demodulated exactly the way
//!    `to7_core::cassette` demodulates the signal it plays: count the
//!    transitions in a window of 0.001114 × 15/14 s starting at a point, and
//!    call the point high if there are at least 13. A 6.3 kHz window holds
//!    15, a 4.5 kHz one 10 or 11. Reusing the same rule is deliberate — a
//!    tape this decodes is a tape the emulator's reader agrees with.
//! 3. **Bytes.** A falling level is a start bit. Each data bit is read a whole
//!    bit period after the one before, and the byte is kept only if its stop
//!    bit reads high; a frame that fails is dropped and the search resumes
//!    just after the false start.
//!
//! # Where the samples are taken, and why there
//!
//! The demodulation window looks forward and is wider than a bit, so a
//! demodulated edge does not sit where the bit it announces begins, and how
//! far off it is depends on the bits either side. Rather than reason about
//! that, the point at which each bit is read was **measured**: each byte is
//! timed from its falling edge plus [`START_OFFSET`], every data bit is read a
//! whole bit later than the last, and each reading is three readings a
//! twentieth of a bit apart, decided by majority. See [`START_OFFSET`] for the
//! margin, and the test that keeps it.
//!
//! The writer's bits are not exactly 1/900 s. The monitor's routine times
//! them with the MC6846's timer, reloading it for 111 µs (ten half-periods
//! for a 0) or 79 µs (fourteen for a 1): 1 110 µs and 1 106 µs, against
//! 1 111.1 µs. Over the nine bits after a start bit that is at most a
//! fortieth of a bit of drift, and every byte starts the clock again.
//!
//! # Time without floats
//!
//! Positions are kept in units of 1/900 of a sample, so that a bit — 1/900 s
//! — is exactly `rate` units whatever the sample rate, and every other
//! duration is an integer multiple of something exact.

use std::path::Path;

/// The demodulation window: 0.001114 × 15/14 s, in units of 1/900 sample per
/// hertz of sample rate. Multiplied by the rate it gives the window in this
/// module's units.
///
/// 0.001114 × 15/14 × 900 = 15.039 / 14, kept as a fraction.
const WINDOW_NUMERATOR: u64 = 15_039;
const WINDOW_DENOMINATOR: u64 = 14_000;

/// Transitions in a window at or above which the level is high.
const THRESHOLD: usize = 13;

/// How far past a detected falling edge the first sample of a byte is taken,
/// in hundredths of a bit.
///
/// **Measured, not derived.** Decoding every byte value and a whole program
/// from synthetic recordings of the monitor's writer, at 22.05, 44.1 and
/// 48 kHz, succeeds for every offset from 22 to 54 hundredths and fails
/// outside it; this is the middle, sixteen hundredths from either end. A test
/// keeps that margin, so a change that narrows it fails rather than working
/// by luck.
pub const START_OFFSET: u64 = 38;

/// How far apart the three readings of one bit are, in hundredths of a bit.
/// See `Signal::vote`.
pub const VOTE_SPREAD: u64 = 5;

/// How finely the search for a falling edge steps, in hundredths of a bit.
pub const SEARCH_STEP: u64 = 5;

/// What decoding a recording found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    /// Every byte framed correctly, in order.
    pub bytes: Vec<u8>,
    /// Falling edges that turned out not to start a byte: the stop bit read
    /// low. A clean recording has none after its first byte.
    pub framing_errors: usize,
    /// How many transitions the recording holds.
    pub crossings: usize,
}

/// The samples of a recording's first channel, and its sample rate.
///
/// Integer and float files alike; only the sign and a rough size of each
/// sample matter here.
///
/// # Errors
///
/// If the file cannot be opened or is not a WAV file hound can read.
pub fn read(path: &Path) -> Result<(Vec<i32>, u32), Box<dyn std::error::Error>> {
    let mut reader =
        hound::WavReader::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let spec = reader.spec();
    let channels = usize::from(spec.channels.max(1));
    let samples: Vec<i32> = match spec.sample_format {
        hound::SampleFormat::Int => reader
            .samples::<i32>()
            .step_by(channels)
            .collect::<Result<_, _>>()
            .map_err(|e| format!("{}: {e}", path.display()))?,
        // A float sample is scaled to the 16-bit range: the decoder needs a
        // sign and a hysteresis band, not the precision.
        #[allow(clippy::cast_possible_truncation)]
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .step_by(channels)
            .map(|s| s.map(|v| (v * 32_767.0) as i32))
            .collect::<Result<_, _>>()
            .map_err(|e| format!("{}: {e}", path.display()))?,
    };
    Ok((samples, spec.sample_rate))
}

/// The indices of the samples at which the signal changes level.
///
/// The band between an eighth of the peak below zero and an eighth above it
/// changes nothing: a sample has to leave it on the other side to count.
/// That is what keeps a noisy recording from doubling its crossings, and a
/// clean one is unaffected.
#[must_use]
pub fn crossings(samples: &[i32]) -> Vec<u64> {
    let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    let band = i64::from(peak / 8).max(1);
    let mut level: Option<bool> = None;
    let mut out = Vec::new();
    for (i, &s) in samples.iter().enumerate() {
        let s = i64::from(s);
        let now = if s > band {
            Some(true)
        } else if s < -band {
            Some(false)
        } else {
            level
        };
        if let (Some(before), Some(after)) = (level, now) {
            if before != after {
                out.push(i as u64);
            }
        }
        level = now;
    }
    out
}

/// A recording's transitions, and the demodulated level they imply.
struct Signal {
    /// Crossing positions, in 1/900 of a sample.
    crossings: Vec<u64>,
    /// One bit of tape, in the same units: the sample rate.
    bit: u64,
    /// The demodulation window, in the same units.
    window: u64,
}

impl Signal {
    fn new(crossings: &[u64], rate: u32) -> Self {
        let rate = u64::from(rate);
        Self {
            crossings: crossings.iter().map(|c| c * 900).collect(),
            bit: rate,
            window: rate * WINDOW_NUMERATOR / WINDOW_DENOMINATOR,
        }
    }

    /// The demodulated level at `at`: are there enough transitions in the
    /// window that starts there?
    fn level(&self, at: u64) -> bool {
        let from = self.crossings.partition_point(|&c| c < at);
        let to = self.crossings.partition_point(|&c| c < at + self.window);
        to - from >= THRESHOLD
    }

    /// The level at `at`, read three times a twentieth of a bit apart and
    /// decided by majority.
    ///
    /// One reading is enough on a clean recording at 44.1 kHz or more. At
    /// lower rates every transition is only placed to within half a sample,
    /// and a window whose count sits at the threshold can go either way; two
    /// neighbours outvote it.
    fn vote(&self, at: u64) -> bool {
        let spread = self.of_bit(VOTE_SPREAD);
        let votes = [at.saturating_sub(spread), at, at + spread]
            .into_iter()
            .filter(|&p| self.level(p))
            .count();
        votes >= 2
    }

    /// Where the last transition is: nothing after it can hold a byte.
    fn end(&self) -> u64 {
        self.crossings.last().copied().unwrap_or(0)
    }

    /// `hundredths` of a bit, in this signal's units.
    const fn of_bit(&self, hundredths: u64) -> u64 {
        self.bit * hundredths / 100
    }
}

/// Decodes the byte stream a recording carries.
#[must_use]
pub fn decode(samples: &[i32], rate: u32) -> Decoded {
    decode_at(samples, rate, START_OFFSET)
}

/// [`decode`], with the first sample of each byte taken `offset` hundredths
/// of a bit past its falling edge. Separate so that the margin around
/// [`START_OFFSET`] can be measured rather than asserted.
fn decode_at(samples: &[i32], rate: u32, offset: u64) -> Decoded {
    let crossings = crossings(samples);
    let signal = Signal::new(&crossings, rate);
    let step = signal.of_bit(SEARCH_STEP).max(1);
    let end = signal.end();

    let mut bytes = Vec::new();
    let mut framing_errors = 0;
    let mut at = 0;
    while at < end {
        // Idle first — a leader, or the stop bits of the byte before — and
        // then the falling edge of a start bit.
        while at < end && !signal.level(at) {
            at += step;
        }
        while at < end && signal.level(at) {
            at += step;
        }
        if at >= end {
            break;
        }

        let start = at + signal.of_bit(offset);
        if signal.level(start) {
            // A dip too short to be a start bit.
            continue;
        }
        let mut byte = 0u8;
        for bit in 0..8 {
            if signal.vote(start + (bit + 1) * signal.bit) {
                byte |= 1 << bit;
            }
        }
        let stop_bit = start + 9 * signal.bit;
        if stop_bit + signal.window > end {
            // The recording ends here, and its falling level is the signal
            // stopping, not a start bit.
            break;
        }
        if !signal.level(stop_bit) {
            // Not a byte after all: look again just past the false start.
            framing_errors += 1;
            at = start;
            continue;
        }
        bytes.push(byte);
        at = stop_bit;
    }

    Decoded {
        bytes,
        framing_errors,
        crossings: crossings.len(),
    }
}

/// The `.k7` a decoded byte stream holds: everything from the filler run in
/// front of the first block onwards.
///
/// A recording starts before the first block — a leader, the motor coming up
/// to speed, whatever the writer sent first — and none of that is part of the
/// file. The first block is the first `$01 $3C` preceded by at least five
/// `$FF` bytes, which is exactly what BASIC's reader waits for; the file
/// starts at the first of those `$FF`s. `None` if no block is found.
#[must_use]
pub fn k7_bytes(bytes: &[u8]) -> Option<&[u8]> {
    let marker = to7_files::k7::MARKER;
    let filler = to7_files::k7::FILLER;
    (5..bytes.len().saturating_sub(1))
        .find(|&i| bytes[i..i + 2] == marker && bytes[i - 5..i].iter().all(|&b| b == filler))
        .map(|i| {
            let first = bytes[..i]
                .iter()
                .rposition(|&b| b != filler)
                .map_or(0, |p| p + 1);
            &bytes[first..]
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use to7_files::k7::{self, Kind};

    /// A little program on tape, as a `.k7`: ten fillers before each block.
    fn image() -> Vec<u8> {
        let mut file = Vec::new();
        for (kind, data) in [
            (
                Kind::Start,
                k7::start_block_data("HELLO", "BAS", 0x00, 0x00),
            ),
            (Kind::Data, b"10 PRINT 2+3\r".to_vec()),
            (Kind::Data, (0u8..=254).collect()),
            (Kind::End, Vec::new()),
        ] {
            file.extend([k7::FILLER; 10]);
            file.extend(k7::block_bytes(kind, &data));
        }
        file
    }

    /// The samples a writer like the monitor's produces for `bytes`.
    ///
    /// Half-periods of 111 µs for a 0 and 79 µs for a 1 — what the timer
    /// reloads give, not the ideal 1/9 000 and 1/12 600 s — ten and fourteen
    /// of them to the bit, and every transition rounded to the nearest sample,
    /// which is what recording at a fixed rate does to it. `lead` bits of 1
    /// go first, as a leader.
    fn recording(bytes: &[u8], rate: u32, lead: usize, inverted: bool) -> Vec<i32> {
        let mut bits = vec![true; lead];
        for &b in bytes {
            bits.push(false);
            bits.extend((0..8).map(|i| (b >> i) & 1 != 0));
            bits.extend([true, true]);
        }
        // Edges in microseconds, then each one onto the sample grid.
        let mut edges = Vec::new();
        let mut t = 500_u64; // some silence first
        for bit in bits {
            let (half, count) = if bit { (79, 14) } else { (111, 10) };
            for _ in 0..count {
                edges.push(t);
                t += half;
            }
        }
        edges.push(t);
        let to_sample = |us: u64| (us * u64::from(rate) + 500_000) / 1_000_000;
        let total = to_sample(t) as usize + 100;

        let (high, low) = if inverted {
            (-20_000, 20_000)
        } else {
            (20_000, -20_000)
        };
        let mut samples = vec![0; total];
        let mut level = false;
        let mut next = 0;
        for (i, sample) in samples.iter_mut().enumerate() {
            while next < edges.len() && to_sample(edges[next]) as usize <= i {
                level = !level;
                next += 1;
            }
            // Before the first edge and after the last, nothing is driven.
            *sample = if next == 0 || next == edges.len() {
                0
            } else if level {
                high
            } else {
                low
            };
        }
        samples
    }

    #[test]
    fn a_recording_at_44100_hz_decodes_to_the_bytes_that_were_written() {
        let written = image();
        let decoded = decode(&recording(&written, 44_100, 200, false), 44_100);
        assert_eq!(decoded.bytes, written);
        assert_eq!(decoded.framing_errors, 0);
    }

    /// The sample rate is the recording's, not a constant.
    ///
    /// Anything that can hold the 6.3 kHz tone works. 11 025 Hz cannot — its
    /// Nyquist limit is 5.5 kHz, below the tone that carries a 1 — and is not
    /// in the list for that reason.
    #[test]
    fn the_sample_rate_is_the_recordings_own() {
        let written = image();
        for rate in [22_050, 44_100, 48_000, 96_000] {
            let decoded = decode(&recording(&written, rate, 200, false), rate);
            assert_eq!(decoded.bytes, written, "at {rate} Hz");
        }
    }

    /// Only the durations between transitions carry anything, so the polarity
    /// a recording chain happens to have does not matter.
    #[test]
    fn an_inverted_recording_decodes_the_same() {
        let written = image();
        let decoded = decode(&recording(&written, 44_100, 200, true), 44_100);
        assert_eq!(decoded.bytes, written);
    }

    /// Every byte value, back to back: every neighbourhood of bits a byte can
    /// hold, framed.
    #[test]
    fn every_byte_value_survives() {
        let written: Vec<u8> = (0u8..=255).collect();
        let decoded = decode(&recording(&written, 44_100, 50, false), 44_100);
        assert_eq!(decoded.bytes, written);
    }

    /// The margin around [`START_OFFSET`]: a dozen hundredths of a bit either
    /// side of it still decode everything, at the lowest rate that works and
    /// at the two a recorder is likely to use.
    #[test]
    fn the_start_offset_sits_in_the_middle_of_its_margin() {
        let program = image();
        let every: Vec<u8> = (0u8..=255).collect();
        for rate in [22_050, 44_100, 48_000] {
            let first = recording(&program, rate, 200, false);
            let second = recording(&every, rate, 50, false);
            for offset in START_OFFSET - 12..=START_OFFSET + 12 {
                assert_eq!(
                    decode_at(&first, rate, offset).bytes,
                    program,
                    "{rate} Hz, offset {offset}"
                );
                assert_eq!(
                    decode_at(&second, rate, offset).bytes,
                    every,
                    "{rate} Hz, offset {offset}"
                );
            }
        }
    }

    /// Through a real file: 16-bit mono, written by hound and read back by
    /// [`read`]. The container is hound's business; this checks that what
    /// comes out of it is the signal that went in.
    #[test]
    fn a_wav_file_reads_back_as_the_recording_it_holds() {
        let written = image();
        let samples = recording(&written, 44_100, 200, false);
        let path = std::env::temp_dir().join(format!("to7-wav-test-{}.wav", std::process::id()));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).expect("a temporary file");
        for &s in &samples {
            writer.write_sample(s as i16).expect("a sample");
        }
        writer.finalize().expect("the file closes");

        let (read_back, rate) = read(&path).expect("the file reads");
        let _ = std::fs::remove_file(&path);
        assert_eq!(rate, 44_100);
        assert_eq!(read_back, samples);
        assert_eq!(decode(&read_back, rate).bytes, written);
    }

    /// What comes before the first block is not part of the file.
    #[test]
    fn the_file_starts_at_the_filler_before_the_first_block() {
        let file = image();
        let mut stream = vec![0x12, 0x34, 0xFF, 0x56];
        stream.extend(&file);
        assert_eq!(k7_bytes(&stream), Some(file.as_slice()));
        assert_eq!(k7_bytes(&[0xFF; 20]), None, "filler alone is not a block");
    }

    /// And the whole chain: a recording in, a `.k7` out that the parser
    /// accepts, with the program's name in it.
    #[test]
    fn a_recording_becomes_a_k7_the_parser_accepts() {
        let written = image();
        let mut noisy = vec![0x00, 0x42];
        noisy.extend(&written);
        let decoded = decode(&recording(&noisy, 44_100, 300, false), 44_100);
        let file = k7_bytes(&decoded.bytes).expect("a block is in there");
        let parsed = k7::parse(file).expect("a legal image");
        assert_eq!(parsed.programs()[0].name, "HELLO");
        assert_eq!(parsed.blocks.len(), 4);
    }
}
