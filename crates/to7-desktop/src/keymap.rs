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
//! # The shift is the table's, not the host's
//!
//! A host reports the character a key produced, and on an AZERTY keyboard that
//! character often needed shift to make: `1` is shift and `&`. Passing the
//! host's shift through alongside would press the Thomson's shift too, and the
//! TO7/70's digits are **unshifted** — so `1` would not be `1`.
//!
//! That is not a guess. It was measured, on our own machine running the real
//! BASIC cartridge, because the milestone's own question — does BASIC accept a
//! typed command — is the same question:
//!
//! | held from reset | what the monitor did |
//! |---|---|
//! | `1` | started BASIC |
//! | `1` and shift | ignored it, stayed on the menu |
//!
//! and at the BASIC prompt:
//!
//! | typed | appeared |
//! |---|---|
//! | `P R I N T` | `PRINT` |
//! | shift and `P R I N T` | `PRINT` — shift does nothing to a letter |
//! | `* + - . , /` | `*+-.,/` |
//! | shift and those six | `:;=><?` |
//! | shift and `1` to `9` | `!"#$%&'()` |
//! | shift and `0` | a blank |
//!
//! The punctuation row is worth more than it looks: those are exactly the
//! shifted legends `to7_core::Key` documents, transcribed from MAME's
//! `INPUT_PORTS`. Two independent sources — MAME's port names and BASIC's own
//! output — agreeing about the same six keys.
//!
//! The digit row is where `"`, `(` and `)` live, and there was no way to guess
//! it: the TO7/70 has no key of its own for any of the three, and BASIC cannot
//! be used without them. Nothing but the machine could have said which digit
//! carries which.
//!
//! `CONTROL` is a third possibility and is not one: held with a digit, a
//! letter or a punctuation key it changes nothing about what appears.
//!
//! So every entry carries the shift state the *character* needs, and the
//! host's own shift key is one entry among the rest. A key press asserts the
//! shift state its character requires, which is what makes the mapping
//! symbolic in the only sense that matters: what you type is what appears.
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
    /// on every press, so the host's own shift does not leak through — see the
    /// module documentation.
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
/// Here rather than in the binary because the constraint is the table's: a
/// command that also typed a character would be a nuisance at best, and a
/// reset that also typed one would be worse. `no_reserved_key_is_in_the_table`
/// is what enforces it, and it can only do so against a list it can read.
///
/// It is a short list because the frontend's other commands are on a modifier
/// the machine has no use for, and take nothing away from it. Only the reset
/// costs the machine a key.
///
/// `Escape` is the reset, and that one is **not** an arbitrary choice: the
/// TO7/70's RESET is a large button at the top left of the machine, which is
/// where `Escape` sits on a modern keyboard. The reset is the one thing here
/// mapped by position rather than by meaning, and it is mapped to the position
/// the real button is in.
///
/// It costs the Thomson's `STOP` its obvious host key, which moves to `F3` —
/// that one *is* a choice, like the other keys the host does not have.
pub const RESERVED: [Named; 1] = [Named::Escape];

/// The whole mapping, one line per host key.
///
/// Every one of the TO7/70's 57 keys is reachable, and no host key appears
/// twice; `the_table_reaches_every_matrix_key` and
/// `no_host_key_is_claimed_twice` are what keep that true as lines are edited.
pub const MAPPINGS: [Mapping; 99] = [
    // ------------------------------------------------ letters, both cases
    //
    // Both cases reach the same key with the shift *released*, because shift
    // does nothing to a letter on this machine: `PRINT` and shift-`PRINT` both
    // put `PRINT` on the screen. Having both is still what makes releases
    // work — a key pressed with shift and released without it arrives as two
    // different characters, and only because both name the same matrix key
    // does the release find what the press put down.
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
    // This is the line that was wrong: `1` with shift is not `1`, and the
    // monitor would not start BASIC.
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
    // Where `"`, `(` and `)` come from, which is not a small matter: BASIC
    // cannot be used without them and the TO7/70 has no key of their own.
    // Measured at the prompt, key by key. `0` is the one gap — under shift it
    // emits a blank, so there is nothing to map to it.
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
    // Measured at the BASIC prompt, and the same six MAME's port names give.
    Mapping::shifted('>', Key::Period),
    Mapping::shifted('<', Key::Comma),
    Mapping::shifted('?', Key::Slash),
    Mapping::shifted(':', Key::Star),
    Mapping::shifted(';', Key::Plus),
    Mapping::shifted('=', Key::Minus),
    // ------------------------------------------------ named keys
    Mapping::named(Enter, Key::Enter, Released),
    Mapping::named(Space, Key::Space, Released),
    // Some hosts report the space bar as a character and some as a name;
    // taking both costs one line and saves a bug report.
    Mapping::plain(' ', Key::Space),
    // The host's own shift, so it can be held on its own — for a program that
    // reads the key rather than a character. It does not leak into anything
    // else: every other entry asserts its own shift state.
    Mapping::named(Shift, Key::Shift, Held),
    Mapping::named(Control, Key::Control, Released),
    Mapping::named(ArrowUp, Key::Up, Released),
    Mapping::named(ArrowDown, Key::Down, Released),
    Mapping::named(ArrowLeft, Key::Left, Released),
    Mapping::named(ArrowRight, Key::Right, Released),
    Mapping::named(Home, Key::Home, Released),
    // ------------------------------------------------ the ones the host lacks
    //
    // Choices, not findings. `EFF` erases, so it takes the host's erase key;
    // the other four have no obvious counterpart and take whatever is free.
    // `STOP` would have taken Escape, which interrupts, but Escape is the
    // reset — see `RESERVED`.
    Mapping::named(Backspace, Key::Delete, Released),
    Mapping::named(Tab, Key::Insert, Released),
    Mapping::named(F1, Key::Accent, Released),
    Mapping::named(F2, Key::Clear, Released),
    Mapping::named(F3, Key::Stop, Released),
];

/// The line of the table a host key matches, if it matches one.
///
/// A linear walk of 99 entries, once per key event: a host cannot press keys
/// fast enough for this to be worth a map, and a table that can be read top to
/// bottom is worth more than the saved microsecond.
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
            assert!(
                lookup(Host::Named(reserved)).is_none(),
                "{reserved:?} is reserved for the frontend"
            );
        }
    }

    /// Both cases of a letter reach the same matrix key, with the shift
    /// released either way.
    ///
    /// Released because shift does nothing to a letter on this machine —
    /// measured, see the module documentation — and the same key because that
    /// is what makes a key pressed with shift and released without it release
    /// cleanly.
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

    /// **The one this file exists for.** Every digit reaches the machine with
    /// the shift released.
    ///
    /// On an AZERTY host a digit is made *with* shift, and on the TO7/70 the
    /// digits are unshifted: passing the host's shift through meant `1` was
    /// not `1`, and the monitor would not start BASIC. Measured, not guessed —
    /// see the module documentation for the two runs.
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
    /// twins are not.
    ///
    /// The pairs are `to7_core::Key`'s own documentation, which came from
    /// MAME's port names, and they were seen again on the BASIC prompt. Two
    /// sources, one table.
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

    /// The characters BASIC cannot do without, and where they actually are.
    ///
    /// `"`, `(` and `)` have no key of their own on this machine: they are the
    /// shifted legends of `2`, `8` and `9`, which nothing but the machine
    /// could have said. Measured at the prompt — see the module
    /// documentation.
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

    /// Spot checks, against what `to7-core` calls the key rather than against
    /// this table's own opinion.
    #[test]
    fn the_letters_and_the_digits_land_on_their_own_names() {
        let name = |host| lookup(host).map(|m| m.key).map(Key::name);

        assert_eq!(name(Host::Char('a')), Some("a"));
        assert_eq!(name(Host::Char('7')), Some("7"));
        assert_eq!(name(Host::Named(Named::Enter)), Some("enter"));
    }
}
