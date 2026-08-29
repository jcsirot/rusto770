//! The cartridge slot, from the CPU's side of the bus.
//!
//! `cartridge.rs`'s own tests check what an image is; these check what the
//! machine *does* with one — which bank answers, and the two ways the bank
//! moves.
//!
//! **No cartridge file is needed and none is used.** The images here are built
//! in the test, each bank filled with a byte naming itself, so a read that
//! comes from the wrong bank says which one it came from. The real `basic.m7`
//! is not redistributable, so a suite that needed it would not run.

use m6809::Bus;
use to7_core::cartridge::BANK_LEN;
use to7_core::{Cartridge, MC6846_ROM_LEN, MONITOR_LEN, Machine};

/// What an empty slot reads, and what fills a cartridge past its image.
const FILLER: u8 = 0x39;

/// An image of `banks` banks, bank *n* filled with `0xA0 + n`.
///
/// The first byte of each bank is overwritten with `0xB0 + n`, because
/// `$0000-$0003` is the one part of the window a read moves, and a test of it
/// has to be able to tell the byte returned from the bank it selected.
fn patterned(banks: usize) -> Vec<u8> {
    let mut image = vec![0; banks * BANK_LEN];
    for bank in 0..banks {
        let at = bank * BANK_LEN;
        image[at..at + BANK_LEN].fill(0xA0 + bank as u8);
        image[at] = 0xB0 + bank as u8;
    }
    image
}

/// A machine with `image` in the slot, and ROMs holding nothing.
fn with(image: &[u8]) -> Machine {
    let cartridge = Cartridge::load(image).expect("a legal image");
    Machine::with_cartridge(&[0; MONITOR_LEN], &[0; MC6846_ROM_LEN], Some(cartridge))
}

/// A machine with nothing in the slot.
fn empty() -> Machine {
    Machine::new(&[0; MONITOR_LEN], &[0; MC6846_ROM_LEN])
}

/// The machine this milestone found must still work: an empty slot reads the
/// filler everywhere, not just at the two ends.
#[test]
fn an_empty_slot_reads_the_filler_across_the_whole_window() {
    let mut m = empty();
    for addr in 0x0000..=0x3FFFu16 {
        assert_eq!(m.read(addr), FILLER, "${addr:04X} with an empty slot");
    }
}

/// And an empty slot has no read handler at all: `$0000-$0003` is ordinary
/// filler there, which is what MAME's `if (m_thom_cart_nb_banks)` says.
#[test]
fn an_empty_slot_does_not_switch_banks_on_a_read() {
    let mut m = empty();
    m.write(0x0002, 0x00);
    m.read(0x0001);
    m.read(0x0003);
    assert_eq!(m.read(0x0000), FILLER, "still nothing to read");
}

#[test]
fn a_write_below_2000_selects_the_bank_its_low_two_bits_name() {
    let mut m = with(&patterned(4));

    for bank in 0..4u16 {
        m.write(0x1000 | bank, 0x00);
        assert_eq!(
            m.read(0x1234),
            0xA0 + bank as u8,
            "a write to ${:04X} should show bank {bank}",
            0x1000 | bank
        );
    }
}

#[test]
fn a_write_to_the_upper_half_of_the_window_selects_nothing() {
    let mut m = with(&patterned(4));
    m.write(0x0003, 0x00);
    m.write(0x2001, 0x00);
    assert_eq!(m.read(0x1234), 0xA3, "bank 3 is still showing");
}

/// The bank a read of `$0000-$0003` selects, and the byte it returns, are one
/// behind each other: MAME reads `m_cart_rom` and *then* assigns
/// `m_thom_cart_bank`.
#[test]
fn a_read_of_the_first_four_bytes_returns_the_old_bank_and_selects_a_new_one() {
    let mut m = with(&patterned(4));

    // Bank 0 is showing. Reading $0002 returns bank 0's byte, and leaves bank
    // 2 showing.
    assert_eq!(m.read(0x0002), 0xA0, "bank 0's byte, from the old bank");
    assert_eq!(m.read(0x1234), 0xA2, "and bank 2 is now showing");

    // Reading $0000 returns bank 2's first byte, and selects bank 0.
    assert_eq!(m.read(0x0000), 0xB2, "bank 2's first byte");
    assert_eq!(m.read(0x1234), 0xA0);
}

#[test]
fn a_read_past_the_first_four_bytes_selects_nothing() {
    let mut m = with(&patterned(4));
    m.write(0x0001, 0x00);
    assert_eq!(m.read(0x0004), 0xA1, "the byte, from bank 1");
    assert_eq!(m.read(0x3FFF), 0xA1, "and bank 1 is still showing");
}

/// Looking at the machine must not change it. This is the one read in the map
/// whose side effect a debugger could trip over.
#[test]
fn peeking_the_first_four_bytes_selects_nothing() {
    let mut m = with(&patterned(4));
    m.write(0x0001, 0x00);

    assert_eq!(m.peek(0x0002), 0xA1, "bank 1's byte");
    assert_eq!(m.peek(0x0000), 0xB1);
    assert_eq!(m.read(0x1234), 0xA1, "and bank 1 is still showing");
}

/// A one-bank image is the ordinary case — `basic.m7` is one — and every bank
/// select lands back on bank 0, because MAME reduces the latched bank modulo
/// the bank count.
#[test]
fn every_bank_of_a_single_bank_cartridge_is_the_same_bank() {
    let mut m = with(&patterned(1));

    for bank in 0..4u16 {
        m.write(0x1000 | bank, 0x00);
        assert_eq!(m.read(0x1234), 0xA0, "bank {bank} of a one-bank image");
    }
    assert_eq!(m.read(0x0000), 0xB0);
}

/// Three banks is a legal size, and the fourth selection wraps to the first —
/// `3 % 3`.
#[test]
fn a_three_bank_cartridge_wraps_its_fourth_selection() {
    let mut m = with(&patterned(3));
    m.write(0x0003, 0x00);
    assert_eq!(m.read(0x1234), 0xA0, "3 % 3 is bank 0");
}

/// The window is 16 KB of cartridge and nothing else: a write to it never
/// reaches memory, whatever is in the slot.
#[test]
fn the_window_never_takes_a_write() {
    let mut m = with(&patterned(4));
    m.write(0x2500, 0x42);
    assert_eq!(m.read(0x2500), 0xA0);
}

#[test]
fn an_image_of_an_illegal_size_is_refused_and_says_so() {
    let err = Cartridge::load(&vec![0; 0x5000]).expect_err("not a legal size");
    let message = err.to_string();
    assert!(
        message.contains("20480"),
        "the message names the size it was given: {message}"
    );
}
