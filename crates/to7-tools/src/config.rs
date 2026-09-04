//! Which machine a capture was taken from, and how a comparison refuses the
//! wrong one.
//!
//! # Why a score needs a configuration
//!
//! **A cartridge boot is a different program.** The monitor hands over to
//! whatever is in the slot, so the instruction stream diverges from the
//! cartridge-less boot almost immediately. Comparing a run with BASIC in the
//! slot against a trace captured with an empty one produces a divergence that
//! means nothing, and a score that means less — and overwriting a high-water
//! mark with a number from a different configuration would quietly destroy the
//! record.
//!
//! So a capture carries which machine produced it. MAME's trace has nowhere to
//! put that, so the script generator writes it beside the capture as a
//! **sidecar**, and the comparator refuses a pair whose two halves disagree.
//!
//! # What identifies a cartridge
//!
//! Its bytes. The sidecar records the file name and the image's length and
//! bank count, all three useful in a message, and a 64-bit FNV-1a digest of
//! the image, which is what actually decides. Two different cartridges of the
//! same size are the case a name and a length would wave through.
//!
//! # A held key is part of the configuration too
//!
//! The same argument, one milestone on. A machine booted with `1` held is a
//! different program from the same machine booted with nothing pressed — the
//! monitor hands over to BASIC in one and goes on scanning in the other — so
//! the key belongs in the name, in the sidecar, and in the refusal. What it is
//! **not** allowed to do is quietly raise a boot score: see the milestone note
//! in `README.md`. Nothing here scores anything; it only keeps two captures
//! from being mistaken for each other.
//!
//! FNV-1a is written out here rather than taken from a crate, for the reason
//! `rng` gives about the corpus sampler: a digest that decides whether a
//! measurement is admissible has to mean the same thing in five years, and
//! thirty lines that cannot change are a better guarantee of that than a
//! dependency that can. It is not a security property — nothing here defends
//! against a forged image, only against a forgotten one.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use to7_core::{Cartridge, Key};

/// The name of the configuration with nothing in the slot.
pub const EMPTY_SLOT: &str = "empty-slot";

/// A cartridge image read off disk, with the identity a sidecar records.
#[derive(Debug, Clone)]
pub struct Image {
    /// Where it was read from. MAME needs it on its command line, and it is
    /// not part of the identity: the same image under two names is the same
    /// cartridge.
    pub path: PathBuf,
    /// The file's name, without its directory. For messages.
    pub file: String,
    pub bytes: Vec<u8>,
}

impl Image {
    /// Reads an image, and checks it is one.
    ///
    /// The check is `to7-core`'s: a file this refused would be refused by the
    /// machine too, and it is better refused here, where the path can be in
    /// the message.
    ///
    /// # Errors
    ///
    /// If the file cannot be read, or is not a legal cartridge image.
    pub fn load(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Cartridge::load(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self {
            path: path.to_path_buf(),
            file: path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into(),
            ),
            bytes,
        })
    }

    /// The cartridge itself, for a machine.
    ///
    /// # Panics
    ///
    /// Never: [`Image::load`] has already accepted the bytes.
    #[must_use]
    pub fn cartridge(&self) -> Cartridge {
        Cartridge::load(&self.bytes).expect("the image was checked when it was read")
    }
}

/// What a capture was taken from: the slot's contents, and what was held down.
#[derive(Debug, Clone, Default)]
pub struct Configuration {
    pub cartridge: Option<Image>,
    /// Keys held from reset for the whole run, in the order they were named.
    pub held: Vec<Key>,
}

impl Configuration {
    /// The empty slot: the machine every earlier milestone measured.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            cartridge: None,
            held: Vec::new(),
        }
    }

    /// Reads the image at `path`, if there is one to read.
    ///
    /// # Errors
    ///
    /// Whatever [`Image::load`] reports.
    pub fn from_cartridge(path: Option<&Path>) -> Result<Self, Box<dyn std::error::Error>> {
        Self::of(path, &[])
    }

    /// The same, with keys held down from reset.
    ///
    /// # Errors
    ///
    /// Whatever [`Image::load`] reports, or the name of a key there is none
    /// of — the message then lists what the matrix does hold.
    pub fn of(path: Option<&Path>, held: &[String]) -> Result<Self, Box<dyn std::error::Error>> {
        let held = held
            .iter()
            .map(|name| {
                Key::from_name(name).ok_or_else(|| {
                    let known: Vec<&str> =
                        to7_core::keyboard::KEYS.iter().map(|e| e.name).collect();
                    format!(
                        "no key called `{name}`; the matrix holds {}",
                        known.join(" ")
                    )
                })
            })
            .collect::<Result<Vec<Key>, String>>()?;
        Ok(Self {
            cartridge: path.map(Image::load).transpose()?,
            held,
        })
    }

    /// The keys held, as a machine wants them.
    #[must_use]
    pub fn held(&self) -> &[Key] {
        &self.held
    }

    /// A short name for this configuration, usable in a file name.
    ///
    /// [`EMPTY_SLOT`] with nothing in the slot, and the image's file stem
    /// otherwise — `basic.m7` is `basic`.
    #[must_use]
    pub fn name(&self) -> String {
        let slot = self.cartridge.as_ref().map_or_else(
            || EMPTY_SLOT.to_owned(),
            |image| {
                Path::new(&image.file)
                    .file_stem()
                    .map_or_else(|| image.file.clone(), |stem| stem.to_string_lossy().into())
            },
        );
        // A run with nothing held keeps exactly the name it had before keys
        // existed, so every capture taken by an earlier milestone stays where
        // it is and keeps its sidecar.
        if self.held.is_empty() {
            return slot;
        }
        let keys: Vec<&str> = self.held.iter().map(|k| Key::name(*k)).collect();
        format!("{slot}-hold-{}", keys.join("-"))
    }

    /// `stem` for the empty slot, `stem-<name>` otherwise.
    ///
    /// Every artefact a configuration produces is named through this, so two
    /// configurations cannot write over each other's captures.
    #[must_use]
    pub fn artefact(&self, stem: &str) -> String {
        if self.cartridge.is_some() || !self.held.is_empty() {
            format!("{stem}-{}", self.name())
        } else {
            stem.to_owned()
        }
    }

    /// The machine this configuration describes.
    #[must_use]
    pub fn cartridge(&self) -> Option<Cartridge> {
        self.cartridge.as_ref().map(Image::cartridge)
    }

    /// What goes in a sidecar.
    #[must_use]
    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint {
            configuration: self.name(),
            held: self.held.iter().map(|k| Key::name(*k).to_owned()).collect(),
            cartridge: self.cartridge.as_ref().map(|image| CartridgeId {
                file: image.file.clone(),
                bytes: image.bytes.len(),
                banks: image.cartridge().banks(),
                digest: format!("{:016x}", fnv1a64(&image.bytes)),
            }),
        }
    }
}

/// The cartridge half of a sidecar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CartridgeId {
    pub file: String,
    pub bytes: usize,
    pub banks: usize,
    /// FNV-1a 64 of the image, lower case hex. This is what decides.
    pub digest: String,
}

/// What a capture was taken from, as written beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub configuration: String,
    pub cartridge: Option<CartridgeId>,
    /// The keys held from reset, by name and in the order they were given.
    ///
    /// Defaulted, because every sidecar written before there was a keyboard
    /// has none and every one of those runs held nothing — the same reasoning
    /// as [`Fingerprint::check`]'s missing sidecar.
    #[serde(default)]
    pub held: Vec<String>,
}

impl Fingerprint {
    /// Where the sidecar for a capture file lives: the same path with
    /// `.config.json` on the end, so it sorts next to what it describes and
    /// cannot be mistaken for a capture itself.
    #[must_use]
    pub fn sidecar_of(capture: &Path) -> PathBuf {
        let mut name = capture.as_os_str().to_os_string();
        name.push(".config.json");
        PathBuf::from(name)
    }

    /// The sidecar for a capture that is a directory of dumps rather than one
    /// file.
    #[must_use]
    pub fn sidecar_in(dir: &Path, stem: &str) -> PathBuf {
        dir.join(format!("{stem}.config.json"))
    }

    /// Writes the sidecar.
    ///
    /// # Errors
    ///
    /// If the file cannot be written.
    pub fn write(&self, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(())
    }

    /// Reads a sidecar, or `None` if there is none.
    ///
    /// # Errors
    ///
    /// If the file exists but cannot be read or parsed. A file that is not
    /// there is not an error: see [`Fingerprint::check`].
    pub fn read(path: &Path) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        if !path.exists() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let parsed = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Some(parsed))
    }

    /// Refuses a capture that was not taken from `configuration`.
    ///
    /// # A missing sidecar is an empty slot
    ///
    /// Captures taken before this existed have none, and every one of them was
    /// taken with an empty slot — there was no way to put anything in it. So
    /// an absent sidecar reads as [`EMPTY_SLOT`], which keeps those captures
    /// usable and still refuses the comparison that matters: running *with* a
    /// cartridge against one of them fails, because a capture from the empty
    /// machine cannot describe a cartridge boot.
    ///
    /// # Errors
    ///
    /// If the sidecar cannot be read, or describes a different configuration.
    pub fn check(
        capture: &Path,
        sidecar: &Path,
        configuration: &Configuration,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let ours = configuration.fingerprint();
        let theirs = Self::read(sidecar)?.unwrap_or_else(|| Self {
            configuration: EMPTY_SLOT.to_owned(),
            cartridge: None,
            held: Vec::new(),
        });

        if ours == theirs {
            return Ok(());
        }

        Err(format!(
            "{} was captured from a different machine than the one being run.\n  \
             the capture: {}\n  \
             this run:    {}\n\
             a cartridge boot is a different program, so the two cannot be compared. \
             recapture with the configuration you mean to measure.",
            capture.display(),
            theirs.describe(),
            ours.describe(),
        )
        .into())
    }

    /// One line naming this configuration, for a message.
    #[must_use]
    pub fn describe(&self) -> String {
        let slot = self.cartridge.as_ref().map_or_else(
            || format!("{}, nothing in the slot", self.configuration),
            |cart| {
                format!(
                    "{}, {} ({} bytes, {} bank(s), fnv1a {})",
                    self.configuration, cart.file, cart.bytes, cart.banks, cart.digest
                )
            },
        );
        if self.held.is_empty() {
            format!("{slot}, no key held")
        } else {
            format!("{slot}, holding {}", self.held.join(" and "))
        }
    }
}

/// What a runner script puts on MAME's command line for the slot.
///
/// `-cart <path>`, quoted, or nothing at all. The path is MAME's to resolve
/// against its own working directory, so an absolute one is what makes a
/// capture reproducible — the same rule every other path in these scripts
/// follows.
#[must_use]
pub fn mame_cart_argument(image: Option<&str>) -> String {
    image.map_or_else(String::new, |path| format!(" -cart \"{path}\""))
}

/// FNV-1a, 64-bit, as Fowler, Noll and Vo defined it.
///
/// Thirty seconds to write and impossible to drift. See the module docs for
/// why it is not a dependency.
#[must_use]
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    let mut hash = OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reference vectors from the FNV authors' own test suite. A digest
    /// nobody can check against anything is worth nothing.
    #[test]
    fn fnv1a_matches_its_published_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
    }

    fn image(file: &str, bytes: Vec<u8>) -> Configuration {
        Configuration {
            cartridge: Some(Image {
                path: PathBuf::from(file),
                file: file.to_owned(),
                bytes,
            }),
            held: Vec::new(),
        }
    }

    #[test]
    fn a_configuration_names_itself_after_the_image_in_the_slot() {
        assert_eq!(Configuration::empty().name(), "empty-slot");
        assert_eq!(Configuration::empty().artefact("boot.tr"), "boot.tr");

        let basic = image("basic.m7", vec![0; 0x4000]);
        assert_eq!(basic.name(), "basic");
        assert_eq!(basic.artefact("boot"), "boot-basic");
    }

    /// Two images of the same size and the same name are still two images.
    #[test]
    fn the_digest_is_what_tells_two_cartridges_apart() {
        let one = image("basic.m7", vec![0x11; 0x4000]).fingerprint();
        let other = image("basic.m7", vec![0x22; 0x4000]).fingerprint();
        assert_ne!(one, other);
        assert_ne!(
            one.cartridge.unwrap().digest,
            other.cartridge.unwrap().digest
        );
    }

    #[test]
    fn a_missing_sidecar_reads_as_the_empty_slot() {
        let nowhere = Path::new("/nonexistent/boot.tr");
        let sidecar = Fingerprint::sidecar_of(nowhere);

        Fingerprint::check(nowhere, &sidecar, &Configuration::empty())
            .expect("an old capture is an empty-slot capture");

        let with_cart = image("basic.m7", vec![0; 0x4000]);
        let refused = Fingerprint::check(nowhere, &sidecar, &with_cart)
            .expect_err("a cartridge run cannot use an empty-slot capture");
        assert!(
            refused.to_string().contains("different machine"),
            "{refused}"
        );
    }

    #[test]
    fn a_sidecar_sits_beside_the_capture_it_describes() {
        assert_eq!(
            Fingerprint::sidecar_of(Path::new("work/boot-basic.tr")),
            Path::new("work/boot-basic.tr.config.json")
        );
    }
}
