//! Host keys to matrix keys, as a table.
//!
//! # The argument this does not settle
//!
//! Two philosophies, and they disagree:
//!
//! - **positional** — the key in that place on the host is the key in that
//!   place on the Thomson. What games want, because a game reads where your
//!   fingers are.
//! - **symbolic** — the key that produces `A` is the Thomson `A`. What typing
//!   BASIC wants, because typing is about characters.
//!
//! Neither wins outright, so neither is baked into code. The mapping is
//! [`MAPPINGS`], one line per host key, in the same shape as `m6809`'s opcode
//! tables and `to7-core`'s keyboard matrix: **changing it is editing a list,
//! not rewriting a function.** A positional table would be a second array
//! beside this one and nothing else would move.
//!
//! **Symbolic is the default**, because the immediate use is typing at a BASIC
//! prompt.
//!
//! # Why the letters appear twice
//!
//! A host reports the character a key produced — `a` on its own, `A` with
//! shift — and both are here, mapping to the same [`Key`]. That is not
//! redundancy: it is what makes *releases* work. A key pressed with shift and
//! released without it arrives as two different characters, and only because
//! both name the same matrix key does the release find what the press put
//! down. A table keyed on one case would leave keys stuck.
//!
//! The host's shift is an ordinary entry ([`Named::Shift`]) and reaches
//! [`Key::Shift`] like anything else, so shifted characters on the Thomson are
//! obtained the way the real machine obtains them: by holding its shift.
//!
//! # An open question, and why it is not settled here
//!
//! On a French AZERTY host the digits need shift; on the TO7/70's own keyboard
//! they do not — `to7-core`'s [`Key`] names each punctuation key after its
//! *unshifted* legend, and the digits have no other. So typing `1` on the host
//! sends the Thomson `1` **and** the Thomson shift, and whether that yields a
//! `1` or the shifted legend of that key is a question about the machine, not
//! about this table.
//!
//! It is deliberately left open rather than guessed at: `CLAUDE.md` forbids
//! inventing machine behaviour, and this project has instruments that can
//! *measure* it — boot BASIC, hold the keys, read the screen. If the answer is
//! that shift must be suppressed for the digit row, the fix is a column in
//! this table.
//!
//! # The keys a modern keyboard does not have
//!
//! `ACC`, `STOP`, `EFF` and `INS` have no host equivalent, so they go
//! somewhere reachable and the crate's `README.md` lists the choices. They are
//! choices, not findings.

use to7_core::Key;

/// A key with a name rather than a character.
///
/// Deliberately a small enum of our own rather than `winit`'s: the table is
/// then testable without a window system, and the windowing crate is a
/// dependency of the event pump alone. The names match `winit`'s `NamedKey`
/// so the adapter is a one-to-one match with nothing to get wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Named {
    Enter,
    Space,
    Backspace,
    Escape,
    Tab,
    F3,
    F11,
    F12,
    Shift,
    Control,
    Home,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    F1,
    F2,
}

/// What the host reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Host {
    /// A character, exactly as the host produced it: the keyboard layout and
    /// the modifiers have already been applied by the time it gets here. That
    /// is what makes the mapping symbolic — this crate never has to know what
    /// layout the host is set to.
    Char(char),
    /// A key that produces no character.
    Named(Named),
}

/// One line of the table.
#[derive(Debug, Clone, Copy)]
pub struct Mapping {
    pub host: Host,
    pub key: Key,
}

impl Mapping {
    const fn character(character: char, key: Key) -> Self {
        Self {
            host: Host::Char(character),
            key,
        }
    }

    const fn named(named: Named, key: Key) -> Self {
        Self {
            host: Host::Named(named),
            key,
        }
    }
}

use Named::{
    ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Backspace, Control, Enter, F1, F2, F3, Home, Shift,
    Space, Tab,
};

/// The host keys the frontend keeps for itself, and which therefore cannot be
/// machine keys.
///
/// Here rather than in the binary because the constraint is the table's: a
/// command that also typed a character would be a nuisance at best, and a
/// reset that also typed one would be worse. `no_reserved_key_is_in_the_table`
/// is what enforces it, and it can only do so against a list it can read.
///
/// `Escape` is the reset, and that one is **not** an arbitrary choice: the
/// TO7/70's RESET is a large button at the top left of the machine, which is
/// where `Escape` sits on a modern keyboard. The reset is the one thing here
/// mapped by position rather than by meaning, and it is mapped to the position
/// the real button is in.
///
/// It costs the Thomson's `STOP` its obvious host key, which moves to `F3` —
/// that one *is* a choice, like the other keys the host does not have.
pub const RESERVED: [Named; 3] = [Named::Escape, Named::F11, Named::F12];

/// The whole mapping, one line per host key.
///
/// Every one of the TO7/70's 57 keys is reachable, and no host key appears
/// twice; `the_table_reaches_every_matrix_key` and
/// `no_host_key_is_claimed_twice` are what keep that true as lines are edited.
pub const MAPPINGS: [Mapping; 84] = [
    // ------------------------------------------------ letters, both cases
    Mapping::character('a', Key::A),
    Mapping::character('A', Key::A),
    Mapping::character('b', Key::B),
    Mapping::character('B', Key::B),
    Mapping::character('c', Key::C),
    Mapping::character('C', Key::C),
    Mapping::character('d', Key::D),
    Mapping::character('D', Key::D),
    Mapping::character('e', Key::E),
    Mapping::character('E', Key::E),
    Mapping::character('f', Key::F),
    Mapping::character('F', Key::F),
    Mapping::character('g', Key::G),
    Mapping::character('G', Key::G),
    Mapping::character('h', Key::H),
    Mapping::character('H', Key::H),
    Mapping::character('i', Key::I),
    Mapping::character('I', Key::I),
    Mapping::character('j', Key::J),
    Mapping::character('J', Key::J),
    Mapping::character('k', Key::K),
    Mapping::character('K', Key::K),
    Mapping::character('l', Key::L),
    Mapping::character('L', Key::L),
    Mapping::character('m', Key::M),
    Mapping::character('M', Key::M),
    Mapping::character('n', Key::N),
    Mapping::character('N', Key::N),
    Mapping::character('o', Key::O),
    Mapping::character('O', Key::O),
    Mapping::character('p', Key::P),
    Mapping::character('P', Key::P),
    Mapping::character('q', Key::Q),
    Mapping::character('Q', Key::Q),
    Mapping::character('r', Key::R),
    Mapping::character('R', Key::R),
    Mapping::character('s', Key::S),
    Mapping::character('S', Key::S),
    Mapping::character('t', Key::T),
    Mapping::character('T', Key::T),
    Mapping::character('u', Key::U),
    Mapping::character('U', Key::U),
    Mapping::character('v', Key::V),
    Mapping::character('V', Key::V),
    Mapping::character('w', Key::W),
    Mapping::character('W', Key::W),
    Mapping::character('x', Key::X),
    Mapping::character('X', Key::X),
    Mapping::character('y', Key::Y),
    Mapping::character('Y', Key::Y),
    Mapping::character('z', Key::Z),
    Mapping::character('Z', Key::Z),
    // ------------------------------------------------ the digit row
    Mapping::character('0', Key::D0),
    Mapping::character('1', Key::D1),
    Mapping::character('2', Key::D2),
    Mapping::character('3', Key::D3),
    Mapping::character('4', Key::D4),
    Mapping::character('5', Key::D5),
    Mapping::character('6', Key::D6),
    Mapping::character('7', Key::D7),
    Mapping::character('8', Key::D8),
    Mapping::character('9', Key::D9),
    // ------------------------------------------------ punctuation
    //
    // The seven keys the Thomson has, named after their unshifted legend —
    // which is what `to7_core::Key` documents. The shifted legends (`:` on
    // `*`, `;` on `+`, `=` on `-`, and so on) are reached by holding shift, as
    // on the machine itself, and are deliberately not separate entries: an
    // entry for `:` would press the Thomson `*` *without* its shift and put
    // the wrong character on the screen.
    Mapping::character('.', Key::Period),
    Mapping::character(',', Key::Comma),
    Mapping::character('/', Key::Slash),
    Mapping::character('*', Key::Star),
    Mapping::character('+', Key::Plus),
    Mapping::character('-', Key::Minus),
    Mapping::character('@', Key::At),
    // ------------------------------------------------ named keys
    Mapping::named(Enter, Key::Enter),
    Mapping::named(Space, Key::Space),
    // Some hosts report the space bar as a character and some as a name;
    // taking both costs one line and saves a bug report.
    Mapping::character(' ', Key::Space),
    Mapping::named(Shift, Key::Shift),
    Mapping::named(Control, Key::Control),
    Mapping::named(ArrowUp, Key::Up),
    Mapping::named(ArrowDown, Key::Down),
    Mapping::named(ArrowLeft, Key::Left),
    Mapping::named(ArrowRight, Key::Right),
    Mapping::named(Home, Key::Home),
    // ------------------------------------------------ the four the host lacks
    //
    // Choices, not findings. `EFF` erases, so it takes the host's erase key;
    // the other four have no obvious counterpart and take whatever is free.
    // `STOP` would have taken Escape, which interrupts, but Escape is the
    // reset — see `RESERVED`.
    Mapping::named(Backspace, Key::Delete),
    Mapping::named(Tab, Key::Insert),
    Mapping::named(F1, Key::Accent),
    Mapping::named(F2, Key::Clear),
    Mapping::named(F3, Key::Stop),
];

/// The matrix key a host key reaches, if it reaches one.
///
/// A linear walk of 84 entries, once per key event: a host cannot press keys
/// fast enough for this to be worth a map, and a table that can be read top to
/// bottom is worth more than the saved microsecond.
#[must_use]
pub fn lookup(host: Host) -> Option<Key> {
    MAPPINGS
        .iter()
        .find(|mapping| mapping.host == host)
        .map(|mapping| mapping.key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Every host key in the table names a key that is really in the matrix.
    ///
    /// `to7_core::KEYS` is the matrix, so this checks the table against the
    /// machine rather than against a copy of itself.
    #[test]
    fn every_mapping_names_a_key_the_matrix_has() {
        for mapping in &MAPPINGS {
            assert!(
                to7_core::keyboard::KEYS
                    .iter()
                    .any(|entry| entry.key == mapping.key),
                "{:?} is not in the matrix",
                mapping.key
            );
        }
    }

    /// No host key is claimed twice. Two lines for one host key would make the
    /// second unreachable, and which one won would depend on the order.
    #[test]
    fn no_host_key_is_claimed_twice() {
        let mut seen = HashSet::new();
        for mapping in &MAPPINGS {
            assert!(
                seen.insert(mapping.host),
                "{:?} is mapped more than once",
                mapping.host
            );
        }
        assert_eq!(seen.len(), MAPPINGS.len());
    }

    /// Every key on the Thomson is reachable from the host. A key nobody can
    /// press is a key the machine may as well not have, and the matrix is
    /// small enough that there is no excuse for leaving one out.
    #[test]
    fn the_table_reaches_every_matrix_key() {
        let reachable: HashSet<Key> = MAPPINGS.iter().map(|mapping| mapping.key).collect();

        let missing: Vec<&str> = to7_core::keyboard::KEYS
            .iter()
            .filter(|entry| !reachable.contains(&entry.key))
            .map(|entry| entry.name)
            .collect();

        assert!(missing.is_empty(), "unreachable: {}", missing.join(", "));
        assert_eq!(reachable.len(), to7_core::keyboard::KEYS.len());
    }

    /// The keys the frontend keeps for itself are not also machine keys.
    ///
    /// A screenshot key that also typed a character would be a nuisance; a
    /// reset key that also typed one would be worse.
    #[test]
    fn no_reserved_key_is_in_the_table() {
        for reserved in RESERVED {
            assert_eq!(
                lookup(Host::Named(reserved)),
                None,
                "{reserved:?} is reserved for the frontend"
            );
        }
    }

    /// Both cases of a letter reach the same matrix key. This is what makes a
    /// key pressed with shift and released without it release cleanly.
    #[test]
    fn both_cases_of_a_letter_are_the_same_matrix_key() {
        for upper in 'A'..='Z' {
            let lower = upper.to_ascii_lowercase();
            assert_eq!(
                lookup(Host::Char(upper)),
                lookup(Host::Char(lower)),
                "{upper} and {lower}"
            );
            assert!(lookup(Host::Char(upper)).is_some());
        }
    }

    #[test]
    fn a_host_key_the_thomson_does_not_have_maps_to_nothing() {
        assert_eq!(lookup(Host::Char('~')), None);
        assert_eq!(lookup(Host::Char('é')), None);
        assert_eq!(lookup(Host::Named(Named::F2)), Some(Key::Clear));
    }

    /// Spot checks, against what `to7-core` calls the key rather than against
    /// this table's own opinion.
    #[test]
    fn the_letters_and_the_digits_land_on_their_own_names() {
        assert_eq!(lookup(Host::Char('a')).map(Key::name), Some("a"));
        assert_eq!(lookup(Host::Char('7')).map(Key::name), Some("7"));
        assert_eq!(
            lookup(Host::Named(Named::Enter)).map(Key::name),
            Some("enter")
        );
    }
}
