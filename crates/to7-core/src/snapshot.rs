//! Save states: the whole of a running machine, minus what it was built from.
//!
//! # What is in a [`Snapshot`], and what is not
//!
//! Everything that changes while the machine runs: the CPU, `cycles` and the
//! `NMI` latch included; the 128 KB of RAM, video pages and banks together;
//! both PIAs, the MC6846, the frame clock; which keys are down and where the
//! light pen points; the cartridge bank latch and the RAM bank; and the
//! cassette — the tape, where the head is on it and whether the motor turns.
//! A key held down when the snapshot is taken is down when it comes back:
//! dropping input state quietly is a divergence like any other.
//!
//! **Not the ROMs and not the cartridge image.** Those arrive as bytes at
//! construction, and a save state must not become a second place they are
//! copied — the same invariant that keeps this crate from opening a file. A
//! snapshot names them by [`Fingerprint`] instead, and [`System::restore`]
//! takes them the way [`Machine::with_cartridge`] does and refuses to resume
//! against ones that do not match. The cassette *is* included, whole, because
//! unlike a ROM it goes in and out during a session, and where the head is on
//! it is exactly what a save state exists to freeze.
//!
//! # Nothing derived, nothing cached
//!
//! Every field here is a plain value the machine holds; that was checked
//! rather than assumed. [`crate::frame::Timing`] is a cycle and a level;
//! [`crate::video::Frame`] is computed from video RAM on demand and never
//! kept; the light pen's frame schedule is a field of its own. The one piece
//! of `Machine` that **is** derived — which video page the window at
//! `$4000-$5FFF` shows — is left out and recomputed from the MC6846's port on
//! the way back in, so a snapshot cannot hold a page and a port that disagree.
//! The RAM bank is not derived in the same way — an unknown select code leaves
//! the previous bank standing — so it is kept.
//!
//! # Why on `System`, and not on `Machine`
//!
//! A snapshot needs both halves, and [`System`] is the thing that owns both.
//! Restoring into a `System` rather than handing back a `(Cpu, Machine)` pair
//! means the result is ready to step and cannot be stepped any other way —
//! the rule in `clock.rs`, applied to the one place a CPU and a machine are
//! put together from outside.
//!
//! # No format
//!
//! `Snapshot` derives `Serialize` and `Deserialize` and that is all this crate
//! says about bytes. The file — magic, version, checksum, encoding — is
//! `to7-files`' `savestate`, exactly as a `.k7`'s layout is `to7-files`' and
//! not [`crate::cassette`]'s.

use core::fmt;

use m6809::Cpu;

use crate::cartridge::Cartridge;
use crate::cassette::Cassette;
use crate::clock::System;
use crate::frame::Timing;
use crate::keyboard::Keyboard;
use crate::lightpen::LightPen;
use crate::machine::{MC6846_ROM_LEN, MONITOR_LEN, Machine};
use crate::mc6846::Mc6846;
use crate::pia::Pia;

/// A 64-bit FNV-1a hash, fed in pieces.
///
/// A dozen lines, and hand-written on purpose: nothing about a fingerprint
/// needs to resist an adversary, only to tell one ROM from another, and
/// `CLAUDE.md`'s rule on dependencies argues against a crate for this.
/// Public because `to7-files` checksums a save file with the same function
/// rather than a second one.
#[derive(Debug, Clone, Copy)]
pub struct Fnv1a(u64);

impl Default for Fnv1a {
    fn default() -> Self {
        Self::new()
    }
}

impl Fnv1a {
    const OFFSET_BASIS: u64 = 0xCBF2_9CE4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01B3;

    /// A hash of nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self(Self::OFFSET_BASIS)
    }

    /// Feeds `bytes` in.
    pub fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }

    /// The hash of everything fed in so far.
    #[must_use]
    pub const fn finish(&self) -> u64 {
        self.0
    }

    /// The hash of `bytes`, in one call.
    #[must_use]
    pub fn of(bytes: &[u8]) -> u64 {
        let mut hash = Self::new();
        hash.write(bytes);
        hash.finish()
    }
}

/// Which ROMs, and which cartridge, a machine was built with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Fingerprint {
    monitor: u64,
    mc6846_rom: u64,
    /// `None` for an empty slot, which is a configuration of its own: a
    /// cartridge boot is a different program.
    cartridge: Option<u64>,
}

impl Fingerprint {
    /// The fingerprint of these ROMs and this cartridge.
    #[must_use]
    pub fn of(
        monitor: &[u8; MONITOR_LEN],
        mc6846_rom: &[u8; MC6846_ROM_LEN],
        cartridge: Option<&Cartridge>,
    ) -> Self {
        Self {
            monitor: Fnv1a::of(monitor),
            mc6846_rom: Fnv1a::of(mc6846_rom),
            cartridge: cartridge.map(Cartridge::fingerprint),
        }
    }

    /// The monitor ROM's hash.
    #[must_use]
    pub const fn monitor(&self) -> u64 {
        self.monitor
    }

    /// The MC6846 ROM's hash.
    #[must_use]
    pub const fn mc6846_rom(&self) -> u64 {
        self.mc6846_rom
    }

    /// The cartridge's hash, or `None` for an empty slot.
    #[must_use]
    pub const fn cartridge(&self) -> Option<u64> {
        self.cartridge
    }

    /// One number for the whole configuration, for a frontend to name things
    /// by. Two fingerprints that differ in any part differ here too, short of
    /// a hash collision.
    #[must_use]
    pub fn id(&self) -> u64 {
        let mut hash = Fnv1a::new();
        hash.write(&self.monitor.to_le_bytes());
        hash.write(&self.mc6846_rom.to_le_bytes());
        match self.cartridge {
            Some(cartridge) => {
                hash.write(&[1]);
                hash.write(&cartridge.to_le_bytes());
            }
            None => hash.write(&[0]),
        }
        hash.finish()
    }

    /// Whether a machine with this fingerprint can resume a snapshot taken
    /// with `taken`, and if not, which part disagrees.
    pub(crate) const fn admits(&self, taken: &Self) -> Result<(), SnapshotError> {
        if self.monitor != taken.monitor {
            return Err(SnapshotError::Monitor);
        }
        if self.mc6846_rom != taken.mc6846_rom {
            return Err(SnapshotError::Mc6846Rom);
        }
        match (taken.cartridge, self.cartridge) {
            (Some(_), None) => Err(SnapshotError::CartridgeMissing),
            (None, Some(_)) => Err(SnapshotError::CartridgeUnexpected),
            (Some(taken), Some(given)) if taken != given => Err(SnapshotError::CartridgeDifferent),
            _ => Ok(()),
        }
    }
}

/// Why a snapshot was not restored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotError {
    /// The monitor ROM handed in is not the one the snapshot was taken with.
    Monitor,
    /// The MC6846's ROM handed in is not the one the snapshot was taken with.
    Mc6846Rom,
    /// The snapshot was taken with a cartridge in the slot, and none was given.
    CartridgeMissing,
    /// The snapshot was taken with an empty slot, and a cartridge was given.
    CartridgeUnexpected,
    /// Both have a cartridge, and they are not the same one.
    CartridgeDifferent,
    /// A field holds what no machine could: RAM of the wrong size, or a RAM
    /// bank that does not exist. Only a damaged or hand-made snapshot gets
    /// here — anything [`System::snapshot`] produced is consistent.
    Inconsistent {
        /// What is wrong, for the message.
        what: &'static str,
    },
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Monitor => write!(f, "the save state was taken with a different monitor ROM"),
            Self::Mc6846Rom => write!(f, "the save state was taken with a different MC6846 ROM"),
            Self::CartridgeMissing => write!(
                f,
                "the save state was taken with a cartridge in the slot, and none is inserted"
            ),
            Self::CartridgeUnexpected => write!(
                f,
                "the save state was taken with an empty slot, and a cartridge is inserted"
            ),
            Self::CartridgeDifferent => {
                write!(f, "the save state was taken with a different cartridge")
            }
            Self::Inconsistent { what } => write!(f, "the save state is damaged: {what}"),
        }
    }
}

impl core::error::Error for SnapshotError {}

/// A running machine, frozen. See the module docs for what is in it.
///
/// The fields are the machine's own private state and stay private: a
/// snapshot is taken by [`System::snapshot`], put back by
/// [`System::restore`], and carried in between by whatever serializes it.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Snapshot {
    pub(crate) fingerprint: Fingerprint,
    pub(crate) cpu: Cpu,
    pub(crate) ram: Vec<u8>,
    pub(crate) mc6846: Mc6846,
    pub(crate) timing: Timing,
    pub(crate) sys_pia: Pia,
    pub(crate) keyboard: Keyboard,
    pub(crate) light_pen: LightPen,
    pub(crate) game_pia: Pia,
    pub(crate) cart_bank: u8,
    pub(crate) ram_bank: u8,
    pub(crate) cassette: Option<Cassette>,
}

impl fmt::Debug for Snapshot {
    /// Everything but the RAM's bytes, which are 128 KB: its hash stands in
    /// for them, so two snapshots whose RAM differs still print differently.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Snapshot")
            .field("fingerprint", &self.fingerprint)
            .field("cpu", &self.cpu)
            .field("ram", &format_args!("{:016X}", Fnv1a::of(&self.ram)))
            .field("mc6846", &self.mc6846)
            .field("timing", &self.timing)
            .field("sys_pia", &self.sys_pia)
            .field("keyboard", &self.keyboard)
            .field("light_pen", &self.light_pen)
            .field("game_pia", &self.game_pia)
            .field("cart_bank", &self.cart_bank)
            .field("ram_bank", &self.ram_bank)
            .field("cassette", &self.cassette)
            .finish()
    }
}

impl Snapshot {
    /// Which ROMs and cartridge it was taken with.
    #[must_use]
    pub const fn fingerprint(&self) -> &Fingerprint {
        &self.fingerprint
    }

    /// The CPU as it was.
    #[must_use]
    pub const fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    /// The cassette as it was, if one was in the reader.
    #[must_use]
    pub const fn cassette(&self) -> Option<&Cassette> {
        self.cassette.as_ref()
    }
}

impl System<Machine> {
    /// Freezes the machine, CPU and all.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        self.bus().capture(self.cpu())
    }

    /// A machine built from these ROMs and this cartridge, then put back in
    /// the state `snapshot` was taken in.
    ///
    /// Built the ordinary way first — [`Machine::with_cartridge`] — so the
    /// ROMs and the cartridge reach the machine through the one door they
    /// always do.
    ///
    /// # Errors
    ///
    /// If the ROMs or the cartridge are not the ones the snapshot was taken
    /// with, or if the snapshot is not one a machine could be in. Never a
    /// best-effort resume.
    pub fn restore(
        monitor: &[u8; MONITOR_LEN],
        mc6846_rom: &[u8; MC6846_ROM_LEN],
        cartridge: Option<Cartridge>,
        snapshot: Snapshot,
    ) -> Result<Self, SnapshotError> {
        let mut machine = Machine::with_cartridge(monitor, mc6846_rom, cartridge);
        let cpu = machine.apply(snapshot)?;
        Ok(Self::with_cpu(cpu, machine))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{CYCLES_PER_FRAME, Point, RawPoint, RawTiming};

    const MONITOR: [u8; MONITOR_LEN] = [0x12; MONITOR_LEN];
    const MC6846_ROM: [u8; MC6846_ROM_LEN] = [0x34; MC6846_ROM_LEN];

    fn snapshot() -> Snapshot {
        System::new(Machine::new(&MONITOR, &MC6846_ROM)).snapshot()
    }

    /// The reference values of 64-bit FNV-1a, from its authors' test vectors:
    /// the empty string is the offset basis, and `a` is `af63dc4c8601ec8c`.
    #[test]
    fn fnv1a_gives_the_published_values() {
        assert_eq!(Fnv1a::of(b""), 0xCBF2_9CE4_8422_2325);
        assert_eq!(Fnv1a::of(b"a"), 0xAF63_DC4C_8601_EC8C);
        assert_eq!(Fnv1a::of(b"foobar"), 0x8594_4171_F739_67E8);
    }

    #[test]
    fn a_snapshot_whose_ram_is_the_wrong_size_is_refused() {
        let mut damaged = snapshot();
        damaged.ram.pop();
        assert!(matches!(
            System::restore(&MONITOR, &MC6846_ROM, None, damaged),
            Err(SnapshotError::Inconsistent { .. })
        ));
    }

    #[test]
    fn a_snapshot_naming_a_ram_bank_past_the_sixth_is_refused() {
        let mut damaged = snapshot();
        damaged.ram_bank = 6;
        assert!(matches!(
            System::restore(&MONITOR, &MC6846_ROM, None, damaged),
            Err(SnapshotError::Inconsistent { .. })
        ));
    }

    /// The configuration's single number moves with every part of it,
    /// including the difference between no cartridge and a cartridge.
    #[test]
    fn the_configuration_id_tells_every_part_apart() {
        let base = Fingerprint::of(&MONITOR, &MC6846_ROM, None);
        let cartridge = Cartridge::load(&[0x00; 16]).unwrap();
        let other_monitor = Fingerprint::of(&[0x13; MONITOR_LEN], &MC6846_ROM, None);
        let other_rom = Fingerprint::of(&MONITOR, &[0x35; MC6846_ROM_LEN], None);
        let with_cartridge = Fingerprint::of(&MONITOR, &MC6846_ROM, Some(&cartridge));
        let ids = [
            base.id(),
            other_monitor.id(),
            other_rom.id(),
            with_cartridge.id(),
        ];
        for (i, a) in ids.iter().enumerate() {
            for b in &ids[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    /// A point read back from a file goes through the same check as one made
    /// in code: off the picture is a refusal.
    #[test]
    fn a_light_pen_point_off_the_picture_is_refused_on_the_way_in() {
        assert!(Point::try_from(RawPoint { x: 319, y: 199 }).is_ok());
        assert!(Point::try_from(RawPoint { x: 320, y: 0 }).is_err());
        assert!(Point::try_from(RawPoint { x: 0, y: 200 }).is_err());
    }

    #[test]
    fn a_beam_past_the_end_of_its_frame_is_refused_on_the_way_in() {
        let last = RawTiming {
            cycle: CYCLES_PER_FRAME - 1,
            init: true,
        };
        assert!(Timing::try_from(last).is_ok());
        let past = RawTiming {
            cycle: CYCLES_PER_FRAME,
            init: true,
        };
        assert!(Timing::try_from(past).is_err());
    }
}
