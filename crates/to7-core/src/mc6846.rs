//! The MC6846, as far as this milestone needs it.
//!
//! The chip is three things in one package: 2 KB of ROM, an 8-bit parallel
//! port, and a 16-bit timer. The ROM is mapped by the machine, **the port is
//! implemented here, and the timer is not implemented at all**.
//!
//! # Why the port is worth doing properly
//!
//! On the TO7/70 one bit of this port moves 8 KB of memory: bit 0 selects
//! which video page appears at `$4000-$5FFF`. Latching that bit alone would be
//! a few lines shorter and wrong in two ways the monitor actually exercises.
//!
//! **A pin drives its value only when the direction register says it is an
//! output.** What the outside world sees is `PDR & DDR`, and what the CPU
//! reads back is the same — nothing on this machine drives the input pins, so
//! the input half contributes zeroes.
//!
//! **The port comes up held in reset.** `PCR` bit 7 is the reset bit and it is
//! *set* at power-on: until the program clears it, writes to `PDR` and `DDR`
//! do nothing at all. The monitor's boot writes `$387D` to `$E7C1` in one go —
//! `PCR = $38`, releasing the reset, and `DDR = $7D` in the same instruction —
//! and only then starts using bit 0. A port that ignored `PCR` would accept
//! writes the real chip refuses.
//!
//! Both come from the MC6846 datasheet and from MAME's `mc6846_device`, which
//! agree.
//!
//! # The other bits of the port, for the milestone that wants them
//!
//! Bit 0 is the video page. Bit 3 is the keyboard LED. Bits 2, 4, 5 and 6 are
//! the four bits of the border colour — bit 2 inverted, per MAME's
//! `to770_timer_port_out`. Bits 1 and 7 are unused on this machine, and the
//! monitor's `DDR = $7D` marks both of them inputs.

/// The register file, minus everything the timer owns.
#[derive(Debug, Clone, Copy)]
pub struct Mc6846 {
    /// Peripheral control register. Only bit 7, the reset bit, does anything
    /// here; the rest is stored so a read gives back what was written.
    pcr: u8,
    /// Data direction register: a one marks a pin an output.
    ddr: u8,
    /// Peripheral data register: what the output pins are told to drive.
    pdr: u8,
}

/// The chip's registers, as offsets from `$E7C0`.
mod reg {
    /// Combination status register. Also readable at offset 4.
    pub const CSR: u16 = 0;
    /// Peripheral control register.
    pub const PCR: u16 = 1;
    /// Data direction register.
    pub const DDR: u16 = 2;
    /// Peripheral data register.
    pub const PDR: u16 = 3;
    /// The same status register again — the chip decodes it twice.
    pub const CSR_ALIAS: u16 = 4;
    /// Timer control register.
    pub const TCR: u16 = 5;
    /// Timer counter, high byte then low byte.
    pub const COUNTER_HI: u16 = 6;
    pub const COUNTER_LO: u16 = 7;
}

/// `PCR` bit 7: while it is set the port section is held in reset.
const PCR_RESET: u8 = 0x80;

/// What the timer control register reads as before anything programs it.
///
/// MAME's `device_reset` puts a 1 there, and nothing here ever changes it.
/// TODO(milestone 2): the timer.
const TCR_AT_RESET: u8 = 0x01;

/// What the timer counter reads as before anything programs it.
///
/// The latch comes up all ones, and with no timer running MAME returns the
/// latch. Reading zero here would be a value the oracle never produces, which
/// is a worse lie than an unimplemented timer.
/// TODO(milestone 2): the timer.
const COUNTER_AT_RESET: u16 = 0xFFFF;

impl Default for Mc6846 {
    fn default() -> Self {
        Self::new()
    }
}

impl Mc6846 {
    /// The chip as it comes out of reset: port held in reset, nothing driven.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pcr: PCR_RESET,
            ddr: 0,
            pdr: 0,
        }
    }

    /// What the output pins are driving.
    ///
    /// A pin outside `DDR` is an input and drives nothing, which reads as a
    /// zero here. The machine polls this after every write rather than being
    /// called back: one owner, no callback plumbing, and nothing to forget to
    /// register.
    #[must_use]
    pub const fn port_output(&self) -> u8 {
        self.pdr & self.ddr
    }

    /// Reads one of the eight registers, `offset` being the address's low
    /// three bits.
    #[must_use]
    pub const fn read(&self, offset: u16) -> u8 {
        match offset & 7 {
            // No timer and no CP1/CP2 lines, so nothing ever sets a status
            // flag. TODO(milestone 2).
            reg::CSR | reg::CSR_ALIAS => 0,
            reg::PCR => self.pcr,
            reg::DDR => self.ddr,
            // The input pins are not driven on a TO7/70 — MAME's `to770`
            // registers no input callback — so the whole value comes from the
            // output half.
            reg::PDR => self.port_output(),
            reg::TCR => TCR_AT_RESET,
            reg::COUNTER_HI => (COUNTER_AT_RESET >> 8) as u8,
            reg::COUNTER_LO => COUNTER_AT_RESET as u8,
            _ => unreachable!(),
        }
    }

    /// Writes one of the eight registers.
    ///
    /// Two arms do nothing and mean different things: the status register is
    /// read-only on the real chip, and the timer registers are simply not
    /// built. Merging them would hide which is which.
    #[allow(clippy::match_same_arms)]
    pub const fn write(&mut self, offset: u16, value: u8) {
        match offset & 7 {
            // The status register is read-only.
            reg::CSR | reg::CSR_ALIAS => {}
            reg::PCR => {
                self.pcr = value;
                // Setting the reset bit clears the port. Releasing it does not
                // restore anything: the program is expected to write both
                // registers afterwards, which is exactly what the monitor does.
                if value & PCR_RESET != 0 {
                    self.pdr = 0;
                    self.ddr = 0;
                }
            }
            reg::DDR => {
                if self.pcr & PCR_RESET == 0 {
                    self.ddr = value;
                }
            }
            reg::PDR => {
                if self.pcr & PCR_RESET == 0 {
                    self.pdr = value;
                }
            }
            // TODO(milestone 2): the timer. Nothing counts yet, so a program
            // that arms it and waits will stop the comparator here — which is
            // the signal that says to build it.
            reg::TCR | reg::COUNTER_HI | reg::COUNTER_LO => {}
            _ => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The boot sequence, byte for byte: `STX $1,U` with `X = $387D` writes
    /// `PCR` then `DDR`, and `STA $3,U` with `A = $04` writes `PDR`.
    #[test]
    fn the_monitors_own_setup_sequence_leaves_bit_zero_drivable() {
        let mut chip = Mc6846::new();
        chip.write(reg::PCR, 0x38);
        chip.write(reg::DDR, 0x7D);
        chip.write(reg::PDR, 0x04);

        assert_eq!(chip.port_output(), 0x04);
        chip.write(reg::PDR, 0x05);
        assert_eq!(chip.port_output() & 1, 1, "bit 0 now drives the video page");
    }

    /// Until `PCR` bit 7 is cleared the port ignores everything, which is the
    /// state the machine powers on in.
    #[test]
    fn the_port_is_held_in_reset_until_pcr_says_otherwise() {
        let mut chip = Mc6846::new();
        chip.write(reg::DDR, 0xFF);
        chip.write(reg::PDR, 0xFF);

        assert_eq!(chip.port_output(), 0, "the reset bit refuses both writes");
        assert_eq!(chip.read(reg::PDR), 0);

        chip.write(reg::PCR, 0x00);
        chip.write(reg::DDR, 0xFF);
        chip.write(reg::PDR, 0xFF);
        assert_eq!(chip.port_output(), 0xFF);
    }

    /// A pin that is not an output drives nothing, and reads back nothing:
    /// the input half of this port is not connected on a TO7/70.
    #[test]
    fn the_direction_register_masks_both_the_output_and_the_read_back() {
        let mut chip = Mc6846::new();
        chip.write(reg::PCR, 0x38);
        chip.write(reg::DDR, 0x7D);
        chip.write(reg::PDR, 0xFF);

        assert_eq!(chip.port_output(), 0x7D);
        assert_eq!(chip.read(reg::PDR), 0x7D, "bits 1 and 7 are inputs");
        assert_eq!(chip.read(reg::DDR), 0x7D);
        assert_eq!(chip.read(reg::PCR), 0x38);
    }

    /// Setting the reset bit again wipes the port, as the datasheet says.
    #[test]
    fn setting_the_reset_bit_clears_the_port_registers() {
        let mut chip = Mc6846::new();
        chip.write(reg::PCR, 0x00);
        chip.write(reg::DDR, 0xFF);
        chip.write(reg::PDR, 0xAA);
        assert_eq!(chip.port_output(), 0xAA);

        chip.write(reg::PCR, PCR_RESET);
        assert_eq!(chip.port_output(), 0);
        assert_eq!(chip.read(reg::DDR), 0);
    }

    /// Not implemented is not the same as zero: these are the values the chip
    /// really holds after a reset, and inventing others would diverge for a
    /// reason that has nothing to do with the timer.
    #[test]
    fn the_timer_registers_read_their_reset_values_and_ignore_writes() {
        let mut chip = Mc6846::new();
        assert_eq!(chip.read(reg::CSR), 0);
        assert_eq!(chip.read(reg::CSR_ALIAS), 0);
        assert_eq!(chip.read(reg::TCR), 0x01);
        assert_eq!(chip.read(reg::COUNTER_HI), 0xFF);
        assert_eq!(chip.read(reg::COUNTER_LO), 0xFF);

        chip.write(reg::TCR, 0x55);
        chip.write(reg::COUNTER_HI, 0x12);
        chip.write(reg::COUNTER_LO, 0x34);
        assert_eq!(chip.read(reg::TCR), 0x01, "nothing counts yet");
        assert_eq!(chip.read(reg::COUNTER_HI), 0xFF);
    }
}
