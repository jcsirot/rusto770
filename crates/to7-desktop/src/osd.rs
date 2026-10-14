//! Short messages written over the picture for a moment, to say that something
//! the user asked for has happened.
//!
//! # Why
//!
//! Saving a state, loading one and taking a screenshot used to answer with a
//! line on stderr and nothing else. From a terminal that is enough; from the
//! `.app` or the Windows installer there is no terminal, and a key press with
//! no visible effect looks like a key press that did nothing. Failures already
//! have a dialog of their own — see `Emulator::complain` in the binary — so
//! what is said here is that things went **right**, and it goes away by
//! itself after a couple of seconds.
//!
//! # Drawn over the window, never into the machine's frame
//!
//! A message is drawn into the window's buffer **after** `scale::present` has
//! put the picture there, and the machine's `Frame` is never touched. That is
//! not a detail. `to7-core` renders palette indices and stops there; a frame
//! with a message in it would be a frame the machine never produced. And a
//! screenshot reads the frame again from the machine, so a message on screen
//! can never end up in the PNG — including the message that says the
//! screenshot was taken.
//!
//! The letters are scaled by the same integer factor as the picture, so they
//! are made of the same size of pixel as what they sit on, and the text has
//! the machine's own grain rather than a host font's.
//!
//! # The font
//!
//! A bitmap font of its own, in the private `font` module, which is the only
//! code that knows how a glyph is stored. No font dependency, no host font,
//! nothing read from the ROMs: the ROM's character set is the machine's, and
//! where it lives is a fact about the machine that a frontend has no business
//! knowing.

mod font;

use std::time::{Duration, Instant};
use to7_files::savestate::Slot;

/// How long a message stays on screen.
pub const DURATION: Duration = Duration::from_secs(2);

#[derive(Debug, Default)]
pub struct Osd {
    shown: Option<(String, Instant)>,
}

#[must_use]
pub fn saved(slot: Slot) -> String {
    format!("SAVED TO SLOT {}", slot.number())
}

#[must_use]
pub fn loaded(slot: Slot) -> String {
    format!("LOADED SLOT {}", slot.number())
}

#[must_use]
pub fn empty(slot: Slot) -> String {
    format!("SLOT {} IS EMPTY", slot.number())
}

#[must_use]
pub fn screenshot() -> String {
    String::from("SCREENSHOT SAVED")
}

impl Osd {
    /// Puts `text` on screen from `now`, replacing whatever was there.
    pub fn show(&mut self, text: String, now: Instant) {
        self.shown = Some((text, now));
    }

    /// The message to draw at `now`, or `None` once it has been up for
    /// `DURATION` — or if there never was one.
    #[must_use]
    pub fn current(&self, now: Instant) -> Option<&str> {
        if let Some((msg, date)) = &self.shown {
            if now.saturating_duration_since(*date) < DURATION {
                Some(msg.as_str())
            } else {
                None
            }
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every message the emulator can show, for every slot, is made of
    /// characters the font has. The font is a small subset on purpose, and a
    /// message with a character outside it would show a gap on screen and say
    /// nothing anywhere else: the binary that shows it has no tests.
    #[test]
    fn every_message_can_be_drawn() {
        let messages = Slot::all()
            .flat_map(|slot| [saved(slot), loaded(slot), empty(slot)])
            .chain([screenshot()]);
        for message in messages {
            for c in message.chars() {
                assert!(font::glyph(c).is_some(), "{c:?} in {message:?}");
            }
        }
    }

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn nothing_is_shown_before_the_first_message() {
        let osd = Osd::default();
        assert_eq!(osd.current(Instant::now()), None);
    }

    #[test]
    fn a_message_is_shown_from_the_moment_it_is_given() {
        let t0 = Instant::now();
        let mut osd = Osd::default();
        osd.show(screenshot(), t0);
        assert_eq!(osd.current(t0), Some("SCREENSHOT SAVED"));
    }

    /// The boundary, from both sides: still up a millisecond before
    /// `DURATION`, gone at `DURATION` exactly.
    #[test]
    fn a_message_lasts_exactly_its_duration() {
        let t0 = Instant::now();
        let mut osd = Osd::default();
        osd.show(screenshot(), t0);
        assert_eq!(osd.current(t0 + (DURATION - MS)), Some("SCREENSHOT SAVED"));
        assert_eq!(osd.current(t0 + DURATION), None);
        assert_eq!(osd.current(t0 + DURATION * 10), None);
    }

    /// Saving twice in a row shows the second message for its full duration,
    /// not for what was left of the first one's.
    #[test]
    fn a_new_message_replaces_the_old_one_and_restarts_the_clock() {
        let slot = Slot::new(3).expect("3 is a slot");
        let t0 = Instant::now();
        let t1 = t0 + DURATION * 3 / 4;
        let mut osd = Osd::default();
        osd.show(saved(slot), t0);
        osd.show(loaded(slot), t1);

        assert_eq!(osd.current(t1), Some("LOADED SLOT 3"));
        // Past the first message's end, inside the second's.
        assert_eq!(osd.current(t0 + DURATION), Some("LOADED SLOT 3"));
        assert_eq!(osd.current(t1 + (DURATION - MS)), Some("LOADED SLOT 3"));
        assert_eq!(osd.current(t1 + DURATION), None);
    }

    /// A `now` from before the message — which nothing should pass, but a
    /// clumsy caller could — shows it rather than panicking.
    #[test]
    fn a_time_before_the_message_does_not_panic() {
        let before = Instant::now();
        let t0 = before + MS;
        let mut osd = Osd::default();
        osd.show(screenshot(), t0);
        assert_eq!(osd.current(before), Some("SCREENSHOT SAVED"));
    }
}
