//! Host keys to matrix keys, as a table.
//!
//! The mapping is [`MAPPINGS`], one line per host key, and symbolic: the key
//! that produces `A` is the Thomson `A`. A host reports the character a key
//! produced, so the letters appear in both cases, both naming the same
//! [`Key`], and every entry carries the shift state its *character* needs on
//! the Thomson ([`Modifier`]); the host's own shift is an ordinary entry
//! ([`Named::Shift`]). `ACC`, `STOP`, `EFF` and `INS` have no host equivalent
//! and the crate's `README.md` lists where they went. The reasoning, and the
//! measurements behind the shifted legends, are in `docs/to7-desktop.md` and
//! `docs/verification.md`.

use to7_core::Key;

/// A key with a name rather than a character.
///
/// A small enum of this crate's own; the names match `winit`'s `NamedKey`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Named {
    Enter,
    Space,
    Backspace,
    Escape,
    Tab,
    F3,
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
    /// the modifiers have already been applied.
    Char(char),
    /// A key that produces no character.
    Named(Named),
}

/// What the Thomson's shift must be doing for this entry to produce what the
/// host key produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modifier {
    /// Shift up. Everything with an unshifted legend: the letters, the digits,
    /// and `. , / * + - @`.
    Released,
    /// Shift down. The six shifted legends, and the shift key itself.
    Held,
}

/// One line of the table.
#[derive(Debug, Clone, Copy)]
pub struct Mapping {
    pub host: Host,
    pub key: Key,
    /// What the Thomson's shift must be for this to come out right. Asserted
    /// on every press.
    pub shift: Modifier,
}

impl Mapping {
    /// A character that needs no shift on the Thomson.
    const fn plain(character: char, key: Key) -> Self {
        Self {
            host: Host::Char(character),
            key,
            shift: Modifier::Released,
        }
    }

    /// A character that is a key's shifted legend.
    const fn shifted(character: char, key: Key) -> Self {
        Self {
            host: Host::Char(character),
            key,
            shift: Modifier::Held,
        }
    }

    const fn named(named: Named, key: Key, shift: Modifier) -> Self {
        Self {
            host: Host::Named(named),
            key,
            shift,
        }
    }
}

use Modifier::{Held, Released};
use Named::{
    ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Backspace, Control, Enter, F1, F2, F3, Home, Shift,
    Space, Tab,
};

/// The host keys the frontend keeps for itself, and which therefore cannot be
/// machine keys.
///
/// `no_reserved_key_is_in_the_table` is what enforces it. `Escape` is the
/// reset, where the TO7/70's RESET button is; `STOP` moves to `F3`.
pub const RESERVED: [Named; 1] = [Named::Escape];

/// The whole mapping, one line per host key.
///
/// Every one of the TO7/70's 57 keys is reachable, and no host key appears
/// twice; `the_table_reaches_every_matrix_key` and
/// `no_host_key_is_claimed_twice` are what keep that true as lines are edited.
pub const MAPPINGS: [Mapping; 99] = [
    // ------------------------------------------------ letters, both cases
    //
    // Both cases reach the same key with the shift *released*: shift does
    // nothing to a letter on this machine.
    Mapping::plain('a', Key::A),
    Mapping::plain('A', Key::A),
    Mapping::plain('b', Key::B),
    Mapping::plain('B', Key::B),
    Mapping::plain('c', Key::C),
    Mapping::plain('C', Key::C),
    Mapping::plain('d', Key::D),
    Mapping::plain('D', Key::D),
    Mapping::plain('e', Key::E),
    Mapping::plain('E', Key::E),
    Mapping::plain('f', Key::F),
    Mapping::plain('F', Key::F),
    Mapping::plain('g', Key::G),
    Mapping::plain('G', Key::G),
    Mapping::plain('h', Key::H),
    Mapping::plain('H', Key::H),
    Mapping::plain('i', Key::I),
    Mapping::plain('I', Key::I),
    Mapping::plain('j', Key::J),
    Mapping::plain('J', Key::J),
    Mapping::plain('k', Key::K),
    Mapping::plain('K', Key::K),
    Mapping::plain('l', Key::L),
    Mapping::plain('L', Key::L),
    Mapping::plain('m', Key::M),
    Mapping::plain('M', Key::M),
    Mapping::plain('n', Key::N),
    Mapping::plain('N', Key::N),
    Mapping::plain('o', Key::O),
    Mapping::plain('O', Key::O),
    Mapping::plain('p', Key::P),
    Mapping::plain('P', Key::P),
    Mapping::plain('q', Key::Q),
    Mapping::plain('Q', Key::Q),
    Mapping::plain('r', Key::R),
    Mapping::plain('R', Key::R),
    Mapping::plain('s', Key::S),
    Mapping::plain('S', Key::S),
    Mapping::plain('t', Key::T),
    Mapping::plain('T', Key::T),
    Mapping::plain('u', Key::U),
    Mapping::plain('U', Key::U),
    Mapping::plain('v', Key::V),
    Mapping::plain('V', Key::V),
    Mapping::plain('w', Key::W),
    Mapping::plain('W', Key::W),
    Mapping::plain('x', Key::X),
    Mapping::plain('X', Key::X),
    Mapping::plain('y', Key::Y),
    Mapping::plain('Y', Key::Y),
    Mapping::plain('z', Key::Z),
    Mapping::plain('Z', Key::Z),
    // ------------------------------------------------ the digit row
    //
    // Unshifted on the TO7/70, whatever the host needed to make the character.
    Mapping::plain('0', Key::D0),
    Mapping::plain('1', Key::D1),
    Mapping::plain('2', Key::D2),
    Mapping::plain('3', Key::D3),
    Mapping::plain('4', Key::D4),
    Mapping::plain('5', Key::D5),
    Mapping::plain('6', Key::D6),
    Mapping::plain('7', Key::D7),
    Mapping::plain('8', Key::D8),
    Mapping::plain('9', Key::D9),
    // ------------------------------------------------ punctuation, unshifted
    Mapping::plain('.', Key::Period),
    Mapping::plain(',', Key::Comma),
    Mapping::plain('/', Key::Slash),
    Mapping::plain('*', Key::Star),
    Mapping::plain('+', Key::Plus),
    Mapping::plain('-', Key::Minus),
    Mapping::plain('@', Key::At),
    // ------------------------------------------------ the digit row shifted
    //
    // Measured at the BASIC prompt, key by key. `0` is the one gap: under
    // shift it emits a blank.
    Mapping::shifted('!', Key::D1),
    Mapping::shifted('"', Key::D2),
    Mapping::shifted('#', Key::D3),
    Mapping::shifted('$', Key::D4),
    Mapping::shifted('%', Key::D5),
    Mapping::shifted('&', Key::D6),
    Mapping::shifted('\'', Key::D7),
    Mapping::shifted('(', Key::D8),
    Mapping::shifted(')', Key::D9),
    // ------------------------------------------------ and the punctuation's
    //
    // Measured at the BASIC prompt; MAME's port names agree on the same six.
    Mapping::shifted('>', Key::Period),
    Mapping::shifted('<', Key::Comma),
    Mapping::shifted('?', Key::Slash),
    Mapping::shifted(':', Key::Star),
    Mapping::shifted(';', Key::Plus),
    Mapping::shifted('=', Key::Minus),
    // ------------------------------------------------ named keys
    Mapping::named(Enter, Key::Enter, Released),
    Mapping::named(Space, Key::Space, Released),
    // Some hosts report the space bar as a character and some as a name.
    Mapping::plain(' ', Key::Space),
    // The host's own shift, so it can be held on its own.
    Mapping::named(Shift, Key::Shift, Held),
    Mapping::named(Control, Key::Control, Released),
    Mapping::named(ArrowUp, Key::Up, Released),
    Mapping::named(ArrowDown, Key::Down, Released),
    Mapping::named(ArrowLeft, Key::Left, Released),
    Mapping::named(ArrowRight, Key::Right, Released),
    Mapping::named(Home, Key::Home, Released),
    // ------------------------------------------------ the ones the host lacks
    //
    // Choices, not findings. `STOP` is not on Escape: see `RESERVED`.
    Mapping::named(Backspace, Key::Delete, Released),
    Mapping::named(Tab, Key::Insert, Released),
    Mapping::named(F1, Key::Accent, Released),
    Mapping::named(F2, Key::Clear, Released),
    Mapping::named(F3, Key::Stop, Released),
];

/// The line of the table a host key matches, if it matches one.
///
/// A linear walk of the table, once per key event.
#[must_use]
pub fn lookup(host: Host) -> Option<Mapping> {
    MAPPINGS
        .iter()
        .copied()
        .find(|mapping| mapping.host == host)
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

    /// No host key is claimed twice.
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

    /// Every key on the Thomson is reachable from the host.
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
    #[test]
    fn no_reserved_key_is_in_the_table() {
        for reserved in RESERVED {
            assert!(
                lookup(Host::Named(reserved)).is_none(),
                "{reserved:?} is reserved for the frontend"
            );
        }
    }

    /// Both cases of a letter reach the same matrix key, with the shift
    /// released either way. Shift does nothing to a letter on this machine
    /// (measured; see `docs/verification.md`).
    #[test]
    fn both_cases_of_a_letter_are_the_same_key_and_neither_needs_shift() {
        for upper in 'A'..='Z' {
            let lower = upper.to_ascii_lowercase();
            let (a, b) = (
                lookup(Host::Char(upper)).expect("an upper-case letter"),
                lookup(Host::Char(lower)).expect("a lower-case letter"),
            );

            assert_eq!(a.key, b.key, "{upper} and {lower}");
            assert_eq!(a.shift, Modifier::Released, "{upper}");
            assert_eq!(b.shift, Modifier::Released, "{lower}");
        }
    }

    /// Every digit reaches the machine with the shift released, whatever the
    /// host needed to make it (measured; see `docs/verification.md`).
    #[test]
    fn no_digit_needs_the_shift() {
        for digit in '0'..='9' {
            let mapping = lookup(Host::Char(digit)).expect("a digit");

            assert_eq!(
                mapping.shift,
                Modifier::Released,
                "{digit} must reach the machine with the shift up"
            );
        }
    }

    /// The six shifted legends are the shifted legends, and their unshifted
    /// twins are not. The pairs are `to7_core::Key`'s own documentation.
    #[test]
    fn the_shifted_legends_hold_the_shift_and_their_twins_do_not() {
        for (plain, shifted, key) in [
            ('.', '>', Key::Period),
            (',', '<', Key::Comma),
            ('/', '?', Key::Slash),
            ('*', ':', Key::Star),
            ('+', ';', Key::Plus),
            ('-', '=', Key::Minus),
        ] {
            let up = lookup(Host::Char(plain)).expect("the unshifted legend");
            let down = lookup(Host::Char(shifted)).expect("the shifted legend");

            assert_eq!((up.key, up.shift), (key, Modifier::Released), "{plain}");
            assert_eq!((down.key, down.shift), (key, Modifier::Held), "{shifted}");
        }
    }

    /// `"`, `(` and `)` have no key of their own on this machine: they are the
    /// shifted legends of `2`, `8` and `9` (measured; see
    /// `docs/verification.md`).
    #[test]
    fn the_shifted_digits_are_where_the_string_punctuation_lives() {
        for (character, key) in [
            ('!', Key::D1),
            ('"', Key::D2),
            ('#', Key::D3),
            ('$', Key::D4),
            ('%', Key::D5),
            ('&', Key::D6),
            ('\'', Key::D7),
            ('(', Key::D8),
            (')', Key::D9),
        ] {
            let mapping = lookup(Host::Char(character)).expect("a shifted digit");

            assert_eq!(mapping.key, key, "{character}");
            assert_eq!(mapping.shift, Modifier::Held, "{character}");
        }
    }

    #[test]
    fn a_host_key_the_thomson_does_not_have_maps_to_nothing() {
        assert!(lookup(Host::Char('~')).is_none());
        assert!(lookup(Host::Char('é')).is_none());
        assert_eq!(
            lookup(Host::Named(Named::F2)).map(|m| m.key),
            Some(Key::Clear)
        );
    }

    /// Spot checks against what `to7-core` calls the key.
    #[test]
    fn the_letters_and_the_digits_land_on_their_own_names() {
        let name = |host| lookup(host).map(|m| m.key).map(Key::name);

        assert_eq!(name(Host::Char('a')), Some("a"));
        assert_eq!(name(Host::Char('7')), Some("7"));
        assert_eq!(name(Host::Named(Named::Enter)), Some("enter"));
    }
}
