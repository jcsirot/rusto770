//! The opcode table, read backwards.
//!
//! `m6809` maps an opcode to what it means. The assembler needs the other
//! direction, so this module scans the three tables once and builds the
//! reverse index.
//!
//! The consequence is deliberate: **the assembler can only emit instructions
//! the emulator implements.** A mnemonic the dispatcher does not have is an
//! unknown word here rather than a byte that traps at run time, and the day it
//! reaches the dispatcher the assembler gains it for free — which is how the
//! 16-bit block, the read-modify-write block and `MUL` all arrived here
//! without a line of this file changing.
//!
//! The one thing that does not come across is an **alias**. `m6809` runs
//! eleven undocumented encodings of instructions it already has — `$01` is
//! `NEG` direct, the same as `$00`, and `m6809::opcodes::ALIASES` says why.
//! Read backwards they would make the index ambiguous: two opcodes for one
//! (mnemonic, mode), and whichever the loop met last would be what `NEG <$20`
//! assembled to. They are skipped, so **the assembler emits the documented
//! encoding and only that**. It is the right way round — an assembler exists
//! to write ordinary programs, and a disassembler still reads `$01` back as
//! `NEG` because that is the entry `m6809`'s table carries.

use std::collections::HashMap;
use std::sync::OnceLock;

use m6809::opcodes::ALIASES;
use m6809::{AddrMode, Mnemonic, OPCODES, OPCODES_PAGE2, OPCODES_PAGE3, Page};

/// Where an instruction lives: which page, and the opcode within it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Encoding {
    pub page: Page,
    pub opcode: u8,
}

impl Encoding {
    /// The bytes that select this instruction, prefix included.
    #[must_use]
    pub fn opcode_bytes(self) -> Vec<u8> {
        match self.page {
            Page::One => vec![self.opcode],
            Page::Two => vec![0x10, self.opcode],
            Page::Three => vec![0x11, self.opcode],
        }
    }

    /// How many bytes [`Self::opcode_bytes`] returns.
    #[must_use]
    pub const fn len(self) -> u16 {
        match self.page {
            Page::One => 1,
            Page::Two | Page::Three => 2,
        }
    }
}

/// The reverse index over the three opcode pages.
#[derive(Debug)]
pub struct Table {
    by_name: HashMap<&'static str, Mnemonic>,
    /// Keyed by spelling and mode, because neither [`Mnemonic`] nor
    /// [`AddrMode`] implements `Hash` and `m6809` is not ours to change.
    encodings: HashMap<(&'static str, u8), Encoding>,
    modes: HashMap<&'static str, Vec<AddrMode>>,
}

impl Table {
    /// The one instance, built on first use.
    pub fn get() -> &'static Self {
        static TABLE: OnceLock<Table> = OnceLock::new();
        TABLE.get_or_init(Self::build)
    }

    fn build() -> Self {
        let mut by_name = HashMap::new();
        let mut encodings = HashMap::new();
        let mut modes: HashMap<&'static str, Vec<AddrMode>> = HashMap::new();

        let pages = [
            (Page::One, &OPCODES),
            (Page::Two, &OPCODES_PAGE2),
            (Page::Three, &OPCODES_PAGE3),
        ];
        for (page, table) in pages {
            for (opcode, info) in table.iter().enumerate() {
                let Some(name) = info.mnemonic.name() else {
                    continue; // Illegal and Prefix are not instructions.
                };
                let opcode = opcode as u8;
                if page == Page::One && ALIASES.iter().any(|&(alias, _)| alias == opcode) {
                    continue; // A second encoding of something already here.
                }
                by_name.insert(name, info.mnemonic);
                encodings.insert((name, mode_key(info.mode)), Encoding { page, opcode });
                modes.entry(name).or_default().push(info.mode);
            }
        }
        for list in modes.values_mut() {
            list.sort_unstable_by_key(|m| mode_key(*m));
            list.dedup_by_key(|m| mode_key(*m));
        }

        Self {
            by_name,
            encodings,
            modes,
        }
    }

    /// Looks a mnemonic up by its spelling. `name` must already be uppercase.
    #[must_use]
    pub fn mnemonic(&self, name: &str) -> Option<Mnemonic> {
        self.by_name.get(name).copied()
    }

    /// The encoding of one mnemonic in one addressing mode, if it has one.
    #[must_use]
    pub fn encoding(&self, mnemonic: Mnemonic, mode: AddrMode) -> Option<Encoding> {
        let name = mnemonic.name()?;
        self.encodings.get(&(name, mode_key(mode))).copied()
    }

    /// Every mode a mnemonic has, for the "no such form" error message.
    #[must_use]
    pub fn modes(&self, mnemonic: Mnemonic) -> &[AddrMode] {
        mnemonic
            .name()
            .and_then(|name| self.modes.get(name))
            .map_or(&[], Vec::as_slice)
    }
}

/// A hashable stand-in for [`AddrMode`].
const fn mode_key(mode: AddrMode) -> u8 {
    match mode {
        AddrMode::Inherent => 0,
        AddrMode::Immediate => 1,
        AddrMode::Direct => 2,
        AddrMode::Indexed => 3,
        AddrMode::Extended => 4,
        AddrMode::Relative8 => 5,
        AddrMode::Relative16 => 6,
        AddrMode::RegisterList => 7,
        AddrMode::RegisterPair => 8,
    }
}

/// How a mode is named in an error message.
#[must_use]
pub const fn mode_name(mode: AddrMode) -> &'static str {
    match mode {
        AddrMode::Inherent => "inherent",
        AddrMode::Immediate => "immediate",
        AddrMode::Direct => "direct",
        AddrMode::Indexed => "indexed",
        AddrMode::Extended => "extended",
        AddrMode::Relative8 => "8-bit relative",
        AddrMode::Relative16 => "16-bit relative",
        AddrMode::RegisterList => "register list",
        AddrMode::RegisterPair => "register pair",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mnemonic_is_found_by_its_uppercase_spelling() {
        let t = Table::get();
        assert_eq!(t.mnemonic("LDA"), Some(Mnemonic::Lda));
        assert_eq!(t.mnemonic("SWI3"), Some(Mnemonic::Swi3));
        assert_eq!(t.mnemonic("LEAX"), Some(Mnemonic::Leax));
        assert_eq!(t.mnemonic("lda"), None, "the caller uppercases");
        assert_eq!(t.mnemonic("MUL"), Some(Mnemonic::Mul));
        assert_eq!(t.mnemonic("XYZZY"), None, "not an instruction anywhere");
    }

    #[test]
    fn every_encoding_round_trips_through_the_opcode_table() {
        let t = Table::get();
        for (page, table) in [
            (Page::One, &OPCODES),
            (Page::Two, &OPCODES_PAGE2),
            (Page::Three, &OPCODES_PAGE3),
        ] {
            for (opcode, info) in table.iter().enumerate() {
                if info.mnemonic.name().is_none() {
                    continue;
                }
                // An alias has no encoding of its own here, on purpose: see
                // the module documentation. The assembler emits its twin.
                if page == Page::One && ALIASES.iter().any(|&(a, _)| a == opcode as u8) {
                    continue;
                }
                let found = t
                    .encoding(info.mnemonic, info.mode)
                    .expect("every table entry must be reachable backwards");
                assert_eq!(
                    found,
                    Encoding {
                        page,
                        opcode: opcode as u8
                    }
                );
            }
        }
    }

    #[test]
    fn the_prefixed_pages_carry_their_prefix_byte() {
        let t = Table::get();
        let swi3 = t.encoding(Mnemonic::Swi3, AddrMode::Inherent).unwrap();
        assert_eq!(swi3.opcode_bytes(), [0x11, 0x3F]);
        assert_eq!(swi3.len(), 2);
        let swi = t.encoding(Mnemonic::Swi, AddrMode::Inherent).unwrap();
        assert_eq!(swi.opcode_bytes(), [0x3F]);
        assert_eq!(swi.len(), 1);
    }

    #[test]
    fn the_modes_of_a_mnemonic_are_listed_once_each() {
        let t = Table::get();
        let mut modes: Vec<_> = t
            .modes(Mnemonic::Lda)
            .iter()
            .map(|m| mode_name(*m))
            .collect();
        modes.sort_unstable();
        assert_eq!(modes, ["direct", "extended", "immediate", "indexed"]);
        assert_eq!(t.modes(Mnemonic::Bne).len(), 1);
    }
}
