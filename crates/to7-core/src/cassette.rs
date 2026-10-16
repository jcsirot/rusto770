//! The tape, and the signal the machine hears coming off it.
//!
//! There is no cassette *file* on a real TO7/70. There is a strip of tape
//! carrying an audio-frequency signal, and a monitor routine that measures it
//! in a busy loop. So this module's job is the reverse of a file reader's:
//! **it turns bytes back into a timed signal**, and answers what the pin the
//! ROM watches is holding at a given cycle. Nothing here opens a file, and
//! nothing here knows what a `.k7` block is — that is `to7-files`' business,
//! exactly as it is for the cartridge.
//!
//! # What the machine actually reads, which is not the tape
//!
//! The obvious model — the pin carries the modulated wave, and the ROM counts
//! its zero crossings — is wrong, and MAME says so in a comment above
//! `to7_get_cassette`: "the input is demodulated by the cassette-reader before
//! being sent to the computer: we got 0 when the signal is around 4.5 kHz and
//! 1 when the signal is around 6.3 kHz". The demodulator is **in the tape
//! recorder**, not in the software: two frequency filters and a comparator.
//!
//! So the pin carries a demodulated bit, and the ROM's routine measures how
//! long that bit stays where it is. Two consequences that are easy to get
//! backwards: the pin does not toggle at 6.3 kHz, and the ROM is not decoding
//! frequencies. What it decodes is the *width* of levels this module
//! produces.
//!
//! # The three layers, and where each one comes from
//!
//! **A byte is eleven bits.** One start bit at 0, eight data bits low bit
//! first, two stop bits at 1 — `K7_PUT_BYTE` in MAME's
//! `src/lib/formats/thom_cas.cpp`, and the same framing its
//! `src/mame/thomson/thomson_m.cpp` comment describes.
//!
//! **A bit is a burst.** A 0 is five periods at 4.5 kHz, a 1 is seven periods
//! at 6.3 kHz — `K7_PUT_BIT`, same file. Note what those two numbers do:
//! 5/4500 and 7/6300 are **both exactly 1/900 s**, so every bit occupies the
//! same [`UNITS_PER_BIT`] on the tape whatever its value, and a bit index is
//! a plain division. The `TO7_BIT_LENGTH` of 0.001114 s that appears in both
//! MAME files is *not* that period: it is used to index the speed-hack's bit
//! array and to print a tape's length, and it is 0.3% longer. Taking it for
//! the bit period would make the signal drift against itself.
//!
//! **A bit is read back through a window.** [`Cassette::level`] is
//! `to7_get_cassette` transcribed: take [`WINDOW`] of signal starting at the
//! current position, count the transitions in it, and answer 1 if there are at
//! least [`THRESHOLD`]. The window is `TO7_BIT_LENGTH * 15 / 14`, slightly
//! wider than a bit, and it looks *forward* from the position — which is why
//! the demodulated edge arrives a fraction of a bit before the bit it belongs
//! to actually starts.
//!
//! The numbers that threshold separates: a window of 6.3 kHz signal holds
//! 15 transitions, a window of 4.5 kHz holds 10 or 11, and the cut is at 13.
//! There is no third case to worry about — the margin is two transitions
//! either side.
//!
//! # Everything is an integer, and the unit is 1/63 000 000 s
//!
//! Both half-periods and the CPU's microsecond divide that unit exactly: a
//! 6.3 kHz half-period is 5 000 of them, a 4.5 kHz half-period is 7 000, a bit
//! is 70 000, a CPU cycle is 63, and even the window's `15/14` comes out at
//! 75 195 with nothing left over. So no part of this is a float, no part of it
//! accumulates rounding, and a tape an hour long is as exact as one bit.
//!
//! # Where this departs from MAME, deliberately
//!
//! MAME builds a real waveform at the cassette image's sample rate and then
//! reads 40 samples out of it to count sign changes, so its count carries the
//! artefacts of that resampling. This counts the transitions of the ideal
//! square wave in the window, analytically. On a clean signal — and the signal
//! this module produces is as clean as the one MAME's loader produces — the
//! two agree, because 40 samples across the window is 2.7 samples per
//! half-period and no half-period is missed. What is not reproduced is
//! MAME's behaviour on a *dirty* signal, which is the case it admits itself it
//! does not handle well.
//!
//! # Past the end of the tape there is silence
//!
//! A position beyond the last bit sees no transitions at all, so the pin reads
//! 0 — not the last bit, not a wrap-around. That is what MAME's `get_samples`
//! past the end of the image gives its counter too.
//!
//! # The motor is not optional
//!
//! [`Cassette::advance`] moves the tape only while the motor is on, so a tape
//! inserted long before `LOAD` runs is still at its first bit when the
//! machine finally asks for it. The line that decides is the system PIA's
//! `CA2` and the machine wires it; see [`crate::machine`]. **With the motor
//! off the pin reads 1**, which is MAME's `to7_get_cassette` returning 1 for
//! `CASSETTE_MOTOR_DISABLED` — a stopped tape is not silence.

use core::fmt;

/// The unit of time everything here counts in: 1/63 000 000 s.
///
/// Chosen so that both half-periods, the bit, the CPU cycle and the
/// demodulation window are whole numbers of it. See the module docs.
pub const UNITS_PER_SECOND: u64 = 63_000_000;

/// One CPU cycle, at the 1 MHz `thomson.cpp` clocks the `to770`'s `MC6809E`
/// at.
pub const UNITS_PER_CYCLE: u64 = UNITS_PER_SECOND / 1_000_000;

/// One bit of tape: 1/900 s, which is what both bursts last.
pub const UNITS_PER_BIT: u64 = UNITS_PER_SECOND / 900;

/// Half a period of the 6.3 kHz burst that carries a 1.
const HALF_PERIOD_ONE: u64 = UNITS_PER_SECOND / 12_600;

/// Half a period of the 4.5 kHz burst that carries a 0.
const HALF_PERIOD_ZERO: u64 = UNITS_PER_SECOND / 9_000;

/// Seven periods, from `K7_PUT_BIT`.
const HALF_PERIODS_ONE: u64 = 14;

/// Five periods, from the same macro.
const HALF_PERIODS_ZERO: u64 = 10;

/// Where a half-period stops carrying a 1 and starts carrying a 0: halfway
/// between the two, 95.2 µs.
///
/// Measured on BASIC's own `SAVE`, sampled at instruction boundaries: the
/// short half-periods come out between 72 and 85 CPU cycles and the long ones
/// between 106 and 113, so the cut sits ten cycles clear of either group. The
/// spread is this emulator's sampling, not the ROM's — it reloads the timer
/// with 79 and 111 and nothing else.
const HALF_PERIOD_MID: u64 = u64::midpoint(HALF_PERIOD_ONE, HALF_PERIOD_ZERO);

/// How long `CTO` may stand still before the burst under the head is taken to
/// be finished: two bits.
///
/// The monitor puts the timer back as it found it between blocks, so the pin
/// stops moving for about a second — 1 069 243 cycles on the recording this
/// was measured on. Without this rule that second would decode as nine
/// hundred bits nobody wrote.
const SILENCE: u64 = 2 * UNITS_PER_BIT;

/// How much signal the demodulator looks at: `TO7_BIT_LENGTH * 15 / 14`.
///
/// `to7_get_cassette` asks for exactly that much and gets 40 samples of it.
/// In this module's unit it is a whole number, and it is a little wider than
/// [`UNITS_PER_BIT`] — the window always overlaps the following bit.
pub const WINDOW: u64 = 1114 * 15 * (UNITS_PER_SECOND / 1_000_000) / 14;

/// Transitions in a [`WINDOW`] at or above which the demodulator answers 1.
///
/// `k = ( chg >= 13 ) ? 1 : 0`.
pub const THRESHOLD: u32 = 13;

/// How many bits a byte occupies: a start bit, eight data bits, two stop bits.
pub const BITS_PER_BYTE: usize = 11;

/// The bits on a tape, in the order the head passes over them.
///
/// Built rather than parsed: a caller pushes the bytes it wants recorded and
/// the synchronisation runs between them, and this applies the framing. What
/// decides where those runs go is the file's block structure, which lives in
/// `to7-files` — this type is the seam between the two, the way
/// [`crate::Cartridge`] is for a `.m7`.
///
/// A save state carries it packed eight bits to a byte, low bit first, after a
/// count of bits — rather than one `bool` per bit, which is what a derive
/// would have written: the
/// tape is by far the largest thing a snapshot can hold, and a format is not
/// guaranteed to spend one bit on a `bool`.
#[derive(Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(try_from = "Packed")]
pub struct Tape {
    bits: Vec<bool>,
}

/// A [`Tape`] as it is serialized: how many bits, then the bits packed low bit
/// first, bit `i` being bit `i % 8` of byte `i / 8`.
///
/// The count is needed because the last byte is usually not full. Written for
/// serde's data model and nothing narrower, so it says nothing about a file's
/// layout — that is still `to7-files`' business.
#[derive(serde::Serialize, serde::Deserialize)]
struct Packed {
    bits: u64,
    bytes: Vec<u8>,
}

impl From<&Tape> for Packed {
    fn from(tape: &Tape) -> Self {
        let mut bytes = vec![0u8; tape.bits.len().div_ceil(8)];
        for (index, &bit) in tape.bits.iter().enumerate() {
            if bit {
                bytes[index / 8] |= 1 << (index % 8);
            }
        }
        Self {
            bits: tape.bits.len() as u64,
            bytes,
        }
    }
}

impl TryFrom<Packed> for Tape {
    type Error = &'static str;

    /// Unpacks, refusing a count that the bytes cannot hold or that leaves a
    /// whole byte unused: either one is a damaged tape, not a short one.
    fn try_from(packed: Packed) -> Result<Self, Self::Error> {
        let bits = usize::try_from(packed.bits).map_err(|_| "a tape too long to hold")?;
        if bits.div_ceil(8) != packed.bytes.len() {
            return Err("a tape whose bit count does not match its bytes");
        }
        Ok(Self {
            bits: (0..bits)
                .map(|index| (packed.bytes[index / 8] >> (index % 8)) & 1 != 0)
                .collect(),
        })
    }
}

impl serde::Serialize for Tape {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Packed::from(self).serialize(serializer)
    }
}

impl fmt::Debug for Tape {
    /// The bits themselves are not worth printing — there are a million of
    /// them on a real tape — so this reports the two numbers that identify
    /// one.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tape")
            .field("bits", &self.bits.len())
            .field("cycles", &self.duration_cycles())
            .finish()
    }
}

impl Tape {
    /// A tape with nothing on it.
    #[must_use]
    pub const fn new() -> Self {
        Self { bits: Vec::new() }
    }

    /// A run of `bits` ones, which is what a synchronisation gap is.
    ///
    /// MAME's `K7_FILL_1`, and the comment above it says what it is for: the
    /// motor is cut off and started again between files, and a long run of 1
    /// bits is what lets the ROM find the rhythm again afterwards.
    pub fn push_sync(&mut self, bits: usize) {
        self.bits.resize(self.bits.len() + bits, true);
    }

    /// One byte, framed: a 0 start bit, eight data bits low bit first, two 1
    /// stop bits.
    pub fn push_byte(&mut self, byte: u8) {
        self.bits.push(false);
        for bit in 0..8 {
            self.bits.push((byte >> bit) & 1 != 0);
        }
        self.bits.push(true);
        self.bits.push(true);
    }

    /// A run of bytes, each framed by [`Tape::push_byte`].
    pub fn push_bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.push_byte(byte);
        }
    }

    /// Records `bit` at `index`, over whatever was there.
    ///
    /// A recording head passes over the tape it is on: what it writes replaces
    /// what was under it, and what is further along is left alone — which is
    /// why this writes in place rather than truncating. `index` is the
    /// recorder's cursor and moves one bit at a time, so it is either inside
    /// the tape or exactly at its end; anything else is a cursor that has
    /// skipped, and there is no sensible bit to put in the hole.
    pub fn write_bit(&mut self, index: usize, bit: bool) {
        assert!(
            index <= self.bits.len(),
            "the recording cursor skipped a bit"
        );
        if index == self.bits.len() {
            self.bits.push(bit);
        } else {
            self.bits[index] = bit;
        }
    }

    /// The bit under the head at `index`, or `None` past the end of the tape.
    #[must_use]
    pub fn bit(&self, index: usize) -> Option<bool> {
        self.bits.get(index).copied()
    }

    /// How many bits are on the tape.
    #[must_use]
    pub fn bits(&self) -> usize {
        self.bits.len()
    }

    /// Whether nothing has been recorded on it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bits.is_empty()
    }

    /// How long the tape lasts, in CPU cycles.
    #[must_use]
    pub fn duration_cycles(&self) -> u64 {
        self.bits.len() as u64 * UNITS_PER_BIT / UNITS_PER_CYCLE
    }

    /// Where the tape runs out, in this module's unit.
    fn end(&self) -> u64 {
        self.bits.len() as u64 * UNITS_PER_BIT
    }
}

/// The burst of one frequency being decoded: what its bits are, and how long
/// it has run for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Burst {
    bit: bool,
    units: u64,
}

/// The recording head: where it writes, what it last saw, and what it has
/// made of it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Recorder {
    /// Where the next decoded bit goes. It only ever moves forward.
    cursor: usize,
    /// What `CTO` was at the last look.
    level: bool,
    /// How long it has held that level. `None` while no edge has been seen
    /// yet: the interval before the first edge started at an arbitrary
    /// moment and measures nothing.
    held: Option<u64>,
    /// The burst being accumulated, `None` between bursts.
    burst: Option<Burst>,
}

impl Recorder {
    /// A head about to record at bit `cursor`.
    const fn at(cursor: usize) -> Self {
        Self {
            cursor,
            level: false,
            held: None,
            burst: None,
        }
    }

    /// Writes the burst under the head onto `tape`.
    ///
    /// A burst carries as many bits as it holds bit-lengths, to the nearest:
    /// the monitor's own bit is 1 106 or 1 110 µs against the nominal
    /// 1 111.1, and inside framed data a run of equal bits is eleven long at
    /// the most, since a start bit breaks it — far too short for the
    /// difference to reach half a bit. The one long burst is the leader
    /// before a block, where the reader wants a tone and not a count, and a
    /// bit either way changes nothing there.
    ///
    /// A burst too short to be a bit rounds to none and is dropped, which is
    /// what becomes of the stray edge as the output is switched on.
    fn flush(&mut self, tape: &mut Tape) {
        let Some(burst) = self.burst.take() else {
            return;
        };
        // Rounding to the nearest, in integers: an integer division
        // truncates, so adding half the divisor first turns that truncation
        // into a rounding. A float would be the one thing in this module that
        // drifts.
        let bits = (burst.units + UNITS_PER_BIT / 2) / UNITS_PER_BIT;
        for _ in 0..bits {
            tape.write_bit(self.cursor, burst.bit);
            self.cursor += 1;
        }
    }

    /// Takes in what `CTO` is doing, `cycles` of it at a time.
    ///
    /// The level is sampled at instruction boundaries, which is also where
    /// the timer moves it: nothing is lost to the sampling that the model
    /// ever held. What this watches for is the *interval* between two edges
    /// and not their direction — a rising edge and a falling one delimit the
    /// same half-period, and which is which says nothing about the bit.
    fn observe(&mut self, tape: &mut Tape, cycles: u32, cto: bool) {
        if let Some(held) = &mut self.held {
            *held += cycles as u64 * UNITS_PER_CYCLE;
        }
        if cto != self.level {
            self.level = cto;
            // An edge with no clock running only starts it: whatever came
            // before it began at an arbitrary moment and measures nothing.
            if let Some(half) = self.held.take() {
                self.take_half_period(tape, half);
            }
            self.held = Some(0);
        } else if self.held.is_some_and(|held| held >= SILENCE) {
            // Two bits of stillness: the monitor has put the timer back as it
            // found it, which is what it does between blocks. The burst is
            // over, and the silence itself carries nothing to record.
            self.flush(tape);
            self.held = None;
        }
    }

    /// Adds one half-period to the burst under the head, ending the burst
    /// before it when this one carries the other bit.
    fn take_half_period(&mut self, tape: &mut Tape, half: u64) {
        let bit = half < HALF_PERIOD_MID;
        if self.burst.is_some_and(|burst| burst.bit != bit) {
            self.flush(tape);
        }
        self.burst.get_or_insert(Burst { bit, units: 0 }).units += half;
    }
}

/// A tape in the machine, with a motor and a head over it.
///
/// The head only moves while the motor is on: see [`Cassette::advance`].
///
/// All three fields go into a save state, the head's position included: a
/// snapshot taken mid-`LOAD` resumes mid-`LOAD`, not at the tape's start.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Cassette {
    tape: Tape,
    /// Where the head is, in [`UNITS_PER_SECOND`]ths of a second from the
    /// start of the tape.
    position: u64,
    motor: bool,
    /// The recording head, when one is down. See [`Cassette::set_recording`].
    record: Option<Recorder>,
}

impl Cassette {
    /// Puts `tape` in, rewound, motor off.
    #[must_use]
    pub const fn new(tape: Tape) -> Self {
        Self {
            tape,
            position: 0,
            motor: false,
            record: None,
        }
    }

    /// The tape, to look at.
    #[must_use]
    pub const fn tape(&self) -> &Tape {
        &self.tape
    }

    /// Whether the motor is running.
    #[must_use]
    pub const fn motor(&self) -> bool {
        self.motor
    }

    /// Starts or stops the motor.
    ///
    /// The machine calls this from the system PIA's `CA2`, which is
    /// `to7_set_cassette_motor` on the other side — **and that handler takes
    /// its argument the other way round**, `state ? DISABLED : ENABLED`. The
    /// inversion is the machine's to apply, not this type's: here `true` is a
    /// turning tape.
    pub const fn set_motor(&mut self, on: bool) {
        self.motor = on;
    }

    /// Where the head is, in CPU cycles from the start of the tape.
    #[must_use]
    pub const fn position_cycles(&self) -> u64 {
        self.position / UNITS_PER_CYCLE
    }

    /// Moves the head on by `cycles` — or by nothing, if the motor is off —
    /// and gives the recording head, if one is down, what `CTO` did meanwhile.
    ///
    /// **While recording, the head's position is the recorder's cursor rather
    /// than elapsed time.** A tape holds bits and has nowhere to hold the
    /// silence between two blocks, so a silence is not recorded and the head
    /// does not move over it. A tape recorded here is therefore shorter than
    /// the recording took — and it plays back exactly what was written, which
    /// is what a tape is for. That is a deliberate departure from a real deck.
    pub fn advance(&mut self, cycles: u32, cto: bool) {
        if !self.motor {
            return;
        }
        if let Some(recorder) = &mut self.record {
            recorder.observe(&mut self.tape, cycles, cto);
            self.position = recorder.cursor as u64 * UNITS_PER_BIT;
        } else {
            self.position += cycles as u64 * UNITS_PER_CYCLE;
        }
    }

    /// Winds the tape back to its start.
    ///
    /// The deck's own button, and the only way to hear again what a `SAVE`
    /// has just written: after one, the head is past the end of what it
    /// wrote.
    ///
    /// A recording head that is down stays down, and starts again from the
    /// beginning. The burst under it is written out first, so nothing already
    /// recorded is lost — and its cursor follows the head, because a cursor
    /// *is* where the head is about to write.
    pub fn rewind(&mut self) {
        self.position = 0;
        if self.is_recording() {
            self.set_recording(false);
            self.set_recording(true);
        }
    }

    /// What the reader's comparator is driving onto the pin.
    ///
    /// With the motor off it is 1 whatever is on the tape, which is what
    /// `to7_get_cassette` answers for a disabled motor. With the motor on it
    /// is [`Cassette::level_at`] of the current position.
    #[must_use]
    pub fn level(&self) -> bool {
        !self.motor || self.level_at(self.position)
    }

    /// The demodulated level of the signal starting at `position`.
    ///
    /// Public because the round-trip test decodes a whole tape with it without
    /// running the machine, which is what makes the encoder checkable on its
    /// own.
    #[must_use]
    pub fn level_at(&self, position: u64) -> bool {
        self.transitions(position) >= THRESHOLD
    }

    /// How many transitions of the square wave fall in the window at
    /// `position`.
    ///
    /// The window can straddle at most two bit boundaries, so this visits at
    /// most three bits and counts each one's half-period boundaries directly.
    /// Written as the loop it is rather than as arithmetic on ranges: the
    /// count is the thing being checked against MAME's, and it should be
    /// readable as such.
    fn transitions(&self, position: u64) -> u32 {
        let end = position + WINDOW;
        if position >= self.tape.end() {
            return 0;
        }
        let mut count = 0;
        let mut index = (position / UNITS_PER_BIT) as usize;
        while (index as u64) * UNITS_PER_BIT < end {
            let Some(bit) = self.tape.bit(index) else {
                break;
            };
            let (half, halves) = if bit {
                (HALF_PERIOD_ONE, HALF_PERIODS_ONE)
            } else {
                (HALF_PERIOD_ZERO, HALF_PERIODS_ZERO)
            };
            let start = index as u64 * UNITS_PER_BIT;
            for k in 0..halves {
                let edge = start + k * half;
                if edge >= position && edge < end {
                    count += 1;
                }
            }
            index += 1;
        }
        count
    }

    /// Puts the recording head down, or lifts it.
    ///
    /// Recording starts at the bit the head is over, so it overwrites from
    /// there and leaves what is further along the tape alone. Lifting the
    /// head writes out the burst in progress — the last bits of a file are in
    /// it, and dropping them would truncate every recording by a byte or two.
    pub fn set_recording(&mut self, on: bool) {
        if on == self.record.is_some() {
            return;
        }
        if on {
            self.record = Some(Recorder::at((self.position / UNITS_PER_BIT) as usize));
        } else if let Some(mut recorder) = self.record.take() {
            recorder.flush(&mut self.tape);
        }
    }

    /// Whether the recording head is down.
    #[must_use]
    pub const fn is_recording(&self) -> bool {
        self.record.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The square wave a writer drives on `CTO` for `tape`, at `position`.
    ///
    /// The inverse of what `Cassette::transitions` counts: each bit is a
    /// burst of half-periods of its own frequency, starting low, so the level
    /// is simply which half-period `position` falls in. Past the end of the
    /// tape there is nothing to drive and the pin sits low.
    fn wave_at(tape: &Tape, position: u64) -> bool {
        let Some(bit) = tape.bit((position / UNITS_PER_BIT) as usize) else {
            return false;
        };
        let half = if bit {
            HALF_PERIOD_ONE
        } else {
            HALF_PERIOD_ZERO
        };
        (position % UNITS_PER_BIT / half) % 2 == 1
    }

    /// The two bursts, as `K7_PUT_BIT` writes them: five periods at 4.5 kHz
    /// for a 0, seven at 6.3 kHz for a 1 — and both exactly 1/900 s long,
    /// which is the fact the rest of the module rests on.
    #[test]
    fn a_bit_is_the_same_length_whichever_burst_carries_it() {
        assert_eq!(UNITS_PER_SECOND / (2 * HALF_PERIOD_ONE), 6_300);
        assert_eq!(UNITS_PER_SECOND / (2 * HALF_PERIOD_ZERO), 4_500);
        assert_eq!(HALF_PERIODS_ONE * HALF_PERIOD_ONE, UNITS_PER_BIT);
        assert_eq!(HALF_PERIODS_ZERO * HALF_PERIOD_ZERO, UNITS_PER_BIT);
        // And a bit is *not* a whole number of CPU cycles — 1111.1 of them —
        // which is exactly why the position is kept in these units and not in
        // cycles. Nine bits are 10 000 cycles on the nose.
        assert_ne!(UNITS_PER_BIT % UNITS_PER_CYCLE, 0);
        assert_eq!(9 * UNITS_PER_BIT % UNITS_PER_CYCLE, 0);
    }

    /// `TO7_BIT_LENGTH * 15 / 14`, and it divides exactly into this module's
    /// unit — which is the only reason the whole thing can be integers.
    #[test]
    fn the_window_is_mames_and_is_a_whole_number_of_units() {
        const _: () = assert!(WINDOW > UNITS_PER_BIT, "the window overlaps the next bit");
        assert_eq!(WINDOW, 75_195);
        // 0.001114 * 15 / 14 seconds, to the nanosecond.
        assert_eq!(WINDOW * 1_000_000_000 / UNITS_PER_SECOND, 1_193_571);
    }

    /// The framing: a 0 start bit, eight data bits low bit first, two 1 stop
    /// bits.
    #[test]
    fn a_byte_is_eleven_bits_low_bit_first_between_a_start_and_two_stops() {
        let mut tape = Tape::new();
        tape.push_byte(0b1001_0110);
        let bits: Vec<bool> = (0..tape.bits()).map(|i| tape.bit(i).unwrap()).collect();
        assert_eq!(bits.len(), BITS_PER_BYTE);
        assert_eq!(
            bits,
            vec![
                false, // start
                false, true, true, false, true, false, false, true, // $96, low bit first
                true, true, // two stops
            ]
        );
    }

    /// Packing puts bit `i` at bit `i % 8` of byte `i / 8`, written out for one
    /// tape rather than recomputed: nine bits, the first and the ninth set.
    #[test]
    fn a_packed_tape_puts_each_bit_at_its_index_low_bit_first() {
        let mut tape = Tape::new();
        tape.bits = vec![true, false, false, false, false, false, false, false, true];
        let packed = Packed::from(&tape);
        assert_eq!(packed.bits, 9);
        assert_eq!(packed.bytes, vec![0x01, 0x01]);
    }

    /// Every length from empty to past two bytes, so a partial last byte and an
    /// exactly full one are both crossed.
    #[test]
    fn a_tape_unpacks_to_the_bits_it_was_packed_from() {
        for len in 0..=17 {
            let mut tape = Tape::new();
            // Not periodic in eight, so a bit landing in the wrong slot of its
            // byte would not land on an equal one.
            tape.bits = (0..len).map(|i| (i * i + 1) % 3 == 0).collect();
            assert_eq!(Tape::try_from(Packed::from(&tape)), Ok(tape), "{len} bits");
        }
    }

    /// A count the bytes cannot hold, and one that leaves a byte unused, are
    /// both damage.
    #[test]
    fn a_packed_tape_whose_count_disagrees_with_its_bytes_is_refused() {
        let short = Packed {
            bits: 9,
            bytes: vec![0xFF],
        };
        assert!(Tape::try_from(short).is_err());
        let long = Packed {
            bits: 8,
            bytes: vec![0xFF, 0x00],
        };
        assert!(Tape::try_from(long).is_err());
    }

    /// A synchronisation gap is nothing but 1 bits.
    #[test]
    fn a_sync_run_is_ones() {
        let mut tape = Tape::new();
        tape.push_sync(1000);
        assert_eq!(tape.bits(), 1000);
        assert!((0..1000).all(|i| tape.bit(i) == Some(true)));
    }

    /// A tape carrying all 256 bytes, which is every bit with every
    /// neighbour: each byte's framing puts a known 0 and two known 1s around
    /// its eight data bits, and the 256 values cover every run of ones and
    /// zeroes a byte can hold.
    fn every_neighbourhood() -> Tape {
        let mut tape = Tape::new();
        for byte in 0u8..=255 {
            tape.push_byte(byte);
        }
        tape
    }

    /// The heart of it: read at a bit's own boundary, the demodulator gives
    /// that bit back — for all 256 bytes and every bit of their framing.
    ///
    /// This is the round trip the milestone asks for, and it runs on pure
    /// timed signal: no machine, no ROM, no file.
    #[test]
    fn every_bit_is_recovered_at_its_own_boundary() {
        let tape = every_neighbourhood();
        let cassette = Cassette::new(tape.clone());
        for index in 0..tape.bits() {
            let position = index as u64 * UNITS_PER_BIT;
            assert_eq!(
                cassette.level_at(position),
                tape.bit(index).unwrap(),
                "bit {index}, {} transitions",
                cassette.transitions(position)
            );
        }
    }

    /// The margin around that boundary, measured rather than assumed.
    ///
    /// The window looks forward, so a level appears *before* the bit it
    /// belongs to and is gone before the bit ends. This pins the phases at
    /// which a reader still gets the right answer, in hundredths of a bit —
    /// and it is what says a mid-bit sample is not safe, which is the trap a
    /// UART-shaped reader would fall into.
    #[test]
    fn the_recovery_margin_around_a_boundary_is_a_fifth_of_a_bit() {
        let tape = every_neighbourhood();
        let cassette = Cassette::new(tape.clone());
        let step = UNITS_PER_BIT / 100;
        for index in 1..tape.bits() - 1 {
            let bit = tape.bit(index).unwrap();
            let start = index as u64 * UNITS_PER_BIT;
            for offset in 0..=10 {
                let position = start + offset * step;
                assert_eq!(
                    cassette.level_at(position),
                    bit,
                    "bit {index} at {offset}/100 of a bit past its start",
                );
            }
        }
    }

    /// Past the last bit the reader hears nothing, and nothing demodulates to
    /// 0. It does not repeat the last bit and it does not wrap.
    #[test]
    fn the_end_of_the_tape_is_silence() {
        let mut tape = Tape::new();
        tape.push_sync(20);
        let mut cassette = Cassette::new(tape.clone());
        cassette.set_motor(true);
        assert!(cassette.level_at(0), "the sync run reads 1");
        assert!(
            !cassette.level_at(tape.end()),
            "one bit past the end reads 0"
        );
        assert_eq!(cassette.transitions(tape.end() + UNITS_PER_BIT), 0);
    }

    /// The motor gates both the head and the pin: a stopped tape does not
    /// move, and it reads 1 rather than whatever is under the head.
    #[test]
    fn a_stopped_motor_holds_the_tape_still_and_the_pin_high() {
        let mut tape = Tape::new();
        tape.push_bytes(&[0x00, 0x00]);
        let mut cassette = Cassette::new(tape);

        assert!(!cassette.motor());
        // `false` is what `CTO` reads when nothing is driving it, which is
        // the case outside a `SAVE`: these two tests play, they do not record.
        cassette.advance(1_000_000, false);
        assert_eq!(cassette.position_cycles(), 0, "the head has not moved");
        assert!(cassette.level(), "and the pin reads 1, not the tape's 0");

        cassette.set_motor(true);
        assert!(
            !cassette.level(),
            "started, the head is on the first byte's start bit"
        );
    }

    /// With the motor on the head moves by exactly the cycles it was told
    /// about, and a bit takes the 1/900 s it should.
    #[test]
    fn the_head_advances_by_the_cycles_the_motor_saw() {
        let mut tape = Tape::new();
        tape.push_sync(10);
        let mut cassette = Cassette::new(tape);
        cassette.set_motor(true);

        cassette.advance(1_000, false);
        assert_eq!(cassette.position_cycles(), 1_000);
        cassette.advance(111, false);
        assert_eq!(cassette.position_cycles(), 1_111);
        // 1/900 s at 1 MHz is 1111.1 cycles: after nine bits the fraction has
        // not been lost, which a per-bit cycle count would have lost nine
        // times over.
        assert_eq!(9 * UNITS_PER_BIT / UNITS_PER_CYCLE, 10_000);
    }

    /// A reader with no clock of its own: find the start bit's falling edge,
    /// then take each of the eight data bits a bit apart from it.
    ///
    /// It samples a tenth of a bit *after* each boundary, which is inside the
    /// margin the test above measures. Written the way a naive demodulator
    /// would be, because the point is that a naive one works.
    fn read_bytes(cassette: &Cassette, from: u64, count: usize) -> Vec<u8> {
        let step = UNITS_PER_BIT / 100;
        let mut position = from;
        let mut bytes = Vec::new();
        while bytes.len() < count {
            // Wait for the tape to be idle, then for the start bit's edge.
            while !cassette.level_at(position) {
                position += step;
            }
            while cassette.level_at(position) {
                position += step;
            }
            // The edge leads the bit it belongs to; a tenth of a bit past it
            // is inside the start bit either way.
            let start = position + UNITS_PER_BIT / 10;
            let mut byte = 0u8;
            for bit in 0..8 {
                if cassette.level_at(start + (bit + 1) * UNITS_PER_BIT) {
                    byte |= 1 << bit;
                }
            }
            bytes.push(byte);
            position = start + 9 * UNITS_PER_BIT;
        }
        bytes
    }

    /// The round trip that matters: bytes in, timed signal, bytes back out —
    /// through a reader that knows nothing but the signal.
    #[test]
    fn a_stream_of_bytes_survives_the_trip_through_the_signal() {
        let written: Vec<u8> = (0u8..=255).collect();
        let mut tape = Tape::new();
        tape.push_sync(64);
        tape.push_bytes(&written);
        let cassette = Cassette::new(tape);

        assert_eq!(read_bytes(&cassette, 0, written.len()), written);
    }

    /// The same, starting the reader in the middle of the synchronisation run
    /// rather than at the start of the tape — which is what a motor started
    /// late does.
    #[test]
    fn a_reader_that_joins_late_still_finds_the_first_byte() {
        let written = [0x01, 0x3C, 0x00, 0x42, 0xFF];
        let mut tape = Tape::new();
        tape.push_sync(64);
        tape.push_bytes(&written);
        let cassette = Cassette::new(tape);

        let joined = 40 * UNITS_PER_BIT;
        assert_eq!(read_bytes(&cassette, joined, written.len()), written);
    }

    /// A recording head replaces what it passes over and leaves the rest.
    #[test]
    fn writing_a_bit_overwrites_in_place_and_extends_at_the_end() {
        let mut tape = Tape::new();
        tape.push_sync(4); // four 1 bits
        tape.write_bit(1, false); // inside
        tape.write_bit(4, false); // exactly at the end
        assert_eq!(tape.bits(), 5, "writing past the end lengthens the tape");
        let bits: Vec<bool> = (0..5).map(|i| tape.bit(i).expect("in range")).collect();
        assert_eq!(bits, [true, false, true, true, false]);
    }

    /// Records `source` onto the cassette's `CTO` input, a cycle at a time.
    fn record(cassette: &mut Cassette, source: &Tape) {
        let mut position = 0;
        while position < source.bits() as u64 * UNITS_PER_BIT {
            cassette.advance(1, wave_at(source, position));
            position += UNITS_PER_CYCLE;
        }
    }

    /// A tape played onto `CTO` a cycle at a time records back as itself.
    ///
    /// Nothing of the machine is involved: this is the encoder against the
    /// decoder, over a leader, every shape of framed byte, and a trailing
    /// run. What it cannot prove is that the **monitor's** writer produces
    /// this wave — that needs the ROM, and it is `to7-tools`' business.
    #[test]
    fn a_wave_played_onto_cto_records_back_bit_for_bit() {
        let mut source = Tape::new();
        source.push_sync(20);
        source.push_bytes(&[0x00, 0xFF, 0x3C, 0x5A]);
        source.push_sync(5);

        let mut cassette = Cassette::new(Tape::new());
        cassette.set_motor(true);
        cassette.set_recording(true);
        record(&mut cassette, &source);
        cassette.set_recording(false);

        let recorded = cassette.tape();
        assert_eq!(
            recorded.bits(),
            source.bits(),
            "the tape is the wrong length"
        );
        for index in 0..source.bits() {
            assert_eq!(recorded.bit(index), source.bit(index), "bit {index}");
        }
    }

    /// Rewinding puts the head back and takes the recording cursor with it:
    /// what is written next lands at the start of the tape, over what was
    /// there.
    #[test]
    fn rewinding_takes_the_recording_cursor_back_with_the_head() {
        let mut source = Tape::new();
        source.push_bytes(&[0x5A]);

        let mut cassette = Cassette::new(Tape::new());
        cassette.set_motor(true);
        cassette.set_recording(true);
        record(&mut cassette, &source);
        cassette.rewind();
        assert_eq!(cassette.position_cycles(), 0, "the head is at the start");

        record(&mut cassette, &source);
        cassette.set_recording(false);
        assert_eq!(
            cassette.tape().bits(),
            source.bits(),
            "the second pass wrote over the first rather than after it"
        );
    }
}
