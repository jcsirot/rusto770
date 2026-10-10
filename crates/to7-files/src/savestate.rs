//! Save states on disk: a fixed header, then a [`Snapshot`] as `postcard`
//! encodes it.
//!
//! `to7-core` decides what a snapshot holds and derives `Serialize` on it; it
//! has no opinion about bytes. This module is the opinion.
//!
//! The whole format — the header, every field of the payload in order, each
//! refusal, the slots — is written out in `docs/savestate.md`, and a test here
//! reads a save state by that document's tables to keep the two in step.
//!
//! # The layout
//!
//! | offset | size | what |
//! |---|---|---|
//! | 0 | 8 | [`MAGIC`], `TO770SAV` |
//! | 8 | 2 | [`VERSION`], little-endian |
//! | 10 | 8 | the payload's length in bytes, little-endian |
//! | 18 | 8 | FNV-1a of the payload, little-endian |
//! | 26 | … | the payload |
//!
//! Every field is there to refuse something, and each refusal is its own
//! [`SaveStateError`]:
//!
//! - **The magic** turns away a file that is not a save state at all — a
//!   `.k7`, a PNG, a `.sav` from another program.
//! - **The version comes straight after it**, before anything whose layout a
//!   later version might change, so a file from a future version is always
//!   recognised as one rather than misread as damage.
//! - **The length** tells a truncated file from a corrupted one. Without it
//!   both would be a checksum mismatch.
//! - **The checksum** is what catches damage `postcard` cannot: a flipped
//!   byte of RAM decodes perfectly well, as a different machine. It is the
//!   same FNV-1a `to7-core` fingerprints ROMs with, not a second hash.
//!
//! # The payload, and when [`VERSION`] must move
//!
//! A pair: the name of the tape in the reader, if the frontend had one to give
//! — a snapshot holds the tape's bits and nothing about what it is called —
//! and the [`Snapshot`].
//!
//! `postcard` is **not self-describing**: a field added to any state type in
//! `to7-core` changes the payload's layout without changing anything that
//! would fail to decode cleanly. So the layout is pinned by a test that hashes
//! the encoding of a known snapshot, and when that test fails the fix is to
//! bump [`VERSION`] — an old file must then be refused as
//! [`SaveStateError::UnknownVersion`] rather than misread — and only then
//! update the hash.
//!
//! # `.sav`, not `.rst`
//!
//! `.rst` is reStructuredText to every editor and to GitHub, which would
//! render a save state as a broken document. `.sav` promises nothing beyond
//! "saved data", which is exactly right; nothing Thomson claims it.
//!
//! # Slots
//!
//! A slot is a number from 1 to 9 and a file in a directory the caller
//! chooses. The file is named after the **configuration** — the cartridge and
//! a short form of [`Fingerprint::id`] — so that a save state taken with one
//! ROM and cartridge is never offered as a slot of another. `System::restore`
//! would refuse it anyway; the name is what lets a frontend not offer it in
//! the first place. The cassette is not part of the name: it goes in and out
//! during a session and is carried inside the save state.

use std::fmt;
use std::path::{Path, PathBuf};

use to7_core::snapshot::Fnv1a;
use to7_core::{Fingerprint, Snapshot};

/// The extension a save state is written with.
pub const EXTENSION: &str = "sav";

/// The first eight bytes of every save state.
pub const MAGIC: [u8; 8] = *b"TO770SAV";

/// The layout this module writes, and the only one it reads.
pub const VERSION: u16 = 3;

/// Magic, version, length and checksum.
const HEADER_LEN: usize = 26;

/// Where the version ends and the length begins.
const VERSION_END: usize = 10;

/// What a save file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveState {
    /// What the frontend called the tape in the reader, if anything. Only a
    /// label: the tape itself is in the snapshot.
    pub tape_label: Option<String>,
    /// The machine.
    pub snapshot: Snapshot,
}

/// Why bytes were not a save state this can load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveStateError {
    /// The file does not start with [`MAGIC`].
    NotASaveState,
    /// Written by a later version of this format.
    FutureVersion {
        /// The version the file says it is.
        found: u16,
    },
    /// A version this format never had, or has stopped reading.
    UnknownVersion {
        /// The version the file says it is.
        found: u16,
    },
    /// The file ends before the header or the payload does.
    Truncated,
    /// There are bytes after the end of the payload.
    TrailingBytes,
    /// The payload does not match its checksum.
    Corrupted,
    /// The checksum matches, and the payload still does not decode as a
    /// snapshot — a file written wrongly rather than damaged afterwards.
    Malformed {
        /// What the decoder said.
        reason: String,
    },
}

impl fmt::Display for SaveStateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotASaveState => write!(f, "not a rusto770 save state"),
            Self::FutureVersion { found } => write!(
                f,
                "a save state from a newer version of rusto770 (format {found}; this one reads format {VERSION})"
            ),
            Self::UnknownVersion { found } => write!(
                f,
                "a save state in format {found}, which this version cannot read (it reads format {VERSION})"
            ),
            Self::Truncated => write!(f, "the save state is truncated"),
            Self::TrailingBytes => write!(f, "the save state has bytes after its end"),
            Self::Corrupted => write!(
                f,
                "the save state is corrupted: its checksum does not match"
            ),
            Self::Malformed { reason } => write!(f, "the save state does not decode: {reason}"),
        }
    }
}

impl std::error::Error for SaveStateError {}

/// A save state's bytes, header and all.
///
/// # Panics
///
/// Never: every type in a snapshot serializes, and into a growable buffer
/// nothing can run out.
#[must_use]
pub fn encode(state: &SaveState) -> Vec<u8> {
    let payload = postcard::to_allocvec(&(state.tape_label.as_deref(), &state.snapshot))
        .expect("a snapshot always serializes");

    let mut bytes = Vec::with_capacity(HEADER_LEN + payload.len());
    bytes.extend_from_slice(&MAGIC);
    bytes.extend_from_slice(&VERSION.to_le_bytes());
    bytes.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&Fnv1a::of(&payload).to_le_bytes());
    bytes.extend_from_slice(&payload);
    bytes
}

/// Reads a save state's bytes back, or says why they are not one.
///
/// The checks run in the order the header is laid out, so each file gets the
/// most specific refusal it has earned: a foreign file is foreign before it is
/// short, and a future one is future whatever follows its version.
///
/// # Errors
///
/// See [`SaveStateError`]. Whatever the bytes, this returns: it never panics.
pub fn decode(bytes: &[u8]) -> Result<SaveState, SaveStateError> {
    let seen = bytes.len().min(MAGIC.len());
    if seen == 0 || bytes[..seen] != MAGIC[..seen] {
        return Err(SaveStateError::NotASaveState);
    }
    if bytes.len() < VERSION_END {
        return Err(SaveStateError::Truncated);
    }

    let found = u16::from_le_bytes([bytes[8], bytes[9]]);
    if found > VERSION {
        return Err(SaveStateError::FutureVersion { found });
    }
    if found != VERSION {
        return Err(SaveStateError::UnknownVersion { found });
    }

    let Some((header, payload)) = bytes.split_at_checked(HEADER_LEN) else {
        return Err(SaveStateError::Truncated);
    };
    let length = u64_at(header, VERSION_END);
    let checksum = u64_at(header, VERSION_END + 8);
    match (payload.len() as u64).cmp(&length) {
        std::cmp::Ordering::Less => return Err(SaveStateError::Truncated),
        std::cmp::Ordering::Greater => return Err(SaveStateError::TrailingBytes),
        std::cmp::Ordering::Equal => {}
    }
    if Fnv1a::of(payload) != checksum {
        return Err(SaveStateError::Corrupted);
    }

    let ((tape_label, snapshot), rest) =
        postcard::take_from_bytes::<(Option<String>, Snapshot)>(payload).map_err(|e| {
            SaveStateError::Malformed {
                reason: e.to_string(),
            }
        })?;
    if !rest.is_empty() {
        return Err(SaveStateError::Malformed {
            reason: format!("{} byte(s) left over after the snapshot", rest.len()),
        });
    }
    Ok(SaveState {
        tape_label,
        snapshot,
    })
}

/// The little-endian `u64` at `offset` of a header known to be long enough.
fn u64_at(header: &[u8], offset: usize) -> u64 {
    let mut word = [0; 8];
    word.copy_from_slice(&header[offset..offset + 8]);
    u64::from_le_bytes(word)
}

/// Reads a save state off disk.
///
/// # Errors
///
/// If the file cannot be read, or is not a save state [`decode`] accepts. The
/// path is in the message.
pub fn load(path: &Path) -> Result<SaveState, Box<dyn std::error::Error>> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    decode(&bytes).map_err(|e| format!("{}: {e}", path.display()).into())
}

/// Writes a save state to disk, creating the directory it goes in if need be.
///
/// Written beside the destination first and then renamed over it, so a
/// crash or a full disk part-way through leaves the slot's previous save
/// intact rather than half of a new one.
///
/// # Errors
///
/// If the directory cannot be created or the file cannot be written. The path
/// is in the message.
pub fn save(path: &Path, state: &SaveState) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let mut partial = path.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    std::fs::write(&partial, encode(state)).map_err(|e| format!("{}: {e}", partial.display()))?;
    std::fs::rename(&partial, path).map_err(|e| format!("{}: {e}", path.display()).into())
}

/// One of the nine save slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slot(u8);

impl Slot {
    /// The lowest slot number.
    pub const FIRST: u8 = 1;
    /// The highest: one per digit key.
    pub const LAST: u8 = 9;

    /// Slot `number`, if there is one.
    #[must_use]
    pub const fn new(number: u8) -> Option<Self> {
        if number >= Self::FIRST && number <= Self::LAST {
            Some(Self(number))
        } else {
            None
        }
    }

    /// Its number, from [`Slot::FIRST`] to [`Slot::LAST`].
    #[must_use]
    pub const fn number(self) -> u8 {
        self.0
    }

    /// Every slot, in order.
    pub fn all() -> impl Iterator<Item = Self> {
        (Self::FIRST..=Self::LAST).map(Self)
    }
}

/// How long a cartridge's part of a configuration name may get.
const LABEL_MAX: usize = 32;

/// A configuration's name, for slot files: the cartridge's file name without
/// its extension, or `nocart`, then eight hex digits of [`Fingerprint::id`].
///
/// The hash is what keeps configurations apart — two cartridges with the same
/// file name, or two monitor ROMs, differ there — and the name is what lets a
/// person reading a directory listing see which is which. Anything in the file
/// name that is not a letter, a digit, `-` or `_` becomes `_`, so the result is
/// a legal file name on every platform.
#[must_use]
pub fn configuration_name(fingerprint: &Fingerprint, cartridge_file: Option<&str>) -> String {
    let label = cartridge_file.map_or_else(
        || String::from("nocart"),
        |file| {
            let stem = Path::new(file)
                .file_stem()
                .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
            let label: String = stem
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .take(LABEL_MAX)
                .collect();
            if label.is_empty() {
                String::from("cartridge")
            } else {
                label
            }
        },
    );
    format!("{label}-{:08x}", fingerprint.id() as u32)
}

/// Where `slot` of `configuration` lives in `dir`.
#[must_use]
pub fn slot_path(dir: &Path, configuration: &str, slot: Slot) -> PathBuf {
    dir.join(format!("{configuration}-{}.{EXTENSION}", slot.number()))
}

#[cfg(test)]
mod tests {
    use m6809::Bus;
    use to7_core::cassette::Tape;
    use to7_core::{Cartridge, Clocked, MC6846_ROM_LEN, MONITOR_LEN, Machine, System};

    use super::*;

    const MONITOR: [u8; MONITOR_LEN] = [0x00; MONITOR_LEN];
    const MC6846_ROM: [u8; MC6846_ROM_LEN] = [0x00; MC6846_ROM_LEN];

    /// A sync run, then `bytes` bytes counting up.
    fn tape(bytes: usize) -> Tape {
        let mut tape = Tape::new();
        tape.push_sync(64);
        tape.push_bytes(&(0..bytes).map(|i| i as u8).collect::<Vec<_>>());
        tape
    }

    /// A machine at power-on with `tape` in the reader, its motor started
    /// through the PIA and the head moved on, saved with a label.
    fn state(tape: Option<Tape>) -> SaveState {
        let mut system = System::new(Machine::new(&MONITOR, &MC6846_ROM));
        if let Some(tape) = tape {
            let machine = system.bus_mut();
            machine.insert_cassette(tape);
            machine.write(0xE7CA, 0x34); // CRA: CA2 driven low, a turning motor
            machine.tick(50_000);
        }
        SaveState {
            tape_label: Some(String::from("ESSAI.BAS")),
            snapshot: system.snapshot(),
        }
    }

    /// A header in front of `payload`, with its length and checksum right.
    fn wrapped(payload: &[u8]) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&VERSION.to_le_bytes());
        bytes.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&Fnv1a::of(payload).to_le_bytes());
        bytes.extend_from_slice(payload);
        bytes
    }

    #[test]
    fn a_save_state_decodes_to_exactly_what_was_encoded() {
        let with_tape = state(Some(tape(64)));
        let head = with_tape.snapshot.cassette().expect("a tape");
        assert!(head.motor() && head.position_cycles() > 0, "the head moved");
        assert_eq!(decode(&encode(&with_tape)), Ok(with_tape));

        let mut bare = state(None);
        bare.tape_label = None;
        assert_eq!(decode(&encode(&bare)), Ok(bare));
    }

    /// The layout in the module docs, read back field by field.
    #[test]
    fn the_header_is_magic_version_length_and_checksum() {
        let bytes = encode(&state(None));
        assert_eq!(bytes[..8], *b"TO770SAV");
        assert_eq!(
            bytes[8..10],
            VERSION.to_le_bytes(),
            "the version, little-endian"
        );
        let payload = &bytes[26..];
        assert_eq!(u64_at(&bytes, 10), payload.len() as u64);
        assert_eq!(u64_at(&bytes, 18), Fnv1a::of(payload));
    }

    /// Every prefix, from the empty file to one byte short: none decodes, and
    /// each is called truncated rather than corrupt.
    #[test]
    fn every_prefix_of_a_save_state_is_refused_as_truncated() {
        let bytes = encode(&state(Some(tape(8))));
        assert_eq!(decode(&[]), Err(SaveStateError::NotASaveState));
        for len in 1..bytes.len() {
            assert_eq!(
                decode(&bytes[..len]),
                Err(SaveStateError::Truncated),
                "{len} of {} bytes",
                bytes.len()
            );
        }
    }

    #[test]
    fn a_byte_after_the_end_is_refused() {
        let mut bytes = encode(&state(None));
        bytes.push(0x00);
        assert_eq!(decode(&bytes), Err(SaveStateError::TrailingBytes));
    }

    /// Which refusal a version this reader does not write earns: above
    /// [`VERSION`], a file from a newer rusto770; at or below it, a format
    /// this one never had or no longer reads.
    ///
    /// Written as the rule rather than as the two values a given [`VERSION`]
    /// happens to produce, so that the next bump does not silently turn the
    /// flipped-bit test into an assertion about the version before it.
    fn version_refusal(found: u16) -> SaveStateError {
        if found > VERSION {
            SaveStateError::FutureVersion { found }
        } else {
            SaveStateError::UnknownVersion { found }
        }
    }

    /// One bit flipped, in every byte of the header and in bytes spread across
    /// the payload: never a machine, and the refusal names the field that was
    /// hit.
    #[test]
    fn a_flipped_bit_anywhere_is_refused_by_the_field_it_lands_in() {
        let bytes = encode(&state(Some(tape(64))));
        let positions = (0..HEADER_LEN).chain((HEADER_LEN..bytes.len()).step_by(997));
        for position in positions {
            let mut damaged = bytes.clone();
            damaged[position] ^= 0x01;
            let refusal = decode(&damaged).expect_err("a damaged file decoded");
            let expected = match position {
                0..8 => matches!(refusal, SaveStateError::NotASaveState),
                8 => refusal == version_refusal(VERSION ^ 0x0001),
                9 => refusal == version_refusal(VERSION ^ 0x0100),
                10..18 => matches!(
                    refusal,
                    SaveStateError::Truncated | SaveStateError::TrailingBytes
                ),
                _ => refusal == SaveStateError::Corrupted,
            };
            assert!(expected, "byte {position}: {refusal:?}");
        }
    }

    /// A later format may lay out everything after its version differently,
    /// so nothing after the version is looked at.
    #[test]
    fn a_file_from_a_future_version_is_refused_as_one_whatever_follows() {
        let mut bytes = MAGIC.to_vec();
        bytes.extend_from_slice(&(VERSION + 1).to_le_bytes());
        assert_eq!(
            decode(&bytes),
            Err(SaveStateError::FutureVersion { found: VERSION + 1 })
        );
        bytes.extend_from_slice(b"a header of some other shape entirely");
        assert_eq!(
            decode(&bytes),
            Err(SaveStateError::FutureVersion { found: VERSION + 1 })
        );
    }

    #[test]
    fn version_zero_was_never_written_and_is_refused() {
        let mut bytes = encode(&state(None));
        bytes[8..10].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(
            decode(&bytes),
            Err(SaveStateError::UnknownVersion { found: 0 })
        );
    }

    #[test]
    fn files_that_are_not_save_states_are_refused_as_such() {
        for foreign in [
            &b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..],
            &[0xFF; 32][..],
            &b"10 PRINT \"HELLO\"\n"[..],
            &b"TO770SAW\x01\x00"[..],
        ] {
            assert_eq!(decode(foreign), Err(SaveStateError::NotASaveState));
        }
    }

    /// A checksum that matches says the file is as it was written; it does not
    /// say it was written right.
    #[test]
    fn a_payload_that_matches_its_checksum_and_is_not_a_snapshot_is_malformed() {
        assert!(matches!(
            decode(&wrapped(&[0xFF; 64])),
            Err(SaveStateError::Malformed { .. })
        ));

        let bytes = encode(&state(None));
        let mut payload = bytes[HEADER_LEN..].to_vec();
        payload.push(0x00);
        assert!(matches!(
            decode(&wrapped(&payload)),
            Err(SaveStateError::Malformed { .. })
        ));
    }

    /// Eleven bits a byte on tape, packed eight to a byte in the file: a
    /// thousand more bytes of tape cost exactly 1375 more bytes of save state.
    ///
    /// The two lengths are chosen so that neither of the tape's two counts —
    /// bits, and packed bytes — crosses into a longer varint between them,
    /// which would add a byte that is not the tape's.
    #[test]
    fn a_tape_costs_one_byte_of_save_state_per_eight_bits() {
        let shorter = encode(&state(Some(tape(2000)))).len();
        let longer = encode(&state(Some(tape(3000)))).len();
        assert_eq!(longer - shorter, 11_000 / 8);
    }

    /// With the reader empty, a save state is the RAM and a few hundred bytes.
    #[test]
    fn an_empty_reader_costs_little_beyond_the_ram() {
        let len = encode(&state(None)).len();
        assert!((0x2_0000..0x2_0000 + 512).contains(&len), "{len} bytes");
    }

    /// The payload's layout, pinned.
    ///
    /// `postcard` is not self-describing, so a field added to any state type
    /// in `to7-core` — or reordered, or widened — silently changes what an
    /// existing file means. **If this fails, bump [`VERSION`] first**, so that
    /// files in the old layout are refused rather than misread, and only then
    /// update the hash below.
    #[test]
    fn the_payload_layout_is_pinned_to_its_version() {
        let bytes = encode(&state(Some(tape(4))));
        assert_eq!(
            (VERSION, bytes.len(), Fnv1a::of(&bytes)),
            (3, 131_234, 0x92EA_2E74_F0F4_CC97),
            "the save state layout changed: bump VERSION, then update this"
        );
    }

    /// A reader for the wire format as `docs/savestate.md` describes it —
    /// written from that document's primitives table, not from `postcard`.
    struct Wire<'a> {
        bytes: &'a [u8],
        at: usize,
    }

    impl Wire<'_> {
        fn take(&mut self, n: usize) -> &[u8] {
            let taken = &self.bytes[self.at..self.at + n];
            self.at += n;
            taken
        }

        fn u8(&mut self) -> u8 {
            self.take(1)[0]
        }

        fn bool(&mut self) -> bool {
            match self.u8() {
                0 => false,
                1 => true,
                other => panic!("a bool of {other} at byte {}", self.at - 1),
            }
        }

        /// Unsigned LEB128: seven bits a byte, low first, high bit continues.
        fn varint(&mut self) -> u64 {
            let mut value = 0u64;
            for shift in (0..64).step_by(7) {
                let byte = self.u8();
                value |= u64::from(byte & 0x7F) << shift;
                if byte & 0x80 == 0 {
                    return value;
                }
            }
            panic!("a varint longer than a u64");
        }

        /// `00` for none, `01` for some.
        fn some(&mut self) -> bool {
            self.bool()
        }

        fn point(&mut self) -> (u64, u64) {
            (self.varint(), self.varint())
        }

        /// A `Pia`: port A then port B, each three bytes and four bools.
        fn pia(&mut self) {
            for _ in 0..2 {
                self.take(3);
                for _ in 0..4 {
                    self.bool();
                }
            }
        }
    }

    /// `docs/savestate.md`'s tables, walked over a real save state from its
    /// first byte to its last, checking the values that can be checked on the
    /// way. A field added, dropped or moved in the code and not in the
    /// document stops this landing exactly on the end.
    #[test]
    fn the_documented_layout_reads_a_save_state_to_its_last_byte() {
        let mut system = System::new(Machine::new(&MONITOR, &MC6846_ROM));
        let machine = system.bus_mut();
        machine.insert_cassette(tape(16));
        machine.write(0xE7CA, 0x34); // CRA: CA2 driven low, a turning motor
        machine.tick(30_000);
        machine.set_key(to7_core::Key::D1, true);
        machine.set_light_pen(to7_core::Point::new(12, 34), true);
        let snapshot = system.snapshot();
        let expected_cassette = snapshot.cassette().expect("a tape").clone();
        let expected_cpu = *snapshot.cpu();
        let bytes = encode(&SaveState {
            tape_label: Some(String::from("ESSAI.BAS")),
            snapshot,
        });

        // The header.
        let mut wire = Wire {
            bytes: &bytes,
            at: 0,
        };
        assert_eq!(wire.take(8), b"TO770SAV");
        assert_eq!(wire.take(2), VERSION.to_le_bytes());
        let length = u64::from_le_bytes(wire.take(8).try_into().unwrap());
        assert_eq!(length as usize, bytes.len() - 26);
        wire.take(8); // the checksum, checked by the header test

        // The tape label.
        assert!(wire.some());
        let len = wire.varint() as usize;
        assert_eq!(wire.take(len), b"ESSAI.BAS");

        // Snapshot → Fingerprint.
        assert_eq!(wire.varint(), Fnv1a::of(&MONITOR), "the monitor's hash");
        assert_eq!(wire.varint(), Fnv1a::of(&MC6846_ROM), "the MC6846 ROM's");
        assert!(!wire.some(), "no cartridge");

        // Snapshot → Cpu.
        assert_eq!(wire.u8(), expected_cpu.a);
        assert_eq!(wire.u8(), expected_cpu.b);
        for register in [
            expected_cpu.x,
            expected_cpu.y,
            expected_cpu.u,
            expected_cpu.s,
            expected_cpu.pc,
        ] {
            assert_eq!(wire.varint(), u64::from(register));
        }
        assert_eq!(wire.u8(), expected_cpu.dp);
        assert_eq!(wire.u8(), expected_cpu.cc.bits());
        assert_eq!(wire.varint(), expected_cpu.cycles);
        assert_eq!(wire.varint(), 0, "running");
        for _ in 0..3 {
            wire.bool(); // the NMI line, latch and arming
        }

        // Snapshot → RAM.
        assert_eq!(wire.varint(), 0x2_0000);
        assert_eq!(bytes[wire.at - 3..wire.at], [0x80, 0x80, 0x08]);
        wire.take(0x2_0000);

        // Snapshot → Mc6846.
        wire.take(5); // CSR, PCR, DDR, PDR, TCR
        wire.bool(); // cp2
        wire.varint(); // latch
        wire.varint(); // preset
        wire.u8(); // time_msb
        wire.varint(); // remaining
        wire.bool(); // started
        if wire.some() {
            wire.varint(); // one_shot
        }
        for _ in 0..3 {
            wire.bool(); // cto, status_seen, unimplemented_mode
        }

        // Snapshot → Timing.
        assert!(wire.varint() < u64::from(to7_core::frame::CYCLES_PER_FRAME));
        wire.bool();

        // Snapshot → the system PIA.
        wire.pia();

        // Snapshot → Keyboard: eight rows, a key down is its bit clear.
        let rows = wire.take(8).to_vec();
        assert_eq!(
            rows.iter().filter(|&&row| row != 0xFF).count(),
            1,
            "`1` is down, and only in its row: {rows:02X?}"
        );

        // Snapshot → LightPen.
        assert!(wire.some());
        assert_eq!(wire.point(), (12, 34));
        assert!(wire.bool(), "contact");
        wire.bool(); // armed
        wire.u8(); // step
        if wire.some() {
            wire.point(); // scheduled
        }

        // Snapshot → the game PIA, the two latches.
        wire.pia();
        wire.u8(); // cart_bank
        assert!(wire.u8() < 6, "ram_bank");

        // Snapshot → Cassette → Tape, packed.
        assert!(wire.some());
        let bits = wire.varint();
        assert_eq!(bits, expected_cassette.tape().bits() as u64);
        let packed = wire.varint() as usize;
        assert_eq!(packed as u64, bits.div_ceil(8));
        let first = wire.take(packed)[0];
        assert_eq!(first, 0xFF, "the sync run: eight ones in the first byte");
        let position = wire.varint();
        assert_eq!(
            position / to7_core::cassette::UNITS_PER_CYCLE,
            expected_cassette.position_cycles()
        );
        assert!(wire.bool(), "the motor");
        assert!(!wire.some(), "no recording head is down");

        assert_eq!(wire.at, bytes.len(), "the document's tables end early");
    }

    #[test]
    fn there_are_nine_slots_numbered_from_one() {
        assert_eq!(Slot::new(0), None);
        assert_eq!(Slot::new(10), None);
        let numbers: Vec<u8> = Slot::all().map(Slot::number).collect();
        assert_eq!(numbers, (1..=9).collect::<Vec<_>>());
    }

    #[test]
    fn a_configuration_is_named_by_its_cartridge_and_its_fingerprint() {
        let empty = Fingerprint::of(&MONITOR, &MC6846_ROM, None);
        let cartridge = Cartridge::load(&[0x42; 16]).expect("one bank");
        let basic = Fingerprint::of(&MONITOR, &MC6846_ROM, Some(&cartridge));

        let name = configuration_name(&empty, None);
        assert_eq!(name, format!("nocart-{:08x}", empty.id() as u32));

        let name = configuration_name(&basic, Some("Basic 1.0 (fr).m7"));
        assert_eq!(name, format!("Basic_1_0__fr_-{:08x}", basic.id() as u32));
        assert_eq!(
            configuration_name(&basic, Some("")),
            format!("cartridge-{:08x}", basic.id() as u32)
        );

        // The same file name over two different images is still two names.
        let other = Cartridge::load(&[0x43; 16]).expect("one bank");
        let other = Fingerprint::of(&MONITOR, &MC6846_ROM, Some(&other));
        assert_ne!(
            configuration_name(&basic, Some("game.m7")),
            configuration_name(&other, Some("game.m7"))
        );
    }

    #[test]
    fn a_long_cartridge_name_is_cut_to_a_reasonable_length() {
        let fingerprint = Fingerprint::of(&MONITOR, &MC6846_ROM, None);
        let name = configuration_name(&fingerprint, Some(&"x".repeat(200)));
        assert_eq!(name.len(), LABEL_MAX + 1 + 8);
    }

    #[test]
    fn a_slot_is_a_file_named_after_its_configuration_and_number() {
        let slot = Slot::new(3).expect("a slot");
        assert_eq!(
            slot_path(Path::new("saves"), "nocart-0011aabb", slot),
            Path::new("saves").join("nocart-0011aabb-3.sav")
        );
    }
}
