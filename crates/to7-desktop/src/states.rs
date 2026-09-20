//! Save-state slots as the frontend sees them: where they are kept, what this
//! configuration's slots are called, and which of them hold something.
//!
//! What a snapshot holds is `to7-core`'s, and what its file looks like —
//! header, checksum, how a slot's name is made — is `to7_files::savestate`'s.
//! The one thing decided here is the directory, and it is the platform that
//! decides it.
//!
//! # Where they are kept
//!
//! In the user's data directory, as each platform defines one, under
//! `rusto770/saves`:
//!
//! | platform | directory |
//! |---|---|
//! | Linux and the BSDs | `$XDG_DATA_HOME/rusto770/saves`, or `~/.local/share/rusto770/saves` when it is unset or not absolute |
//! | macOS | `~/Library/Application Support/rusto770/saves` |
//! | Windows | the roaming `AppData` known folder, normally `C:\Users\<name>\AppData\Roaming\rusto770\saves` |
//!
//! The platform is asked through `dirs`, whose `data_dir` is exactly that
//! table. **Data, not state**: the XDG spec's state directory is for what can
//! be lost without much harm — histories, logs — and a save state is something
//! a person made on purpose and would copy to another machine.
//!
//! `--save-dir` replaces the whole path. With neither — no flag, and a
//! platform that reports no data directory, which on Unix means no home
//! directory at all — there is nowhere, and saving says so and names the flag.
//! It does **not** fall back on the working directory: a save written
//! wherever the program happened to be started from is a save nobody finds
//! again.
//!
//! Nothing is created at start-up. The directory appears with the first save,
//! so running the emulator once leaves nothing behind.

use std::fmt;
use std::path::{Path, PathBuf};

use to7_core::Fingerprint;
use to7_files::savestate::{self, Slot};

/// This program's directory inside the platform's data directory.
pub const APP_DIR: &str = "rusto770";

/// The save states' directory inside that.
pub const SAVES_DIR: &str = "saves";

/// How many slots there are.
pub const SLOTS: usize = (Slot::LAST - Slot::FIRST + 1) as usize;

/// Where save states go: `flag` if one was given, otherwise `rusto770/saves`
/// inside `data_dir`, otherwise nowhere.
///
/// `data_dir` is taken as an argument rather than asked for here, so that the
/// rule can be tested without the host's own directories: the binary passes
/// `dirs::data_dir()`.
#[must_use]
pub fn save_dir(flag: Option<&Path>, data_dir: Option<PathBuf>) -> Option<PathBuf> {
    flag.map(Path::to_path_buf)
        .or_else(|| data_dir.map(|dir| dir.join(APP_DIR).join(SAVES_DIR)))
}

/// There is no directory to keep save states in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSaveDir;

impl fmt::Display for NoSaveDir {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "there is nowhere to keep save states: the system reports no data \
             directory for this user. Give one with --save-dir"
        )
    }
}

impl std::error::Error for NoSaveDir {}

/// Where `slot` sits in an array of [`SLOTS`].
#[must_use]
pub const fn index(slot: Slot) -> usize {
    (slot.number() - Slot::FIRST) as usize
}

/// This configuration's nine slots, in one directory.
#[derive(Debug, Clone)]
pub struct Shelf {
    dir: Option<PathBuf>,
    configuration: String,
}

impl Shelf {
    /// The slots of the machine `fingerprint` names, in `dir`.
    ///
    /// `cartridge_file` is the cartridge image's file name, for the
    /// configuration's name to be readable; the fingerprint is what keeps two
    /// configurations apart.
    #[must_use]
    pub fn new(
        dir: Option<PathBuf>,
        fingerprint: &Fingerprint,
        cartridge_file: Option<&str>,
    ) -> Self {
        Self {
            dir,
            configuration: savestate::configuration_name(fingerprint, cartridge_file),
        }
    }

    /// The configuration's name, which every one of its slot files starts with.
    #[must_use]
    pub fn configuration(&self) -> &str {
        &self.configuration
    }

    /// The directory, if there is one.
    #[must_use]
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// Where `slot` is kept.
    ///
    /// # Errors
    ///
    /// If there is no directory to keep it in.
    pub fn path(&self, slot: Slot) -> Result<PathBuf, NoSaveDir> {
        self.dir
            .as_deref()
            .map(|dir| savestate::slot_path(dir, &self.configuration, slot))
            .ok_or(NoSaveDir)
    }

    /// Which of this configuration's slots hold a file, indexed by [`index`].
    ///
    /// Only this configuration's: another ROM or cartridge's slots in the same
    /// directory are not offered, because they could not be loaded.
    #[must_use]
    pub fn occupied(&self) -> [bool; SLOTS] {
        let mut occupied = [false; SLOTS];
        for slot in Slot::all() {
            occupied[index(slot)] = self.path(slot).is_ok_and(|path| path.is_file());
        }
        occupied
    }
}

#[cfg(test)]
mod tests {
    use to7_core::{MC6846_ROM_LEN, MONITOR_LEN};

    use super::*;

    fn fingerprint(monitor: u8) -> Fingerprint {
        Fingerprint::of(&[monitor; MONITOR_LEN], &[0; MC6846_ROM_LEN], None)
    }

    #[test]
    fn the_flag_wins_over_the_platforms_directory() {
        assert_eq!(
            save_dir(Some(Path::new("/elsewhere")), Some(PathBuf::from("/data"))),
            Some(PathBuf::from("/elsewhere")),
            "and it is used as given, with nothing appended"
        );
    }

    #[test]
    fn the_platforms_directory_gets_this_programs_own_inside_it() {
        assert_eq!(
            save_dir(None, Some(PathBuf::from("/data"))),
            Some(Path::new("/data").join("rusto770").join("saves"))
        );
    }

    /// No flag and no data directory is nowhere — not the working directory.
    #[test]
    fn with_neither_there_is_nowhere_and_saying_so_names_the_flag() {
        assert_eq!(save_dir(None, None), None);
        let shelf = Shelf::new(None, &fingerprint(0), None);
        let slot = Slot::new(1).expect("a slot");
        assert_eq!(shelf.path(slot), Err(NoSaveDir));
        assert!(NoSaveDir.to_string().contains("--save-dir"));
        assert_eq!(shelf.occupied(), [false; SLOTS]);
    }

    #[test]
    fn slots_are_indexed_from_zero_in_order() {
        let indices: Vec<usize> = Slot::all().map(index).collect();
        assert_eq!(indices, (0..SLOTS).collect::<Vec<_>>());
    }

    /// A slot holds something when its file is there — this configuration's
    /// file, not another's in the same directory, and not a directory by the
    /// same name.
    #[test]
    fn a_slot_is_occupied_when_this_configurations_file_is_there() {
        let dir = std::env::temp_dir().join(format!("rusto770-shelf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch directory");

        let ours = Shelf::new(Some(dir.clone()), &fingerprint(0), Some("basic.m7"));
        let theirs = Shelf::new(Some(dir.clone()), &fingerprint(1), Some("basic.m7"));
        let slot = |n| Slot::new(n).expect("a slot");

        std::fs::write(ours.path(slot(2)).unwrap(), b"").unwrap();
        std::fs::write(theirs.path(slot(5)).unwrap(), b"").unwrap();
        std::fs::create_dir(ours.path(slot(7)).unwrap()).unwrap();

        let mut expected = [false; SLOTS];
        expected[index(slot(2))] = true;
        assert_eq!(ours.occupied(), expected);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
