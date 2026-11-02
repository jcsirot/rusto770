//! A window, a keyboard, and the machine running at its own speed.
//!
//! No machine behaviour lives here: timing, the keyboard matrix and what a
//! peripheral does belong in `to7-core`. What this crate holds is arithmetic
//! or data, tested without a display: fitting a picture into a window,
//! [`scale`]; when the next frame is due, [`pace`]; turning a host key into a
//! matrix key, [`keymap`]; the cassette deck, [`transport`]; where save states
//! are kept and which slots hold one, [`states`]; the buffer and filter
//! between the machine's samples and the sound card, [`audio`]; the
//! confirmations written over the picture, [`osd`]; where a screenshot goes and
//! what it is called, [`files`]; the text the program says about itself,
//! [`about`]; and the ROMs it carries, [`bundled`].
//!
//! The window, the event pump, the sound card, the menu and the notifications
//! are in the binary and are not tested. The design notes are in
//! `docs/to7-desktop.md`.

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
