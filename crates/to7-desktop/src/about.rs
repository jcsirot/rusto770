//! What the program says about itself.
//!
//! One block of text, and three ways to reach it: the menu, the keyboard, and
//! `--version`. It lives in the library rather than beside the dialog that
//! shows it for the reason the crate docs give — a dialog cannot be tested and
//! a string can, and this one has a rule about its shape that is worth
//! pinning down. See [`TEXT`].
//!
//! It is written twice over, as [`BODY`] and as [`TEXT`], and the second is
//! the first with a name in front of it. That is `clap`'s doing: it prints the
//! program's own name before whatever `--version` is given, so a `long_version`
//! carrying a name would put two of them on one line. [`TEXT`] is what the
//! dialog shows, where nothing is printed in front.
//!
//! Everything in it is a compile-time constant, assembled with [`concat!`]
//! rather than formatted at run time. That is not thrift: `clap`'s
//! `long_version` wants a `&'static str`, so a `String` built on demand could
//! not be the same text `--version` prints, and the whole point of one block
//! of text is that all three routes show the same words.

/// The program's name, as the window and the menu say it.
///
/// Not `CARGO_PKG_NAME`, which is `to7-desktop` — the name of the binary crate
/// inside the workspace, not the name of the thing somebody is running.
pub const NAME: &str = "rusto770";

/// The version, from the workspace manifest.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where the source is.
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// The licence, as SPDX writes it.
pub const LICENSE: &str = env!("CARGO_PKG_LICENSE");

/// The text itself, in the one place both constants can share.
///
/// A macro rather than a `const`, because [`concat!`] takes literals and not
/// constants: a `const` here could not be pasted after a name.
///
/// **One paragraph is one line**, however long, and the newlines here are
/// paragraph breaks rather than line breaks. A dialog sizes itself to its text
/// and wraps it; wrapping it here as well would fight that, and the box would
/// be as narrow as whatever column the source happened to be written to.
/// Where a paragraph is too long for the source, it is split across two
/// literals **with no `\n` between them** — `concat!` joins them with nothing,
/// so the line stays one line. Adding a `\n` there is how a hard wrap gets
/// back in by accident.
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
/// No trailing newline: `println!` adds the one a terminal needs, and a
/// dialog given a blank last line puts a blank last line in the box.
///
/// The line about the ROMs is not an apology, it is the answer to the question
/// somebody opening this box is most likely to have — whose they are, and
/// whether the licence below covers them. It does not. See `bundled/README.md`.
pub const TEXT: &str = concat!("rusto770 ", body!());

/// The same text with the program's name taken off the front, for `clap`.
///
/// `--version` prints the program's name and then this, so the two together
/// are [`TEXT`] exactly. Carrying the name here as well would print two of
/// them on one line. `clap` has to be *told* that name — it would otherwise
/// use the package's — and `main.rs` tells it [`NAME`]. The dialog has no such
/// prefix and uses [`TEXT`].
pub const BODY: &str = body!();

/// What to call the box the text goes in.
///
/// A menu entry reads `About rusto770` and the window it opens says the same
/// thing: a dialog titled differently from the thing that opened it reads as a
/// different dialog.
#[must_use]
pub fn heading() -> String {
    format!("About {NAME}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text names the program and its version, first thing.
    ///
    /// The version is what somebody reporting a bug is being asked for, so it
    /// is on the first line rather than at the bottom of a paragraph.
    #[test]
    fn the_first_line_is_the_name_and_the_version() {
        let first = TEXT.lines().next().expect("the text is not empty");
        assert_eq!(first, format!("{NAME} {VERSION}"));
    }

    /// The two constants are one text. See the module docs for why there are
    /// two of them; nothing but the name may differ between them.
    #[test]
    fn the_body_is_the_text_without_the_name() {
        assert_eq!(TEXT, format!("{NAME} {BODY}"));
    }

    /// Nobody can report a bug against a program they cannot find.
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
