//! The memory map's table, held to the decoder address by address.
//!
//! `regions.rs` names every address and says what answers there; `machine.rs`
//! is what actually answers. Two descriptions of one map drift apart unless
//! something compares them, and this is that something: for every region of
//! [`REGIONS`], every address in it is made to behave the way its
//! [`Kind`] promises, on a real [`Machine`], through the bus alone.
//!
//! `regions.rs`' own test proves every address belongs to exactly one region,
//! so between them these tests cover all 65 536: a boundary moved on one side
//! and not the other puts some address under the wrong kind, and that kind's
//! test fails.

use m6809::Bus;
use std::collections::BTreeSet;
use to7_core::cartridge::BANK_LEN;
use to7_core::frame::CYCLES_PER_FRAME;
use to7_core::{
    Cartridge, Chip, Clocked, Kind, MC6846_ROM_LEN, MONITOR_LEN, Machine, REGIONS, Rom, region_of,
};

/// Every address of every region whose kind `wanted` accepts.
fn addresses(wanted: impl Fn(Kind) -> bool) -> impl Iterator<Item = u16> {
    REGIONS
        .iter()
        .filter(move |r| wanted(r.kind))
        .flat_map(|r| r.start..=r.end)
}

/// A monitor ROM that cannot be mistaken for anything else.
///
/// No byte is `$00`, which is what nothing reads, or `$FF`, which is what RAM
/// holds at power-on, and none is a byte of [`mc6846_rom`].
///
/// The bytes run `$01` to `$7F` and round again, so that a ROM read from the
/// wrong offset reads a different byte rather than the same one.
fn monitor() -> [u8; MONITOR_LEN] {
    std::array::from_fn(|i| 1 + (i % 0x7F) as u8)
}

/// The MC6846's ROM. The bytes run `$80` to `$FE`: bit 7 set, where the
/// monitor's is clear.
fn mc6846_rom() -> [u8; MC6846_ROM_LEN] {
    std::array::from_fn(|i| 0x80 + (i % 0x7F) as u8)
}

/// A machine with the two ROMs above and an empty slot.
fn machine() -> Machine {
    Machine::new(&monitor(), &mc6846_rom())
}

/// A machine with the two ROMs above and a loaded cartridge.
fn machine_with_cartridge(cartridge: Cartridge) -> Machine {
    Machine::with_cartridge(&monitor(), &mc6846_rom(), Some(cartridge))
}

/// Where the one region of `kind` starts.
///
/// For a chip, whose registers are told apart by their place in the block.
/// Two regions of the same chip would be a table that contradicts itself, so
/// that is refused here rather than answered with the first of them.
fn start_of(kind: Kind) -> u16 {
    let mut found = REGIONS.iter().filter(|r| r.kind == kind);
    let region = found.next().expect("the table has a region of that kind");
    assert!(found.next().is_none(), "two regions of {kind:?}");
    region.start
}

/// Checks the PIA register at `addr`, on a machine of its own.
///
/// A 6821 has four addresses, told apart by their place in the block. The
/// first two are the data registers, which out of reset address the direction
/// registers and read back exactly what was written. The last two are the
/// control registers, whose top two bits are interrupt flags a write cannot
/// raise: `$FF` reads back as `$3F`, which neither RAM nor empty space does.
fn check_pia_register(addr: u16) {
    let mut machine = machine();
    match addr - region_of(addr).start {
        0 | 1 => {
            machine.write(addr, 0x0F);
            let read = machine.read(addr);
            assert_eq!(
                read, 0x0F,
                "The value read at ${addr:04X} is ${read:02X} must be $0F, its DDR"
            );
        }
        2 | 3 => {
            machine.write(addr, 0xFF);
            let read = machine.read(addr);
            assert_eq!(
                read, 0x3F,
                "The value read at ${addr:04X} is ${read:02X} must be $3F, the flags read-only"
            );
        }
        offset => panic!("${addr:04X} is register {offset} of a PIA, which has four"),
    }
}

/// Shows the video page the MC6846's bit 0 selects at `$4000-$5FFF`.
///
/// The port comes out of reset driving nothing, so it is released first and
/// bit 0 made an output — `$38` into `PCR`, `$7D` into `DDR`, as the monitor's
/// own boot does. Doing it again on every call costs nothing and spares the
/// caller an order to remember.
///
/// Bit 0 set selects the page at offset zero: the inversion is the machine's.
fn select_page(machine: &mut Machine, bit: u8) {
    machine.write(0xE7C1, 0x38);
    machine.write(0xE7C2, 0x7D);
    machine.write(0xE7C3, bit);
}

/// Shows the RAM bank `ddr_b` selects at `$A000-$DFFF`.
///
/// The bank hangs off the system PIA's `DDRB`, which `$E7C9` addresses while
/// bit 2 of `CRB` is clear — as it is out of reset. `$0F` is bank 0, `$17`
/// bank 1.
fn select_bank(machine: &mut Machine, ddr_b: u8) {
    machine.write(0xE7C9, ddr_b);
}

// ------------------------------------------------------------------ memory

#[test]
fn a_rom_region_reads_its_own_image_and_keeps_no_write() {
    // For each address of a Kind::Rom(which) region: peek is the byte of
    // `which`'s image at (addr - region.start), and still is after a write.
    let mut machine = machine();

    let monitor_image = monitor();
    for addr in addresses(|kind| kind == Kind::Rom(Rom::Monitor)) {
        let expected = monitor_image[usize::from(addr - region_of(addr).start)];
        let before = machine.peek(addr);
        assert_eq!(
            before, expected,
            "The value peeked at ${addr:04X} is ${before:02X} must be ${expected:02X}"
        );
        machine.write(addr, 0xFE);
        let after = machine.peek(addr);
        assert_eq!(
            after, expected,
            "The value peeked at ${addr:04X} after write is ${after:02X} must be ${expected:02X}"
        );
    }

    let mc6846_image = mc6846_rom();
    for addr in addresses(|kind| kind == Kind::Rom(Rom::Mc6846)) {
        let expected = mc6846_image[usize::from(addr - region_of(addr).start)];
        let before = machine.peek(addr);
        assert_eq!(
            before, expected,
            "The value peeked at ${addr:04X} is ${before:02X} must be ${expected:02X}"
        );
        machine.write(addr, 0x01);
        let after = machine.peek(addr);
        assert_eq!(
            after, expected,
            "The value peeked at ${addr:04X} after write is ${after:02X} must be ${expected:02X}"
        );
    }
}

#[test]
fn a_base_ram_region_keeps_a_write_whatever_the_page_and_the_bank() {
    // Write, then move the video page and the RAM bank, then read back.
    let mut machine = machine();
    for addr in addresses(|kind| kind == Kind::BaseRam) {
        machine.write(addr, 0x42);
    }
    select_page(&mut machine, 0x01);
    select_bank(&mut machine, 0x17);
    for addr in addresses(|kind| kind == Kind::BaseRam) {
        let read = machine.read(addr);
        assert_eq!(
            read, 0x42,
            "The value read at ${addr:04X} is ${read:02X} must be $42"
        );
    }
}

#[test]
fn a_video_ram_region_follows_the_mc6846s_bit_zero() {
    // Write with one page selected, flip bit 0: the other page shows ($FF at
    // power-on). Flip it back: the write is there again.
    let mut machine = machine();
    for addr in addresses(|kind| kind == Kind::VideoRam) {
        select_page(&mut machine, 0x01);
        machine.write(addr, 0x42);
        select_page(&mut machine, 0x00);
        let read_page_0 = machine.read(addr);
        assert_eq!(
            read_page_0, 0xFF,
            "The value read at ${addr:04X} is ${read_page_0:02X} must be $FF"
        );
        select_page(&mut machine, 0x01);
        let read_page_1 = machine.read(addr);
        assert_eq!(
            read_page_1, 0x42,
            "The value read at ${addr:04X} is ${read_page_1:02X} must be $42"
        );
    }
}

#[test]
fn a_banked_ram_region_follows_the_bank_ddr_b_selects() {
    // Write in one bank, select another: $FF. Select the first again: the
    // write is there.
    let mut machine = machine();
    for addr in addresses(|kind| kind == Kind::BankedRam) {
        select_bank(&mut machine, 0x17);
        machine.write(addr, 0x42);
        select_bank(&mut machine, 0x0F);
        let read_bank_0 = machine.read(addr);
        assert_eq!(
            read_bank_0, 0xFF,
            "The value read at ${addr:04X} is ${read_bank_0:02X} must be $FF"
        );
        select_bank(&mut machine, 0x17);
        let read_bank_1 = machine.read(addr);
        assert_eq!(
            read_bank_1, 0x42,
            "The value read at ${addr:04X} is ${read_bank_1:02X} must be $42"
        );
    }
}

#[test]
fn a_cartridge_region_reads_the_filler_when_empty_and_the_image_when_not() {
    // Empty slot: $39 everywhere, and a write changes nothing.
    // With a patterned image in the slot: the image's bytes.
    // Bank switching is `tests/cartridge.rs`' business, not this file's.
    let mut machine = machine();
    for addr in addresses(|kind| kind == Kind::Cartridge) {
        let read = machine.read(addr);
        assert_eq!(
            read, 0x39,
            "The value read at ${addr:04X} is ${read:02X} must be $39"
        );
        machine.write(addr, 0x42);
        let after = machine.read(addr);
        assert_eq!(
            after, 0x39,
            "The value read at ${addr:04X} after a write is ${after:02X} must be $39"
        );
    }

    // One bank, so that the bank a read of $0000-$0003 selects is always the
    // same one, and bytes from $40 to $7E: never $00, $FF or the filler.
    let image: Vec<u8> = (0..BANK_LEN).map(|i| 0x40 + (i % 0x3F) as u8).collect();
    let cartridge = Cartridge::load(&image).expect("one bank is a legal image");
    let mut machine = machine_with_cartridge(cartridge);
    for addr in addresses(|kind| kind == Kind::Cartridge) {
        let expected = image[usize::from(addr - region_of(addr).start)];
        let read = machine.read(addr);
        assert_eq!(
            read, expected,
            "The value read at ${addr:04X} is ${read:02X} must be ${expected:02X}"
        );
    }
}

#[test]
fn a_nothing_region_reads_zero_and_drops_every_write() {
    // Read is $00, a write leaves it $00, and peek agrees with read.
    let mut machine = machine();
    for addr in addresses(|kind| kind == Kind::Nothing) {
        let before = machine.read(addr);
        assert_eq!(
            before, 0x00,
            "The value read at ${addr:04X} is ${before:02X} must be $00"
        );
        machine.write(addr, 0x42);
        let after = machine.read(addr);
        assert_eq!(
            after, 0x00,
            "The value read at ${addr:04X} after write is ${after:02X} must be $00"
        );
        let peek = machine.peek(addr);
        assert_eq!(
            peek, after,
            "The value peeked at ${addr:04X} is ${peek:02X} must be ${after:02X}"
        );
    }
}

// ------------------------------------------------------------------- chips

#[test]
fn a_gate_array_region_moves_with_the_beam_and_nothing_else_does() {
    // Over a frame of ticks and no write, every gate array address takes more
    // than one value — and nothing that is not a chip changes at all.
    //
    // The second half is the one that sees a gate array register the table
    // has filed as nothing: at a single instant `$E7E7` can read `$00` like
    // empty space, and only over time does it give itself away. It is looked
    // at every 997 cycles, a step that does not divide the frame: a step of a
    // whole frame would bring the beam back to the very same spot each time,
    // and a register that moves with it would look still.
    let mut machine = machine();
    for addr in addresses(|kind| kind == Kind::Chip(Chip::GateArray)) {
        let mut values = BTreeSet::new();
        for _ in 1..=CYCLES_PER_FRAME {
            values.insert(machine.peek(addr));
            machine.tick(1);
        }
        assert!(
            values.len() > 1,
            "The address ${addr:04X} during 1 frame should take more than 1 value"
        );
    }
    let watched: Vec<u16> = addresses(|kind| !matches!(kind, Kind::Chip(_))).collect();
    let before: Vec<u8> = watched.iter().map(|&addr| machine.peek(addr)).collect();
    for _ in 0..20 {
        machine.tick(997);
        for (&addr, &value) in watched.iter().zip(&before) {
            assert_eq!(machine.peek(addr), value, "${addr:04X} moved on its own");
        }
    }
}

#[test]
fn a_system_pia_region_holds_the_pia_that_moves_the_ram_bank() {
    // Control registers read back the low six bits written; data addresses
    // read back the DDR while control bit 2 is clear; writing DDRB moves
    // $A000-$DFFF.
    for addr in addresses(|kind| kind == Kind::Chip(Chip::SystemPia)) {
        check_pia_register(addr);
    }

    // What tells it from the game PIA: its DDRB, the block's second address,
    // moves $A000-$DFFF.
    let ddr_b = start_of(Kind::Chip(Chip::SystemPia)) + 1;
    let mut machine = machine();
    machine.write(0xA000, 0x42);
    machine.write(ddr_b, 0x17);
    let read = machine.read(0xA000);
    assert_eq!(
        read, 0xFF,
        "The value read at $A000 is ${read:02X} after a write to ${ddr_b:04X} must be $FF, another bank"
    );
}

#[test]
fn a_game_pia_region_holds_the_pia_with_the_joysticks_on_it() {
    // The same register behaviour as the system PIA, and port B reads the
    // idle joystick, $CC.
    for addr in addresses(|kind| kind == Kind::Chip(Chip::GamePia)) {
        check_pia_register(addr);
    }

    // What tells it from the system PIA, whose port B reads $00: port B, the
    // block's second address once CRB selects it, reads the idle joystick.
    let start = start_of(Kind::Chip(Chip::GamePia));
    let mut machine = machine();
    machine.write(start + 3, 0x04);
    let read = machine.read(start + 1);
    assert_eq!(
        read,
        0xCC,
        "The value read at ${:04X} is ${read:02X} must be $CC, the idle joystick",
        start + 1
    );
}

#[test]
fn an_mc6846_region_holds_the_chip_whose_port_moves_the_video_window() {
    // Each of the eight addresses reads back what its register should, and
    // driving the port's bit 0 moves the video window.
    //
    // Each address on a machine of its own, and each register made to show
    // what only it does. The status register is the one that needs it most:
    // out of reset it reads $00 and drops writes, exactly like empty space,
    // so it is the timer's flag, raised by letting the timer run out, that
    // gives it away.
    let start = start_of(Kind::Chip(Chip::Mc6846));
    for addr in addresses(|kind| kind == Kind::Chip(Chip::Mc6846)) {
        let mut machine = machine();
        match addr - start {
            // The status register, twice over: the timer's flag, bit 0.
            0 | 4 => {
                machine.write(start + 6, 0x00); // a count of 9
                machine.write(start + 7, 0x09);
                machine.write(start + 5, 0x00); // continuous, and launched
                machine.tick(10);
                let read = machine.peek(addr);
                assert_eq!(
                    read & 0x01,
                    0x01,
                    "The value read at ${addr:04X} is ${read:02X} must have the timer's flag"
                );
            }
            // PCR: what was written, where reset left $80.
            1 => {
                machine.write(addr, 0x38);
                let read = machine.read(addr);
                assert_eq!(
                    read, 0x38,
                    "The value read at ${addr:04X} is ${read:02X} must be $38"
                );
            }
            // DDR: what was written, once PCR lets the port out of reset.
            2 => {
                machine.write(start + 1, 0x38);
                machine.write(addr, 0x7D);
                let read = machine.read(addr);
                assert_eq!(
                    read, 0x7D,
                    "The value read at ${addr:04X} is ${read:02X} must be $7D"
                );
            }
            // PDR: its bit 0 is what moves the video window.
            3 => {
                machine.write(start + 1, 0x38);
                machine.write(start + 2, 0x7D);
                machine.write(addr, 0x01);
                machine.write(0x4000, 0x42);
                machine.write(addr, 0x00);
                let other = machine.read(0x4000);
                assert_eq!(
                    other, 0xFF,
                    "The value read at $4000 is ${other:02X} after ${addr:04X} bit 0 cleared must be $FF"
                );
                machine.write(addr, 0x01);
                let back = machine.read(0x4000);
                assert_eq!(
                    back, 0x42,
                    "The value read at $4000 is ${back:02X} after ${addr:04X} bit 0 set again must be $42"
                );
            }
            // TCR: what was written, where reset left $01. Bit 0 stays set,
            // so the write does not start the timer.
            5 => {
                machine.write(addr, 0x05);
                let read = machine.read(addr);
                assert_eq!(
                    read, 0x05,
                    "The value read at ${addr:04X} is ${read:02X} must be $05"
                );
            }
            // The counter: it falls once the timer runs.
            6 | 7 => {
                machine.write(start + 6, 0x10); // a count of $1000
                machine.write(start + 7, 0x00);
                machine.write(start + 5, 0x00);
                let before = machine.peek(addr);
                machine.tick(100);
                let after = machine.peek(addr);
                assert_ne!(
                    before, after,
                    "The value read at ${addr:04X} must move as the timer counts down"
                );
            }
            offset => panic!("${addr:04X} is register {offset} of the MC6846, which has eight"),
        }
    }
}
