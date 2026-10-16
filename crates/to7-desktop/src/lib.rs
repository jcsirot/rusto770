//! A window, a keyboard, and the machine running at its own speed.
//!
//! # The one rule
//!
//! **No machine behaviour lives here.** If something needs fixing about
//! timing, the keyboard matrix, or what a peripheral does, it belongs in
//! `to7-core`, where the tests and the MAME comparisons can reach it. A
//! frontend is where a quirk is easiest to paper over, and a quirk papered
//! over here is invisible to every instrument this project has built.
//!
//! What that leaves is genuinely small: fit a picture into a window, decide
//! when the next frame is due, and turn a host key into a matrix key. All
//! three are arithmetic or data, and all three are tested here — see
//! [`scale`], [`pace`] and [`keymap`]. So are the pieces that came after
//! them: the cassette deck, [`transport`]; where save states are kept and which
//! slots hold one, [`states`]; the buffer and filter between the machine's
//! samples and the sound card, [`audio`] — the card itself is the binary's;
//! the confirmations written over the picture for a moment, [`osd`]; and where
//! a screenshot goes and what it is called, [`files`].
//!
//! # What is not tested, and why
//!
//! Nothing here opens a window, and no test does either. A test that needs a
//! display is a test that does not run on a build machine and gets deleted the
//! first time it is inconvenient. The window and the event pump are in the
//! binary, kept as thin as they can be so that what they contain is obvious by
//! reading.

// `unsafe_code` is only `deny` for this crate, for one call in the binary —
// see `Cargo.toml`. Nothing in the library has a reason to need it.
#![forbid(unsafe_code)]

pub mod about;
pub mod audio;
pub mod bundled;
pub mod files;
pub mod keymap;
pub mod osd;
pub mod pace;
pub mod scale;
pub mod states;
pub mod transport;
