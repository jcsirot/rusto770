//! What the program says about itself.
//!
//! One block of text, and three ways to reach it: the menu, the keyboard, and
//! `--version`. It is [`BODY`] for `--version` and [`TEXT`], the same with the
//! program's name in front, for the dialog. Everything in it is a compile-time
//! constant assembled with [`concat!`]. Design notes are in
//! `docs/to7-desktop.md`.

/// The program's name, as the window and the menu say it. Not
/// `CARGO_PKG_NAME`, which is `to7-desktop`.
pub const NAME: &str = "rusto770";

/// The version, from the workspace manifest.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where the source is.
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// The licence, as SPDX writes it.
pub const LICENSE: &str = env!("CARGO_PKG_LICENSE");

/// The text itself, shared by both constants.
///
/// **One paragraph is one line**, however long, and the newlines here are
/// paragraph breaks. A paragraph too long for the source is split across two
/// literals **with no `\n` between them**.
macro_rules! body {
    () => {
        concat!(
            env!("CARGO_PKG_VERSION"),
            "\n",
            "A Thomson TO7/70 emulator.\n",
            "\n",
            "The MC6809E, the video, the keyboard, the light pen and the ",
            "cassette – written from the Motorola and Thomson datasheet.\n",
            "\n",
            "The Thomson ROMs built in are not the author's work and are not ",
            "under this licence; see bundled/README.md in the repository.\n",
            "\n",
            "Copyright © 2026 Jean-Christophe Sirot\n",
            env!("CARGO_PKG_REPOSITORY"),
            "\n",
            env!("CARGO_PKG_LICENSE"),
        )
    };
}

/// The whole of what the program says about itself.
///
/// No trailing newline. The line about the ROMs says that they are not under
/// the licence below; see `bundled/README.md`.
pub const TEXT: &str = concat!("rusto770 ", body!());

/// The same text with the program's name taken off the front, for `clap`.
///
/// `--version` prints the program's name and then this, so the two together
/// are [`TEXT`] exactly.
pub const BODY: &str = body!();

/// What to call the box the text goes in: `About rusto770`, as the menu entry
/// reads.
#[must_use]
pub fn heading() -> String {
    format!("About {NAME}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text names the program and its version, first thing.
    #[test]
    fn the_first_line_is_the_name_and_the_version() {
        let first = TEXT.lines().next().expect("the text is not empty");
        assert_eq!(first, format!("{NAME} {VERSION}"));
    }

    /// Nothing but the name may differ between the two constants.
    #[test]
    fn the_body_is_the_text_without_the_name() {
        assert_eq!(TEXT, format!("{NAME} {BODY}"));
    }

    /// The text says where the source and the licence are.
    #[test]
    fn the_text_says_where_the_source_and_the_licence_are() {
        assert!(TEXT.contains(REPOSITORY), "{TEXT}");
        assert!(TEXT.contains(LICENSE), "{TEXT}");
    }

    /// The program says whose it is.
    #[test]
    fn the_text_carries_a_copyright_line() {
        assert!(
            TEXT.contains("Copyright © 2026 Jean-Christophe Sirot"),
            "{TEXT}"
        );
    }

    /// No blank line at either end: one is a gap at the top of the dialog and
    /// the other is a gap at the bottom.
    #[test]
    fn the_text_does_not_start_or_end_blank() {
        assert!(!TEXT.starts_with('\n'));
        assert!(!TEXT.ends_with('\n'));
    }

    /// The dialog's title names the program.
    #[test]
    fn the_heading_names_the_program() {
        assert_eq!(heading(), "About rusto770");
    }
}
