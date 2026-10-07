//! The MC6846: 2 KB of ROM, an 8-bit parallel port, and a 16-bit timer.
//!
//! The ROM is mapped by the machine. **The port and the timer are here**, and
//! the timer is what milestone 5 added: it counts, it reloads, and it drives
//! the CPU's `IRQ` through the merger the machine builds.
//!
//! # Why the port is worth doing properly
//!
//! On the TO7/70 one bit of this port moves 8 KB of memory: bit 0 selects
//! which video page appears at `$4000-$5FFF`. Latching that bit alone would be
//! a few lines shorter and wrong in two ways the monitor actually exercises.
//!
//! **A pin drives its value only when the direction register says it is an
//! output.** What the outside world sees is `PDR & DDR`; what the CPU reads
//! back is that, plus whatever the world is driving on the pins the direction
//! register leaves as inputs. On a TO7/70 that is one bit — bit 1, the light
//! pen's button, through `to7_timer_port_in` — and like [`crate::pia`]'s, the
//! pins are **supplied to the read** rather than stored here, so they cannot
//! go stale.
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
//!
//! # The timer counts down, and what it counts
//!
//! `thomson.cpp` gives the chip `16_MHz_XTAL / 16` — **1 MHz, the CPU's own
//! rate** — so one of this timer's clocks is one CPU cycle and
//! [`Mc6846::tick`] takes the cycles an instruction cost.
//!
//! MAME models the timer as a delay rather than as a register that decrements:
//! a launch schedules `FACTOR * (preset + 1)` clocks, an expiry reschedules
//! `FACTOR * (latch + 1)`, and a read of the counter divides the *remaining*
//! delay back down by `FACTOR`. [`Mc6846::remaining`] is that delay and
//! [`Mc6846::counter`] that division, so the count and the interrupt cannot
//! come from two sets of arithmetic that drift apart.
//!
//! `FACTOR` is the ÷8 prescaler, `TCR` bit 2.
//!
//! # Which timer modes are implemented, and which are not
//!
//! `MODE` is `TCR & $38`, and MAME implements four of the eight values:
//!
//! | mode | what it does at expiry |
//! |---|---|
//! | `$00`, `$10` continuous | `CTO` toggles |
//! | `$20` cascaded single-shot | `CTO` follows `TCR` bit 7 |
//! | `$30` single-shot | `CTO` low at expiry, high one prescaled clock after a launch |
//!
//! The other four — `$08` and `$18` (frequency comparison), `$28` and `$38`
//! (pulse width comparison) — **are not implemented, here or in MAME**, which
//! logs and stops the timer. This does the same rather than quietly treating
//! them as continuous, because a mode that ran anyway would produce interrupts
//! the oracle does not produce. [`Mc6846::unimplemented_mode`] says whether
//! one was ever asked for, so a tool can report it instead of a divergence
//! nobody can explain.
//!
//! The external clock (`CTC`) and the gate input (`CTG`) are not implemented
//! either, and neither is `CP1` latching — the same three MAME's own header
//! lists as missing.
//!
//! # `CP2` is the buzzer, and `CP1` is not wired
//!
//! The chip has two control lines beside its port, meant for a handshake with
//! a peripheral. Thomson used neither for that. `CP1` is left unconnected, and
//! `CP2` drives the buzzer: `to7_base` wires the chip's `cp2` output to a
//! one-bit DAC.
//!
//! `CP2` is an output while `PCR` bit 5 is set. With bit 4 set as well it is a
//! *direct* output and drives the level of bit 3 — MAME's `m_cp2_cpu =
//! (data >> 3) & 1` — which is all a program does to make a sound: it writes
//! `PCR` with bit 3 set, then clear, at the pitch it wants. With bit 4 clear
//! it would be one of the handshake modes, which MAME logs as not implemented
//! and which leave the pin where it was here too. [`Mc6846::cp2`] is the
//! level. **The port's reset bit does not hold it**: MAME moves `CP2` after
//! the reset block rather than inside it, so unlike `PDR` and `DDR` it obeys
//! a `PCR` written with bit 7 set. The monitor's boot write, `PCR = $38`,
//! leaves it high.
//!
//! The composite interrupt flag is the OR of three sources: the timer, `CP1`
//! and `CP2`. With no `CP1` input and `CP2` an output, `CSR` bits 1 and 2 can
//! never be set on this machine and only the timer's term can fire.
//! [`Mc6846::irq`] carries all three anyway: the term that cannot fire here is
//! what the next machine needs, and it is checkable against `update_irq` as
//! written.

/// The register file.
///
/// The four booleans are four pins and flags of the real chip — the timer's
/// running, its `CTO` pin, the armed acknowledgement and the unimplemented
/// mode. Packing them into a byte would hide what they are, so clippy's
/// preference for a state machine is declined here as it is in `pia`.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Mc6846 {
    /// Combination status register: bit 0 the timer's flag, bits 1 and 2
    /// `CP1`'s and `CP2`'s. Bit 7, the composite flag, is derived rather than
    /// stored — see [`Mc6846::status`].
    csr: u8,
    /// Peripheral control register. Bit 7 is the reset bit; the rest is stored
    /// so a read gives back what was written.
    pcr: u8,
    /// Data direction register: a one marks a pin an output.
    ddr: u8,
    /// Peripheral data register: what the output pins are told to drive.
    pdr: u8,
    /// Timer control register. `1` out of reset: the timer held in preset.
    tcr: u8,
    /// The level `CP2` drives while `PCR` makes it a direct output.
    /// On a TO7/70 that pin is the buzzer.
    cp2: bool,
    /// The reload value, written high byte then low byte.
    latch: u16,
    /// What the counter reads while the timer is stopped, and what a launch
    /// counts down from.
    preset: u16,
    /// The high byte of a counter write, waiting for the low one.
    time_msb: u8,
    /// Clocks left before the interval expires. Only meaningful while
    /// [`Mc6846::started`].
    remaining: u32,
    /// Whether the interval is running.
    started: bool,
    /// The single-shot mode's second timer: one prescaled clock after a
    /// launch, `CTO` goes high. `None` when nothing is pending.
    one_shot: Option<u32>,
    /// The `CTO` pin, before the enable that [`Mc6846::cto`] applies.
    cto: bool,
    /// Whether a read of `CSR` has seen the timer's flag set and so armed its
    /// clearing. MAME's `m_csr0_to_be_cleared`.
    status_seen: bool,
    /// Whether a timer mode neither this nor MAME implements was asked for.
    unimplemented_mode: bool,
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

/// The timer's mode, `TCR & $38`, as MAME's `MODE` macro computes it.
mod mode {
    /// Continuous. Two encodings, one behaviour.
    pub const CONTINUOUS: u8 = 0x00;
    pub const CONTINUOUS_ALT: u8 = 0x10;
    /// Cascaded single-shot.
    pub const CASCADED: u8 = 0x20;
    /// Single-shot.
    pub const SINGLE_SHOT: u8 = 0x30;
}

/// `PCR` bit 7: while it is set the port section is held in reset.
const PCR_RESET: u8 = 0x80;
/// `PCR` bit 0: let a `CP1` edge reach the interrupt output.
const PCR_CP1_IRQ_ENABLE: u8 = 0x01;
/// `PCR` bit 3: the same for `CP2`, and the level `CP2` drives as an output.
const PCR_CP2_IRQ_ENABLE: u8 = 0x08;
/// `PCR` bit 5: `CP2` is an output, and cannot raise an interrupt.
const PCR_CP2_OUTPUT: u8 = 0x20;
/// `PCR` bit 4, with `CP2` an output: direct mode, the pin follows bit 3.
/// Clear, it would be the handshake modes, not implemented here (not used in the TO7/70).
const PCR_CP2_DIRECT: u8 = 0x10;

/// `CSR` bit 0: the timer has expired since it was last acknowledged.
const CSR_TIMER: u8 = 0x01;
/// `CSR` bit 1: a `CP1` edge. Never set on a TO7/70 — see the module docs.
const CSR_CP1: u8 = 0x02;
/// `CSR` bit 2: a `CP2` edge. Never set on a TO7/70 either.
const CSR_CP2: u8 = 0x04;
/// `CSR` bit 7: the composite interrupt flag, and the `IRQ` output with it.
const CSR_COMPOSITE: u8 = 0x80;

/// `TCR` bit 0: hold the timer in preset instead of running it.
const TCR_PRESET: u8 = 0x01;
/// `TCR` bit 2: eight clocks to the count instead of one.
const TCR_DIV8: u8 = 0x04;
/// `TCR` bit 6: let the timer's flag reach the interrupt output.
const TCR_IRQ_ENABLE: u8 = 0x40;
/// `TCR` bit 7: `CTO` enable, and the level the cascaded mode drives.
const TCR_OUT_ENABLE: u8 = 0x80;
/// `TCR` bits 3 to 5: the mode.
const TCR_MODE: u8 = 0x38;

/// What the timer control register reads as before anything programs it.
///
/// MAME's `device_reset` puts a 1 there: the timer held in preset.
const TCR_AT_RESET: u8 = 0x01;

/// What the latch and the preset hold before anything programs them.
///
/// The chip comes up with both all ones, and with no timer running a read of
/// the counter returns the preset. Reading zero here would be a value the
/// oracle never produces.
const COUNTER_AT_RESET: u16 = 0xFFFF;

impl Default for Mc6846 {
    fn default() -> Self {
        Self::new()
    }
}

impl Mc6846 {
    /// The chip as it comes out of reset: port held in reset, timer stopped,
    /// nothing driven.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            csr: 0,
            pcr: PCR_RESET,
            ddr: 0,
            pdr: 0,
            tcr: TCR_AT_RESET,
            cp2: false,
            latch: COUNTER_AT_RESET,
            preset: COUNTER_AT_RESET,
            time_msb: 0,
            remaining: 0,
            started: false,
            one_shot: None,
            cto: false,
            status_seen: false,
            unimplemented_mode: false,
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

    /// The `CTO` pin, as the outside world sees it.
    ///
    /// MAME's `CTO` macro: driven only in the single-shot mode or while `TCR`
    /// bit 7 enables it, and low otherwise. On a TO7/70 it goes to the
    /// cassette output, which nothing reads yet.
    #[must_use]
    pub const fn cto(&self) -> bool {
        if self.mode() == mode::SINGLE_SHOT || self.tcr & TCR_OUT_ENABLE != 0 {
            self.cto
        } else {
            false
        }
    }

    /// The level on the `CP2` pin: the buzzer.
    #[must_use]
    pub const fn cp2(&self) -> bool {
        self.cp2
    }

    /// Whether the chip is asserting its interrupt output.
    ///
    /// `update_irq`'s `cif`, term for term. On this machine only the timer's
    /// can ever be true.
    #[must_use]
    pub const fn irq(&self) -> bool {
        (self.csr & CSR_TIMER != 0 && self.tcr & TCR_IRQ_ENABLE != 0)
            || (self.csr & CSR_CP1 != 0 && self.pcr & PCR_CP1_IRQ_ENABLE != 0)
            || (self.csr & CSR_CP2 != 0
                && self.pcr & PCR_CP2_IRQ_ENABLE != 0
                && self.pcr & PCR_CP2_OUTPUT == 0)
    }

    /// Whether a timer mode neither this chip nor MAME implements has been
    /// asked for.
    ///
    /// Not an error and not a panic: the machine has to keep running, and a
    /// divergence in the boot comparison is a better report than a crash.
    #[must_use]
    pub const fn unimplemented_mode(&self) -> bool {
        self.unimplemented_mode
    }

    /// The timer's mode, `TCR & $38`.
    const fn mode(&self) -> u8 {
        self.tcr & TCR_MODE
    }

    /// The prescaler: eight clocks to the count, or one.
    const fn factor(&self) -> u32 {
        if self.tcr & TCR_DIV8 != 0 { 8 } else { 1 }
    }

    /// What a read of the two counter registers reports.
    ///
    /// The remaining delay divided by the prescaler while the timer runs, and
    /// the preset while it does not — `mc6846_device::counter`.
    #[must_use]
    pub const fn counter(&self) -> u16 {
        if self.started {
            (self.remaining / self.factor()) as u16
        } else {
            self.preset
        }
    }

    /// The clocks left before the interval expires, for a test that wants the
    /// delay rather than the count.
    #[must_use]
    pub const fn remaining(&self) -> u32 {
        self.remaining
    }

    /// Whether the interval is running.
    #[must_use]
    pub const fn started(&self) -> bool {
        self.started
    }

    /// Advances the timer by `cycles` of its 1 MHz clock.
    ///
    /// A tick is a whole instruction's cycles, so an interval can expire more
    /// than once inside one — a preset of zero with no prescaler expires every
    /// clock. The loop is what makes one long instruction and several short
    /// ones come to the same thing.
    pub fn tick(&mut self, cycles: u32) {
        if let Some(left) = self.one_shot {
            if left <= cycles {
                self.one_shot = None;
                self.cto = true;
            } else {
                self.one_shot = Some(left - cycles);
            }
        }

        let mut left = cycles;
        while self.started && left > 0 {
            if self.remaining > left {
                self.remaining -= left;
                return;
            }
            left -= self.remaining;
            self.expire();
        }
    }

    /// What happens when the interval runs out: `mc6846_device::timer_expire`.
    ///
    /// The reload comes from the **latch**, not from the preset a launch used,
    /// which is what lets a program change the period for the next cycle
    /// without disturbing the one running.
    fn expire(&mut self) {
        self.preset = self.latch;

        match self.mode() {
            mode::CONTINUOUS | mode::CONTINUOUS_ALT => self.cto = !self.cto,
            mode::CASCADED => self.cto = self.tcr & TCR_OUT_ENABLE != 0,
            mode::SINGLE_SHOT => self.cto = false,
            _ => {
                self.stop_unimplemented();
                return;
            }
        }

        self.remaining = self.factor() * (u32::from(self.latch) + 1);
        self.csr |= CSR_TIMER;
    }

    /// Starts the interval: `mc6846_device::timer_launch`.
    fn launch(&mut self) {
        match self.mode() {
            mode::CONTINUOUS | mode::CONTINUOUS_ALT => self.cto = false,
            // The cascaded mode leaves `CTO` where it stands.
            mode::CASCADED => {}
            mode::SINGLE_SHOT => {
                self.cto = false;
                self.one_shot = Some(self.factor());
            }
            _ => {
                self.stop_unimplemented();
                return;
            }
        }

        self.remaining = self.factor() * (u32::from(self.preset) + 1);
        self.started = true;
        self.csr &= !CSR_TIMER;
    }

    /// A mode neither MAME nor this implements: the timer stops rather than
    /// pretending to be one of the modes that do.
    fn stop_unimplemented(&mut self) {
        self.unimplemented_mode = true;
        self.started = false;
        self.one_shot = None;
        self.remaining = 0;
    }

    /// Reads a register **without any of the side effects a read has**, for
    /// inspection.
    ///
    /// See [`crate::machine::Machine::peek`]: reading the counter through
    /// [`Mc6846::read`] can acknowledge the timer's flag, so a debugger coming
    /// through there would clear what it was trying to look at.
    ///
    /// `pins` is what the outside world is driving on the port, supplied
    /// rather than stored — the same rule [`crate::pia`] states and for the
    /// same reason. On a TO7/70 the only pin anything drives is bit 1, the
    /// light pen's button.
    #[must_use]
    pub const fn peek(&self, offset: u16, pins: u8) -> u8 {
        match offset & 7 {
            reg::CSR | reg::CSR_ALIAS => self.status(),
            reg::PCR => self.pcr,
            reg::DDR => self.ddr,
            // MAME's `PORT` macro: `(m_pdr & m_ddr) | (m_in_port_cb(0) &
            // ~m_ddr)`. An earlier comment here claimed the `to770` registers
            // no input callback; it does — `to7_base` sets `in_port` to
            // `to7_timer_port_in`, and `to770` inherits it.
            reg::PDR => self.port_output() | (pins & !self.ddr),
            reg::TCR => self.tcr,
            reg::COUNTER_HI => (self.counter() >> 8) as u8,
            reg::COUNTER_LO => self.counter() as u8,
            _ => unreachable!(),
        }
    }

    /// The status register as it reads: the source flags, plus the composite
    /// one recomputed from them.
    ///
    /// MAME stores bit 7 in `m_csr` and refreshes it in `update_irq`. Deriving
    /// it means the bit and [`Mc6846::irq`] cannot disagree.
    const fn status(&self) -> u8 {
        if self.irq() {
            self.csr | CSR_COMPOSITE
        } else {
            self.csr
        }
    }

    /// Reads a register, with everything reading one really does.
    ///
    /// The acknowledgement is two steps of one gesture: **reading `CSR` arms
    /// the clearing, reading either counter register performs it**. A handler
    /// that reads the counter without having read the status first leaves the
    /// flag standing — the chip's way of making sure the status was seen.
    /// `m_csr0_to_be_cleared` is MAME's name for the arming.
    pub const fn read(&mut self, offset: u16, pins: u8) -> u8 {
        let value = self.peek(offset, pins);
        match offset & 7 {
            reg::CSR | reg::CSR_ALIAS => self.status_seen = self.csr & CSR_TIMER != 0,
            reg::COUNTER_HI | reg::COUNTER_LO => {
                if self.status_seen {
                    self.csr &= !CSR_TIMER;
                    self.status_seen = false;
                }
            }
            _ => {}
        }
        value
    }

    /// Writes one of the eight registers.
    pub fn write(&mut self, offset: u16, value: u8) {
        match offset & 7 {
            // The status register is read-only.
            reg::CSR | reg::CSR_ALIAS => {}
            reg::PCR => {
                self.pcr = value;
                // Setting the reset bit clears the port, and the two line
                // flags with it. Releasing it restores nothing: the program is
                // expected to write both registers afterwards, which is
                // exactly what the monitor does.
                if value & PCR_RESET != 0 {
                    self.pdr = 0;
                    self.ddr = 0;
                    self.csr &= !(CSR_CP1 | CSR_CP2);
                }
                // `CP2` as a direct output follows bit 3. The port's reset bit does not
                // hold it, so a `PCR` that resets the port can still move the buzzer.
                if value & PCR_CP2_OUTPUT != 0 && value & PCR_CP2_DIRECT != 0 {
                    self.cp2 = value & PCR_CP2_IRQ_ENABLE != 0;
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
            reg::TCR => {
                self.tcr = value;
                if value & TCR_PRESET != 0 {
                    // Initialised, not running.
                    self.preset = self.latch;
                    self.csr &= !CSR_TIMER;
                    if self.mode() != mode::CASCADED {
                        self.cto = false;
                    }
                    self.started = false;
                    self.one_shot = None;
                    self.remaining = 0;
                } else if !self.started {
                    self.launch();
                }
            }
            reg::COUNTER_HI => self.time_msb = value,
            reg::COUNTER_LO => {
                self.latch = ((self.time_msb as u16) << 8) | value as u16;
                // A counter write initialises the timer only while every mode
                // bit is clear. In any other mode it loads the latch and
                // leaves a running interval alone.
                if self.tcr & TCR_MODE == 0 {
                    self.preset = self.latch;
                    self.csr &= !CSR_TIMER;
                    self.cto = false;
                    if self.tcr & TCR_PRESET == 0 {
                        self.launch();
                    }
                }
            }
            _ => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes the two counter registers as a program does: high byte, then
    /// low.
    fn load_counter(chip: &mut Mc6846, value: u16) {
        chip.write(reg::COUNTER_HI, (value >> 8) as u8);
        chip.write(reg::COUNTER_LO, value as u8);
    }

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
        assert_eq!(chip.read(reg::PDR, 0), 0);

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
        assert_eq!(chip.read(reg::PDR, 0), 0x7D, "bits 1 and 7 are inputs");
        assert_eq!(chip.read(reg::DDR, 0), 0x7D);
        assert_eq!(chip.read(reg::PCR, 0), 0x38);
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
        assert_eq!(chip.read(reg::DDR, 0), 0);
    }

    /// Out of reset the timer is held in preset, and both halves of the
    /// counter read the latch's all-ones. These are the values MAME's
    /// `device_reset` leaves, and inventing others would diverge for a reason
    /// that has nothing to do with the timer.
    #[test]
    fn the_timer_comes_out_of_reset_stopped_and_all_ones() {
        let mut chip = Mc6846::new();
        assert_eq!(chip.read(reg::CSR, 0), 0);
        assert_eq!(chip.read(reg::CSR_ALIAS, 0), 0);
        assert_eq!(chip.read(reg::TCR, 0), 0x01);
        assert_eq!(chip.read(reg::COUNTER_HI, 0), 0xFF);
        assert_eq!(chip.read(reg::COUNTER_LO, 0), 0xFF);
        assert!(!chip.started());
        assert!(!chip.irq());
    }

    /// A stopped timer does not count, however long the machine runs.
    #[test]
    fn a_timer_held_in_preset_ignores_the_clock() {
        let mut chip = Mc6846::new();
        load_counter(&mut chip, 100);
        chip.tick(10_000);
        assert_eq!(chip.counter(), 100, "the preset, unmoved");
        assert!(!chip.irq());
    }

    /// The rate, checked at the clock rather than at the interrupt: a launched
    /// timer's count falls by one per cycle.
    #[test]
    fn the_counter_falls_one_per_cycle() {
        let mut chip = Mc6846::new();
        load_counter(&mut chip, 1000);
        chip.write(reg::TCR, 0x00); // continuous, no prescaler, launch

        // The interval is `preset + 1` clocks and the count is what remains
        // of it, so a freshly launched timer reads one *above* its preset.
        // MAME's `counter()` does the same division and says the same thing.
        assert_eq!(chip.counter(), 1001, "the launch has not consumed a cycle");
        chip.tick(1);
        assert_eq!(chip.counter(), 1000);
        chip.tick(499);
        assert_eq!(chip.counter(), 501);
    }

    /// `TCR` bit 2 is a ÷8 prescaler: eight cycles to the count, and an
    /// interval eight times as long.
    #[test]
    fn the_prescaler_divides_the_clock_by_eight() {
        let mut chip = Mc6846::new();
        load_counter(&mut chip, 10);
        chip.write(reg::TCR, TCR_DIV8); // continuous, ÷8, launch

        assert_eq!(chip.remaining(), 8 * 11, "FACTOR * (preset + 1)");
        chip.tick(8);
        assert_eq!(chip.counter(), 10, "one count is eight cycles");
        chip.tick(8);
        assert_eq!(chip.counter(), 9);
    }

    /// The interval is `preset + 1` clocks, and the flag lands exactly there —
    /// not a cycle before, not a cycle after.
    #[test]
    fn the_flag_is_raised_after_preset_plus_one_clocks() {
        let mut chip = Mc6846::new();
        load_counter(&mut chip, 9);
        chip.write(reg::TCR, TCR_IRQ_ENABLE); // continuous, interrupt enabled

        chip.tick(9);
        assert!(!chip.irq(), "nine cycles is one short");
        chip.tick(1);
        assert!(chip.irq(), "and the tenth expires it");
        assert_eq!(chip.read(reg::CSR, 0) & CSR_TIMER, CSR_TIMER);
    }

    /// The flag sets whatever `TCR` bit 6 says; the enable decides only
    /// whether it reaches the pin. Same chip, same tick, two answers.
    #[test]
    fn the_enable_gates_the_output_and_not_the_flag() {
        let mut chip = Mc6846::new();
        load_counter(&mut chip, 4);
        chip.write(reg::TCR, 0x00); // continuous, interrupt disabled
        chip.tick(5);

        assert!(!chip.irq(), "the interrupt is not enabled");
        assert_eq!(
            chip.read(reg::CSR, 0) & CSR_TIMER,
            CSR_TIMER,
            "the flag is set"
        );
        assert_eq!(
            chip.read(reg::CSR, 0) & CSR_COMPOSITE,
            0,
            "and the composite flag follows the output, not the source"
        );
    }

    /// A continuous timer reloads from the latch and keeps going, and `CTO`
    /// toggles on every expiry — which is how it makes a square wave.
    #[test]
    fn a_continuous_timer_reloads_and_toggles_cto() {
        let mut chip = Mc6846::new();
        load_counter(&mut chip, 3);
        chip.write(reg::TCR, TCR_OUT_ENABLE); // continuous, CTO enabled

        assert!(!chip.cto());
        for expiry in 1..=6 {
            chip.tick(4); // preset + 1
            assert_eq!(chip.cto(), expiry % 2 == 1, "after expiry {expiry}");
            assert!(chip.started(), "a continuous timer does not stop");
            assert_eq!(chip.counter(), 4, "reloaded from the latch, plus one");
        }
    }

    /// The reload comes from the latch, so a counter written mid-interval
    /// changes the *next* period and not the one running.
    ///
    /// The latch is only written straight through to the preset while every
    /// mode bit is clear, which is why this test uses the alternative
    /// continuous encoding: there, a write reaches the latch alone.
    #[test]
    fn a_counter_written_mid_interval_takes_effect_at_the_next_reload() {
        let mut chip = Mc6846::new();
        load_counter(&mut chip, 99);
        chip.write(reg::TCR, mode::CONTINUOUS_ALT);
        chip.tick(50);

        load_counter(&mut chip, 9);
        assert_eq!(chip.counter(), 50, "the running interval is untouched");
        chip.tick(50);
        assert_eq!(chip.counter(), 10, "and the reload took the new latch");
    }

    /// The acknowledgement is a read of `CSR` *then* a read of the counter.
    /// Either alone leaves the flag standing, which is the whole point of the
    /// two-step: a handler cannot clear a status it never looked at.
    #[test]
    fn the_flag_clears_only_after_the_status_has_been_read() {
        let mut chip = Mc6846::new();
        load_counter(&mut chip, 1);
        chip.write(reg::TCR, TCR_IRQ_ENABLE);
        chip.tick(2);
        assert!(chip.irq());

        chip.read(reg::COUNTER_LO, 0);
        assert!(chip.irq(), "the counter alone acknowledges nothing");

        chip.read(reg::CSR, 0);
        assert!(chip.irq(), "the status alone only arms the clearing");

        chip.read(reg::COUNTER_LO, 0);
        assert!(!chip.irq(), "and the pair puts it down");
    }

    /// Looking is not acknowledging: `peek` is what a debugger uses, and it
    /// must leave the flag exactly where it found it.
    #[test]
    fn peeking_the_counter_acknowledges_nothing() {
        let mut chip = Mc6846::new();
        load_counter(&mut chip, 1);
        chip.write(reg::TCR, TCR_IRQ_ENABLE);
        chip.tick(2);

        chip.read(reg::CSR, 0);
        let _ = chip.peek(reg::COUNTER_LO, 0);
        let _ = chip.peek(reg::COUNTER_HI, 0);
        assert!(chip.irq(), "peeking is not reading");
    }

    /// A single-shot timer expires once, drives `CTO` high one prescaled clock
    /// after the launch and low again at the expiry.
    #[test]
    fn the_single_shot_mode_pulses_cto_once() {
        let mut chip = Mc6846::new();
        load_counter(&mut chip, 5);
        chip.write(reg::TCR, mode::SINGLE_SHOT);

        assert!(!chip.cto(), "low at the launch");
        chip.tick(1);
        assert!(chip.cto(), "high one clock later");
        chip.tick(4);
        assert!(chip.cto(), "still high through the interval");
        chip.tick(1);
        assert!(!chip.cto(), "and low at the expiry");
        assert_eq!(chip.read(reg::CSR, 0) & CSR_TIMER, CSR_TIMER);
    }

    /// The cascaded mode drives `CTO` from `TCR` bit 7 rather than toggling
    /// it, and a launch leaves the pin alone.
    #[test]
    fn the_cascaded_mode_drives_cto_from_the_control_register() {
        let mut chip = Mc6846::new();
        load_counter(&mut chip, 2);
        chip.write(reg::TCR, mode::CASCADED | TCR_OUT_ENABLE);
        chip.tick(3);
        assert!(chip.cto(), "bit 7 set, so the expiry drives it high");

        let mut chip = Mc6846::new();
        load_counter(&mut chip, 2);
        chip.write(reg::TCR, mode::CASCADED);
        chip.tick(3);
        assert!(
            !chip.cto(),
            "bit 7 clear, and the pin is not enabled either"
        );
    }

    /// The four comparison modes are not implemented. The timer stops and says
    /// so, instead of behaving like a mode it is not.
    #[test]
    fn the_comparison_modes_stop_the_timer_and_are_reported() {
        for mode in [0x08, 0x18, 0x28, 0x38] {
            let mut chip = Mc6846::new();
            load_counter(&mut chip, 10);
            chip.write(reg::TCR, mode);
            chip.tick(1000);

            assert!(!chip.started(), "mode {mode:#04X} must not run");
            assert!(!chip.irq(), "and must not interrupt");
            assert!(
                chip.unimplemented_mode(),
                "mode {mode:#04X} goes unreported"
            );
        }
    }

    /// The modes that *are* implemented do not raise the flag that reports an
    /// unimplemented one — a check that the report means something.
    #[test]
    fn the_implemented_modes_are_not_reported_as_missing() {
        for mode in [
            mode::CONTINUOUS,
            mode::CONTINUOUS_ALT,
            mode::CASCADED,
            mode::SINGLE_SHOT,
        ] {
            let mut chip = Mc6846::new();
            load_counter(&mut chip, 3);
            chip.write(reg::TCR, mode);
            chip.tick(100);
            assert!(!chip.unimplemented_mode(), "mode {mode:#04X}");
        }
    }

    /// A tick longer than the interval expires it as many times as it
    /// contains: one instruction of twenty cycles and twenty of one must leave
    /// the same chip.
    #[test]
    fn a_long_tick_expires_the_interval_as_often_as_it_contains_it() {
        let mut coarse = Mc6846::new();
        load_counter(&mut coarse, 1);
        coarse.write(reg::TCR, TCR_OUT_ENABLE);
        coarse.tick(20);

        let mut fine = Mc6846::new();
        load_counter(&mut fine, 1);
        fine.write(reg::TCR, TCR_OUT_ENABLE);
        for _ in 0..20 {
            fine.tick(1);
        }

        assert_eq!(coarse.counter(), fine.counter());
        assert_eq!(coarse.cto(), fine.cto(), "ten toggles, either way");
        assert_eq!(coarse.remaining(), fine.remaining());
    }

    /// Writing `TCR` with bit 0 set stops a running timer and puts the latch
    /// back in the preset.
    #[test]
    fn the_preset_bit_stops_a_running_timer() {
        let mut chip = Mc6846::new();
        load_counter(&mut chip, 100);
        chip.write(reg::TCR, 0x00);
        chip.tick(60);
        assert_eq!(chip.counter(), 41);

        chip.write(reg::TCR, TCR_PRESET);
        assert!(!chip.started());
        assert_eq!(chip.counter(), 100, "back to the latch");
        chip.tick(10_000);
        assert_eq!(chip.counter(), 100, "and stopped for good");
    }

    /// The monitor's own boot write, `PCR = $38`, makes `CP2` a direct output
    /// and drives it high: the buzzer rests high on a running machine.
    #[test]
    fn the_monitors_pcr_drives_cp2_high() {
        let mut chip = Mc6846::new();
        assert!(
            !chip.cp2(),
            "low out of reset, as MAME's `device_reset` has it"
        );

        chip.write(reg::PCR, 0x38);

        assert!(chip.cp2());
    }

    /// With bits 5 and 4 set, bit 3 is the level and nothing else is: `$30`
    /// differs from `$38` in that bit alone.
    #[test]
    fn a_direct_output_follows_bit_three() {
        let mut chip = Mc6846::new();

        chip.write(reg::PCR, 0x38);
        assert!(chip.cp2());
        chip.write(reg::PCR, 0x30);
        assert!(!chip.cp2());
    }

    /// Bit 4 clear is a handshake mode and bit 5 clear makes `CP2` an input.
    /// Neither drives the pin, so it stays where the last direct write left
    /// it — checked from both levels, since a write that forced either one
    /// would pass from the other.
    #[test]
    fn the_handshake_and_input_modes_leave_cp2_where_it_was() {
        for (setup, level) in [(0x38, true), (0x30, false)] {
            let mut chip = Mc6846::new();
            chip.write(reg::PCR, setup);

            for value in [0x20, 0x28, 0x18, 0x08] {
                chip.write(reg::PCR, value);
                assert_eq!(chip.cp2(), level, "PCR = ${value:02X} from {level}");
            }
        }
    }

    /// The port refuses writes while `PCR` bit 7 holds it in reset, and `CP2`
    /// does not: MAME tests `CP2` after the reset block rather than inside it.
    #[test]
    fn the_port_reset_does_not_hold_cp2() {
        let mut chip = Mc6846::new();

        chip.write(reg::PCR, 0xB8);

        assert!(chip.cp2());
    }

    /// Every `PCR` value, from either level. The expectation is the rule as
    /// the datasheet states it, by bit number — bits 5 and 4 both set make
    /// `CP2` a direct output at the level of bit 3, and anything else leaves
    /// it alone — rather than the masks `write` uses.
    #[test]
    fn cp2_follows_bit_three_exactly_when_bits_five_and_four_are_set() {
        for start in [false, true] {
            for value in 0..=255u8 {
                let mut chip = Mc6846::new();
                chip.write(reg::PCR, if start { 0x38 } else { 0x30 });

                chip.write(reg::PCR, value);

                let direct_output = (value >> 4) & 0b11 == 0b11;
                let expected = if direct_output {
                    (value >> 3) & 1 == 1
                } else {
                    start
                };
                assert_eq!(chip.cp2(), expected, "PCR = ${value:02X} from {start}");
            }
        }
    }
}
