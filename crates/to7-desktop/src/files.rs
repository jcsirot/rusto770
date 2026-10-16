//! Where the files this frontend writes by itself go, and what they are
//! called.
//!
//! # Screenshots
//!
//! In the user's pictures directory, as each platform defines one, under
//! `rusto770`:
//!
//! | platform | directory |
//! |---|---|
//! | Linux and the BSDs | `XDG_PICTURES_DIR/rusto770`, from `user-dirs.dirs` |
//! | macOS | `~/Pictures/rusto770` |
//! | Windows | the `Pictures` known folder, normally `C:\Users\<name>\Pictures\rusto770` |
//!
//! The platform is asked through `dirs`, whose `picture_dir` is that table.
//! `--screenshot-dir` replaces the whole path. With neither — no flag, and a
//! platform that reports no pictures directory, which on Linux means no
//! `XDG_PICTURES_DIR` — there is nowhere, and taking one says so and names the
//! flag.
//!
//! **Not the working directory**, which is where they used to go, and that is
//! the bug this replaces. It is only somewhere sensible when the program is
//! started from a terminal. The macOS `.app` starts in `/`, which is
//! read-only; the Windows Start menu shortcut starts in the install directory
//! under Program Files, which a user cannot write to. Either way the
//! screenshot failed, on exactly the builds people install. `states.rs` makes
//! the same argument for save states.
//!
//! Nothing is created at start-up. The directory appears with the first
//! screenshot.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::states::APP_DIR;

/// Where screenshots go: `flag` if one was given, otherwise `rusto770` inside
/// `picture_dir`, otherwise nowhere.
///
/// `picture_dir` is taken as an argument rather than asked for here, so that
/// the rule can be tested without the host's own directories: the binary
/// passes `dirs::picture_dir()`.
#[must_use]
pub fn screenshot_dir(flag: Option<&Path>, picture_dir: Option<PathBuf>) -> Option<PathBuf> {
    flag.map(Path::to_path_buf)
        .or_else(|| picture_dir.map(|dir| dir.join(APP_DIR)))
}

/// There is no directory to put screenshots in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoScreenshotDir;

impl fmt::Display for NoScreenshotDir {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "there is nowhere to put screenshots: the system reports no \
             pictures directory for this user. Give one with --screenshot-dir"
        )
    }
}

impl std::error::Error for NoScreenshotDir {}

/// A name in `dir` that nothing is using yet: `stem.ext`, then `stem-2.ext`,
/// and so on until one is free.
///
/// Every file this frontend writes by itself goes through here, because
/// nothing it writes is worth overwriting something for. Where a save dialog
/// exists this is only the name it opens on, and the host asks about
/// overwriting itself. An empty `dir` is the working directory.
///
/// No upper bound. There used to be one, at `stem-99`, and the loop ended on
/// that name without looking at it, so a hundredth file of the same stem
/// replaced the ninety-ninth.
#[must_use]
pub fn free_path(dir: &Path, stem: &str, extension: &str) -> PathBuf {
    let mut path = dir.join(format!("{stem}.{extension}"));
    let mut suffix = 2_u32;
    while path.exists() {
        path = dir.join(format!("{stem}-{suffix}.{extension}"));
        suffix += 1;
    }
    path
}

/// The stem for a file with nothing of its own to be called after:
/// `to7-<seconds>`, from the time `since_epoch` gives, so that two of them a
/// second apart are two files.
#[must_use]
pub fn stamped_stem(since_epoch: std::time::Duration) -> String {
    format!("to7-{}", since_epoch.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_flag_replaces_the_whole_path() {
        assert_eq!(
            screenshot_dir(
                Some(Path::new("/elsewhere")),
                Some(PathBuf::from("/pictures"))
            ),
            Some(PathBuf::from("/elsewhere"))
        );
    }

    #[test]
    fn without_a_flag_screenshots_go_in_rusto770_under_the_pictures_directory() {
        assert_eq!(
            screenshot_dir(None, Some(PathBuf::from("/pictures"))),
            Some(PathBuf::from("/pictures/rusto770"))
        );
    }

    /// No flag and no pictures directory is nowhere — never the working
    /// directory, which is the bug this module replaces.
    #[test]
    fn with_neither_there_is_nowhere_and_the_message_names_the_flag() {
        assert_eq!(screenshot_dir(None, None), None);
        assert!(NoScreenshotDir.to_string().contains("--screenshot-dir"));
    }

    /// A directory of this test's own, empty, under the system's temporary
    /// directory: unit tests do not get Cargo's `CARGO_TARGET_TMPDIR`.
    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("to7-desktop-files-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the scratch directory");
        dir
    }

    #[test]
    fn a_free_name_skips_the_ones_already_taken() {
        let dir = scratch("free_name");
        assert_eq!(free_path(&dir, "shot", "png"), dir.join("shot.png"));
        std::fs::write(dir.join("shot.png"), b"").unwrap();
        assert_eq!(free_path(&dir, "shot", "png"), dir.join("shot-2.png"));
        std::fs::write(dir.join("shot-2.png"), b"").unwrap();
        assert_eq!(free_path(&dir, "shot", "png"), dir.join("shot-3.png"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The hundredth name is checked like the others. The bound this used to
    /// have stopped on `stem-99` without looking, and wrote over it.
    #[test]
    fn a_free_name_is_found_past_the_ninety_ninth() {
        let dir = scratch("past_ninety_nine");
        std::fs::write(dir.join("shot.png"), b"").unwrap();
        for suffix in 2..=99 {
            std::fs::write(dir.join(format!("shot-{suffix}.png")), b"").unwrap();
        }
        assert_eq!(free_path(&dir, "shot", "png"), dir.join("shot-100.png"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_directory_is_the_working_directory() {
        assert_eq!(
            free_path(Path::new(""), "to7-does-not-exist-anywhere", "k7"),
            PathBuf::from("to7-does-not-exist-anywhere.k7")
        );
    }

    #[test]
    fn a_stamped_stem_is_the_whole_seconds() {
        assert_eq!(
            stamped_stem(Duration::from_millis(1_788_629_107_999)),
            "to7-1788629107"
        );
    }
}
