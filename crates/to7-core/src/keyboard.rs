//! The 8 x 8 key matrix, and the one wire that reads it.
//!
//! The system PIA drives a row select on port B's three low bits and reads the
//! selected row back on port A.
//!
//! * The matrix is active low: an unpressed row reads `$FF`.
//! * The row is inverted: MAME reads `m_io_keyboard[7 - (b_output & 7)]`.
//! * [`KEYS`] gives each key its row and bit.
//!
//! [`KEYS`] carries a [`Source`] per key: `Measured` for the keys compared against
//! MAME by `to7-dev-tools`' keyboard probe (`to7_dev_tools::probe`), `Transcribed`
//! for the rest, taken from MAME's `INPUT_PORTS` for `to7_keyboard`. One line per
//! key, in MAME's row and bit order.
//!
//! The design notes are in `docs/to7-core.md`.

/// What an unpressed row drives onto port A.
///
/// The matrix is active low — MAME's `KEY` macro is `IP_ACTIVE_LOW` — so a row
/// with nothing pressed is all ones and a pressed key pulls its bit down.
/// **Measured**, on four keys in four rows: see [`Source::Measured`].
pub const IDLE: u8 = 0xFF;

/// How many rows there are, and how many bits in each.
pub const ROWS: usize = 8;

/// Where a line of [`KEYS`] comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A key held on both machines, scanned by the keyboard probe, and found
    /// in the same row and bit on each.
    Measured,
    /// Transcribed from MAME's `to7_keyboard` `INPUT_PORTS`, not independently
    /// checked.
    Transcribed,
}

/// Every key on the TO7/70's keyboard.
///
/// Named after what is printed on it. The digits carry a `D`, and the
/// punctuation keys are named after their unshifted legend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Shift,
    Control,
    Stop,
    Clear,
    Enter,
    Accent,
    Space,
    Delete,
    Insert,
    Home,
    Up,
    Down,
    Left,
    Right,
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    D0,
    D1,
    D2,
    D3,
    D4,
    D5,
    D6,
    D7,
    D8,
    D9,
    /// `. >`
    Period,
    /// `, <`
    Comma,
    /// `/ ?`
    Slash,
    /// `* :`
    Star,
    /// `+ ;`
    Plus,
    /// `- =`
    Minus,
    /// `@` and the up arrow above it.
    At,
}

/// One key: where it is in the matrix, what to call it, and where that claim
/// comes from.
#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub key: Key,
    /// Which of MAME's `keyboard.N` ports holds it. The machine selects this row
    /// by driving `7 - row`. See [`Keyboard::row`].
    pub row: u8,
    /// Which bit of port A it pulls low.
    pub bit: u8,
    /// The name a tool takes on a command line, lower case and without
    /// spaces.
    pub name: &'static str,
    pub source: Source,
}

impl Entry {
    /// One line of the table.
    const fn new(key: Key, row: u8, bit: u8, name: &'static str, source: Source) -> Self {
        Self {
            key,
            row,
            bit,
            name,
            source,
        }
    }
}

use Source::{Measured, Transcribed};

/// The whole matrix, one line per key, in MAME's row and bit order.
///
/// Read down the `keyboard.0` to `keyboard.7` blocks of MAME's `to7_keyboard`.
/// `keyboard.0` holds one key; its other seven bits are `IPT_UNUSED`.
pub const KEYS: [Entry; 57] = [
    // keyboard.0 — one key, and seven bits MAME marks unused.
    Entry::new(Key::Shift, 0, 0, "shift", Measured),
    // keyboard.1
    Entry::new(Key::W, 1, 0, "w", Transcribed),
    Entry::new(Key::Up, 1, 1, "up", Transcribed),
    Entry::new(Key::C, 1, 2, "c", Transcribed),
    Entry::new(Key::Clear, 1, 3, "clear", Transcribed),
    Entry::new(Key::Enter, 1, 4, "enter", Transcribed),
    Entry::new(Key::Control, 1, 5, "control", Transcribed),
    Entry::new(Key::Accent, 1, 6, "accent", Transcribed),
    Entry::new(Key::Stop, 1, 7, "stop", Transcribed),
    // keyboard.2
    Entry::new(Key::X, 2, 0, "x", Transcribed),
    Entry::new(Key::Left, 2, 1, "left", Transcribed),
    Entry::new(Key::V, 2, 2, "v", Transcribed),
    Entry::new(Key::Q, 2, 3, "q", Transcribed),
    Entry::new(Key::Star, 2, 4, "star", Transcribed),
    Entry::new(Key::A, 2, 5, "a", Transcribed),
    Entry::new(Key::Plus, 2, 6, "plus", Transcribed),
    Entry::new(Key::D1, 2, 7, "1", Measured),
    // keyboard.3
    Entry::new(Key::Space, 3, 0, "space", Transcribed),
    Entry::new(Key::Down, 3, 1, "down", Transcribed),
    Entry::new(Key::B, 3, 2, "b", Transcribed),
    Entry::new(Key::S, 3, 3, "s", Transcribed),
    Entry::new(Key::Slash, 3, 4, "slash", Transcribed),
    Entry::new(Key::Z, 3, 5, "z", Transcribed),
    Entry::new(Key::Minus, 3, 6, "minus", Transcribed),
    Entry::new(Key::D2, 3, 7, "2", Transcribed),
    // keyboard.4
    Entry::new(Key::At, 4, 0, "at", Transcribed),
    Entry::new(Key::Right, 4, 1, "right", Transcribed),
    Entry::new(Key::M, 4, 2, "m", Transcribed),
    Entry::new(Key::D, 4, 3, "d", Transcribed),
    Entry::new(Key::P, 4, 4, "p", Transcribed),
    Entry::new(Key::E, 4, 5, "e", Measured),
    Entry::new(Key::D0, 4, 6, "0", Transcribed),
    Entry::new(Key::D3, 4, 7, "3", Transcribed),
    // keyboard.5
    Entry::new(Key::Period, 5, 0, "period", Transcribed),
    Entry::new(Key::Home, 5, 1, "home", Transcribed),
    Entry::new(Key::L, 5, 2, "l", Transcribed),
    Entry::new(Key::F, 5, 3, "f", Transcribed),
    Entry::new(Key::O, 5, 4, "o", Transcribed),
    Entry::new(Key::R, 5, 5, "r", Transcribed),
    Entry::new(Key::D9, 5, 6, "9", Transcribed),
    Entry::new(Key::D4, 5, 7, "4", Transcribed),
    // keyboard.6
    Entry::new(Key::Comma, 6, 0, "comma", Transcribed),
    Entry::new(Key::Insert, 6, 1, "insert", Transcribed),
    Entry::new(Key::K, 6, 2, "k", Transcribed),
    Entry::new(Key::G, 6, 3, "g", Transcribed),
    Entry::new(Key::I, 6, 4, "i", Transcribed),
    Entry::new(Key::T, 6, 5, "t", Transcribed),
    Entry::new(Key::D8, 6, 6, "8", Transcribed),
    Entry::new(Key::D5, 6, 7, "5", Transcribed),
    // keyboard.7
    Entry::new(Key::N, 7, 0, "n", Measured),
    Entry::new(Key::Delete, 7, 1, "delete", Transcribed),
    Entry::new(Key::J, 7, 2, "j", Transcribed),
    Entry::new(Key::H, 7, 3, "h", Transcribed),
    Entry::new(Key::U, 7, 4, "u", Transcribed),
    Entry::new(Key::Y, 7, 5, "y", Transcribed),
    Entry::new(Key::D7, 7, 6, "7", Transcribed),
    Entry::new(Key::D6, 7, 7, "6", Transcribed),
];

impl Key {
    /// Where this key is in the matrix.
    ///
    /// # Panics
    ///
    /// Never: [`KEYS`] holds every variant, and a test says so.
    #[must_use]
    pub fn entry(self) -> &'static Entry {
        KEYS.iter()
            .find(|e| e.key == self)
            .expect("every Key has a line in KEYS")
    }

    /// The name a command line uses.
    #[must_use]
    pub fn name(self) -> &'static str {
        self.entry().name
    }

    /// The key `name` denotes, case-insensitively.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        KEYS.iter().find(|e| e.name == name).map(|e| e.key)
    }
}

/// Which keys are down.
///
/// Eight bytes, one per row, each holding what that row drives onto port A —
/// so a read is a lookup and nothing has to be recomputed. The inversion
/// between the selection and the row lives in [`Keyboard::row`] and nowhere
/// else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Keyboard {
    rows: [u8; ROWS],
}

impl Default for Keyboard {
    fn default() -> Self {
        Self::new()
    }
}

impl Keyboard {
    /// A keyboard with nothing pressed.
    #[must_use]
    pub const fn new() -> Self {
        Self { rows: [IDLE; ROWS] }
    }

    /// Presses or releases one key.
    ///
    /// Idempotent: pressing a key that is already down changes nothing, which
    /// is what a level-sensitive matrix does.
    pub fn set(&mut self, key: Key, pressed: bool) {
        let entry = key.entry();
        let mask = 1u8 << entry.bit;
        let row = &mut self.rows[entry.row as usize];
        if pressed {
            *row &= !mask;
        } else {
            *row |= mask;
        }
    }

    /// Whether a key is down.
    #[must_use]
    pub fn pressed(&self, key: Key) -> bool {
        let entry = key.entry();
        self.rows[entry.row as usize] & (1 << entry.bit) == 0
    }

    /// Releases everything.
    pub fn release_all(&mut self) {
        self.rows = [IDLE; ROWS];
    }

    /// What port A reads while port B drives `select`.
    ///
    /// MAME's `to770_sys_porta_in` is `m_io_keyboard[7 - (b_output & 7)]`, so
    /// selection 5 answers with row 2. The inversion is applied here only. (The
    /// TO7 ANDs together every row whose select bit is low; this is the /70.)
    #[must_use]
    pub const fn row(&self, select: u8) -> u8 {
        self.rows[(7 - (select & 7)) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every variant has a line, and no line is repeated: the table is the
    /// only place a key's position is written down, so a duplicate would make
    /// one of the two unreachable in silence.
    #[test]
    fn every_key_appears_exactly_once() {
        for entry in &KEYS {
            let same: Vec<_> = KEYS.iter().filter(|e| e.key == entry.key).collect();
            assert_eq!(
                same.len(),
                1,
                "{:?} appears {} times",
                entry.key,
                same.len()
            );
        }
    }

    /// No two keys share a position, and every position is inside the matrix.
    #[test]
    fn no_two_keys_share_a_row_and_a_bit() {
        for entry in &KEYS {
            assert!(entry.row < 8, "{:?}: row {}", entry.key, entry.row);
            assert!(entry.bit < 8, "{:?}: bit {}", entry.key, entry.bit);
            let same = KEYS
                .iter()
                .filter(|e| e.row == entry.row && e.bit == entry.bit)
                .count();
            assert_eq!(
                same, 1,
                "{:?} shares its position with another key",
                entry.key
            );
        }
    }

    /// Names are what a command line carries, so two keys answering to one
    /// name would silently pick whichever comes first.
    #[test]
    fn names_are_unique_and_lower_case() {
        for entry in &KEYS {
            assert_eq!(entry.name, entry.name.to_ascii_lowercase());
            assert_eq!(KEYS.iter().filter(|e| e.name == entry.name).count(), 1);
            assert_eq!(Key::from_name(entry.name), Some(entry.key));
        }
        assert_eq!(Key::from_name("SHIFT"), Some(Key::Shift));
        assert_eq!(Key::from_name("f13"), None);
    }

    #[test]
    fn nothing_pressed_reads_idle_on_every_row() {
        let kbd = Keyboard::new();
        for select in 0..8 {
            assert_eq!(kbd.row(select), IDLE, "selection {select}");
        }
    }

    /// The measured keys, at the positions the probe found them: `1` in row 2
    /// answering selection 5, `N` at one end of the matrix and `Shift` at the
    /// other.
    #[test]
    fn a_pressed_key_appears_in_one_row_and_one_bit_and_nowhere_else() {
        for (key, select, expected) in [
            (Key::D1, 5, 0x7F),
            (Key::E, 3, 0xDF),
            (Key::N, 0, 0xFE),
            (Key::Shift, 7, 0xFE),
        ] {
            let mut kbd = Keyboard::new();
            kbd.set(key, true);
            for s in 0..8 {
                let want = if s == select { expected } else { IDLE };
                assert_eq!(kbd.row(s), want, "{key:?} down, selection {s}");
            }
        }
    }

    /// The selection and the row it answers with sum to seven.
    #[test]
    fn selection_and_row_count_from_opposite_ends() {
        for entry in &KEYS {
            let mut kbd = Keyboard::new();
            kbd.set(entry.key, true);
            let select = 7 - entry.row;
            assert_eq!(
                kbd.row(select),
                IDLE & !(1 << entry.bit),
                "{:?} is in row {} and should answer selection {select}",
                entry.key,
                entry.row
            );
        }
    }

    /// Only the three low bits select. The other five carry the RAM bank's
    /// business and must not reach the matrix.
    #[test]
    fn only_the_three_low_bits_of_the_selection_are_read() {
        let mut kbd = Keyboard::new();
        kbd.set(Key::D1, true);
        assert_eq!(kbd.row(0x05), 0x7F);
        assert_eq!(kbd.row(0xFD), 0x7F, "$F8 of the selection is not ours");
    }

    #[test]
    fn two_keys_in_one_row_both_appear() {
        let mut kbd = Keyboard::new();
        // `A` is bit 5 of row 2 and `1` is bit 7 of the same row.
        kbd.set(Key::A, true);
        kbd.set(Key::D1, true);
        assert_eq!(kbd.row(5), 0x5F);
        assert!(kbd.pressed(Key::A) && kbd.pressed(Key::D1));
    }

    #[test]
    fn releasing_one_key_leaves_the_other_down() {
        let mut kbd = Keyboard::new();
        kbd.set(Key::A, true);
        kbd.set(Key::D1, true);
        kbd.set(Key::A, false);
        assert_eq!(kbd.row(5), 0x7F);
        assert!(!kbd.pressed(Key::A));

        kbd.release_all();
        assert_eq!(kbd.row(5), IDLE);
    }

    /// Pressing twice is pressing once: the matrix carries a level, not an
    /// event.
    #[test]
    fn pressing_a_key_twice_changes_nothing() {
        let mut kbd = Keyboard::new();
        kbd.set(Key::Stop, true);
        let once = kbd.row(6);
        kbd.set(Key::Stop, true);
        assert_eq!(kbd.row(6), once);
    }

    /// What the probe measured, written down where a change to the table
    /// would trip over it.
    #[test]
    fn the_four_measured_keys_are_the_four_that_were_measured() {
        let measured: Vec<Key> = KEYS
            .iter()
            .filter(|e| e.source == Measured)
            .map(|e| e.key)
            .collect();
        assert_eq!(measured, vec![Key::Shift, Key::D1, Key::E, Key::N]);
    }
}
