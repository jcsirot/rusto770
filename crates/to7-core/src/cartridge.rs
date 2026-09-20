//! What goes behind the window at `$0000-$3FFF`.
//!
//! A Memo7 cartridge is a raw dump and nothing else: bank *n* at offset *n* x
//! 16 KB, no header, no checksum, no magic. MAME's `to7_cartridge` in
//! `src/mame/thomson/thomson_m.cpp` reads the file straight into the 64 KB
//! `"cartridge"` region and derives the bank count from the length alone.
//!
//! # The region is 64 KB even when the image is not
//!
//! MAME declares `ROM_REGION(0x10000, "cartridge", 0)` filled with
//! `ROM_FILL(0x00000, 0x10000, 0x39)` — the same `$39` an empty slot reads —
//! and then copies the image over the front of it. A 16 KB image therefore
//! leaves 48 KB of `$39` behind it, which is visible: the bank register takes
//! two bits whatever the image's size, and MAME reduces the selection modulo
//! the bank *count*, so bank 1 of a one-bank cartridge is bank 0 again and the
//! filler is never reached that way. It is reachable by an image shorter than
//! 16 KB, which is legal, so this type keeps the whole 64 KB rather than only
//! the bytes of the file.
//!
//! # Sizes
//!
//! From the same function, unchanged:
//!
//! | image | banks |
//! |---|---|
//! | up to and including `$4000` | 1 |
//! | exactly `$8000` | 2 |
//! | exactly `$C000` | 3 |
//! | exactly `$10000` | 4 |
//! | anything else | refused |
//!
//! **An empty file is refused here and would be one bank in MAME.** That is a
//! deliberate divergence and the only one: a zero-byte image is a mistake at
//! the shell, not a cartridge, and MAME's `size <= 0x04000` was plainly not
//! written with it in mind. Nothing else about the table is ours.
//!
//! # How the machine knows one is there
//!
//! Nothing tells it. There is no presence line and no register: MAME's
//! `to7_update_cart_bank` changes what the window *reads* and nothing else,
//! and an empty slot reads [`FILLER`] because that is what the region was
//! filled with. So the monitor has to look, and what it looks at was read off
//! a trace of it doing so rather than guessed:
//!
//! ```text
//! FA1A: LDD  #$4955      ; B = $55, the seed
//! FA1D: LDX  #$0000
//! FA22: ADDB ,X+         ; sum $0000-$0019
//! FA24: CMPX #$001A
//! FA27: BCS  $FA22
//! FA29: CMPB ,X          ; against the byte at $001A
//! FA2B: BNE  $FA60       ; no cartridge
//! ```
//!
//! **A checksum over the first 26 bytes of the window, seeded with `$55` and
//! checked against the 27th.** With `basic.m7` the sum is `$60` and `$001A`
//! holds `$60`, so the monitor takes the branch that lists it in the menu;
//! with an empty slot the 26 bytes are all `$39`, the sum is `$1F`, `$001A`
//! reads `$39`, and the monitor goes to `$FA60` and draws the trolley instead.
//! Both numbers are the ones MAME's own traces carry at `$FA29` in the two
//! configurations.
//!
//! Note what that loop does on a four-bank cartridge: `ADDB ,X+` reads
//! `$0000`, `$0001`, `$0002` and `$0003`, and each of those **switches banks**
//! (see `Machine`'s read of the window). The checksum is therefore taken
//! across four banks and not one — which is why the read-triggered switch has
//! to be there even though `basic.m7` has a single bank and would never
//! notice.

use core::fmt;

/// The cartridge region, as MAME sizes it: four banks of 16 KB.
pub const CART_LEN: usize = 0x1_0000;

/// One bank of the cartridge window.
pub const BANK_LEN: usize = 0x4000;

/// What the region holds where the image does not reach.
///
/// MAME's `ROM_FILL(0x00000, 0x10000, 0x39)`, which is also what an empty slot
/// reads — `$39` being `RTS`, so a monitor that jumps into a slot with nothing
/// in it comes straight back.
pub const FILLER: u8 = 0x39;

/// Why an image was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CartridgeError {
    /// The image is not one of the four sizes MAME accepts.
    InvalidLength { len: usize },
    /// The image has no bytes at all.
    Empty,
}

impl fmt::Display for CartridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLength { len } => write!(
                f,
                "a cartridge image of {len} bytes is not a legal size: up to \
                 {BANK_LEN} bytes is one bank, and exactly {}, {} or {CART_LEN} \
                 bytes are two, three or four",
                2 * BANK_LEN,
                3 * BANK_LEN,
            ),
            Self::Empty => write!(f, "the cartridge image is empty"),
        }
    }
}

impl core::error::Error for CartridgeError {}

/// A cartridge, ready to be plugged into a [`Machine`][crate::Machine].
///
/// It holds the 64 KB region rather than the image, for the reason the module
/// docs give, and the bank count the image's length decided.
#[derive(Clone)]
pub struct Cartridge {
    /// [`CART_LEN`] bytes, always. A boxed slice rather than a boxed array
    /// because 64 KB is too much to build on the stack first.
    rom: Box<[u8]>,
    banks: usize,
}

impl fmt::Debug for Cartridge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cartridge")
            .field("banks", &self.banks)
            .finish_non_exhaustive()
    }
}

impl Cartridge {
    /// Reads an image, or says why it is not one.
    ///
    /// The bytes are the whole of the format: there is nothing to parse.
    ///
    /// # Errors
    ///
    /// If the image is empty, or not one of the four lengths MAME accepts.
    pub fn load(image: &[u8]) -> Result<Self, CartridgeError> {
        let banks = match image.len() {
            0 => return Err(CartridgeError::Empty),
            len if len <= BANK_LEN => 1,
            len if len == 2 * BANK_LEN => 2,
            len if len == 3 * BANK_LEN => 3,
            len if len == CART_LEN => 4,
            len => return Err(CartridgeError::InvalidLength { len }),
        };

        let mut rom = vec![FILLER; CART_LEN].into_boxed_slice();
        rom[..image.len()].copy_from_slice(image);
        Ok(Self { rom, banks })
    }

    /// A 64-bit FNV-1a over what the slot holds, for a save state to say which
    /// cartridge it was taken with — see [`crate::snapshot`].
    ///
    /// Taken over the bank count and the whole 64 KB region, which is what the
    /// machine can see, rather than over the file: two images that differ only
    /// in trailing filler are the same cartridge to the CPU, and one image
    /// under two names is the same cartridge too.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        let mut hash = crate::snapshot::Fnv1a::new();
        hash.write(&(self.banks as u64).to_le_bytes());
        hash.write(&self.rom);
        hash.finish()
    }

    /// How many 16 KB banks the image's length gave it.
    #[must_use]
    pub const fn banks(&self) -> usize {
        self.banks
    }

    /// The byte bank `bank` holds at `offset` inside the window.
    ///
    /// `bank` is the raw two-bit value the machine latched, and it is reduced
    /// modulo the bank count here rather than at the latch — MAME keeps
    /// `m_thom_cart_bank` unreduced and writes `m_thom_cart_bank %
    /// m_thom_cart_nb_banks` at every use.
    #[must_use]
    pub fn read(&self, bank: u8, offset: u16) -> u8 {
        let bank = bank as usize % self.banks;
        self.rom[bank * BANK_LEN + offset as usize % BANK_LEN]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_legal_size_gives_the_bank_count_mame_gives_it() {
        for (len, banks) in [
            (1, 1),
            (0x1000, 1),
            (BANK_LEN, 1),
            (2 * BANK_LEN, 2),
            (3 * BANK_LEN, 3),
            (CART_LEN, 4),
        ] {
            let cart = Cartridge::load(&vec![0xAA; len]).expect("a legal size");
            assert_eq!(cart.banks(), banks, "{len} bytes");
        }
    }

    #[test]
    fn a_size_between_two_legal_ones_is_refused_by_its_length() {
        let err = Cartridge::load(&vec![0; BANK_LEN + 1]).unwrap_err();
        assert_eq!(err, CartridgeError::InvalidLength { len: BANK_LEN + 1 });
        assert!(
            err.to_string().contains("16385 bytes"),
            "the message says the size it was given: {err}"
        );
    }

    #[test]
    fn an_empty_image_is_refused_rather_than_read_as_one_bank() {
        assert_eq!(Cartridge::load(&[]).unwrap_err(), CartridgeError::Empty);
    }

    /// The 48 KB behind a 16 KB image are the filler, not zeroes and not a
    /// repeat of the image.
    #[test]
    fn the_region_past_a_short_image_is_the_same_filler_an_empty_slot_reads() {
        let cart = Cartridge::load(&vec![0x12; 0x2000]).expect("a legal size");
        assert_eq!(cart.read(0, 0x0000), 0x12);
        assert_eq!(cart.read(0, 0x1FFF), 0x12);
        assert_eq!(cart.read(0, 0x2000), FILLER, "past the image");
        assert_eq!(cart.read(0, 0x3FFF), FILLER);
    }

    #[test]
    fn a_bank_beyond_the_image_wraps_the_way_mames_modulo_does() {
        let mut image = vec![0u8; 2 * BANK_LEN];
        image[0] = 0xA0;
        image[BANK_LEN] = 0xB1;
        let cart = Cartridge::load(&image).expect("two banks");

        assert_eq!(cart.read(0, 0), 0xA0);
        assert_eq!(cart.read(1, 0), 0xB1);
        assert_eq!(cart.read(2, 0), 0xA0, "2 % 2");
        assert_eq!(cart.read(3, 0), 0xB1, "3 % 2");
    }
}
