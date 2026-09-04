//! The MC6821 peripheral interface adapter.
//!
//! Two of these sit on a TO7/70 — the system PIA and the game PIA — so this is
//! one chip with two instances. The two halves of a 6821, A and B, are
//! identical apart from what they are wired to, so they are one type here as
//! well.
//!
//! # The input pins are supplied, not stored
//!
//! [`Pia::read`] takes the values on the port pins as an argument. The
//! alternative — a `set_input` the machine calls whenever something changes —
//! is a second copy of a value that can go stale, and going stale is silent.
//! The keyboard makes the point: which row answers depends on what port B is
//! *currently* driving, so the machine computes it at the moment of the read
//! and hands it over.
//!
//! # The acknowledgement is the read, and nothing else
//!
//! Reading a peripheral data register clears both interrupt flags of that
//! half. There is no acknowledge bit anywhere on the chip: a handler that
//! forgets the read re-enters for ever. This is what [`m6809::Bus::read`]
//! takes `&mut self` for, and it is the first code in this project that needs
//! it.
//!
//! # Register selection is not this module's business
//!
//! The four registers are in the datasheet's order here — `PRA`/`DDRA`, `CRA`,
//! `PRB`/`DDRB`, `CRB`. The TO7/70 wires the two select lines crossed over,
//! and that is a fact about the machine's address decoder, not about the chip:
//! [`crate::machine`] applies it.
//!
//! Everything here follows the MC6821 datasheet and MAME's `pia6821_device`,
//! which agree.

// Two pedantic lints have nothing useful to say about a device register file.
// The four booleans are four named flags of the real chip, and packing them
// into a byte would hide what they are; and a `Half` is seven bytes, one over
// the limit at which clippy would rather see it copied than borrowed, which is
// not a trade worth making for accessors that read like hardware.
#![allow(clippy::struct_excessive_bools, clippy::trivially_copy_pass_by_ref)]

/// The control register's bits, as the datasheet names them.
mod ctl {
    /// Enables the interrupt from the C1 line.
    pub const C1_IRQ_ENABLE: u8 = 0x01;
    /// Set: C1 triggers on a low-to-high transition. Clear: high-to-low.
    pub const C1_RISING: u8 = 0x02;
    /// Set: the data address is the peripheral register. Clear: the direction
    /// register.
    pub const DATA_SELECTED: u8 = 0x04;
    /// Enables the interrupt from the C2 line — only meaningful while C2 is an
    /// input.
    pub const C2_IRQ_ENABLE: u8 = 0x08;
    /// Set: C2 triggers on a low-to-high transition. Clear: high-to-low.
    pub const C2_RISING: u8 = 0x10;
    /// Set: C2 is an output and cannot raise an interrupt at all.
    pub const C2_OUTPUT: u8 = 0x20;
    /// The C2 interrupt flag. Read-only.
    pub const IRQ2_FLAG: u8 = 0x40;
    /// The C1 interrupt flag. Read-only.
    pub const IRQ1_FLAG: u8 = 0x80;
    /// What a write to the control register may change: everything but the two
    /// flags.
    pub const WRITABLE: u8 = 0x3F;
}

/// One half of the chip — port A with `CA1`/`CA2`, or port B with
/// `CB1`/`CB2`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Half {
    /// Data direction register: a one marks a pin an output.
    ddr: u8,
    /// The output register.
    out: u8,
    /// The control register, flags excluded — they live in `irq1` and `irq2`.
    ctl: u8,
    /// Set by a transition on C1, cleared by a read of the data register.
    irq1: bool,
    /// Set by a transition on C2 while C2 is an input, cleared the same way.
    irq2: bool,
    /// The last level seen on C1, so that a transition can be told from a
    /// level. Both lines are edge-triggered.
    c1: bool,
    c2: bool,
}

impl Half {
    /// What the CPU reads from the data address: the peripheral register or
    /// the direction register, whichever the control register selects.
    ///
    /// `pins` is what the outside world is driving. Output pins ignore it and
    /// read back the output register, which is what the datasheet specifies
    /// and what makes a port readable at all when nothing drives it.
    const fn data(&self, pins: u8) -> u8 {
        if self.ctl & ctl::DATA_SELECTED == 0 {
            self.ddr
        } else {
            (self.out & self.ddr) | (pins & !self.ddr)
        }
    }

    /// The control register as read: the stored bits plus the two flags.
    ///
    /// `IRQ2` only shows while C2 is an input. An output C2 has no transitions
    /// to report.
    const fn control(&self) -> u8 {
        let mut value = self.ctl;
        if self.irq1 {
            value |= ctl::IRQ1_FLAG;
        }
        if self.irq2 && self.ctl & ctl::C2_OUTPUT == 0 {
            value |= ctl::IRQ2_FLAG;
        }
        value
    }

    /// Whether this half is asserting its interrupt output.
    ///
    /// A flag on its own does nothing: the datasheet's `IRQA` is the OR of
    /// each flag *and* its enable bit. That is why a handler must both read
    /// the data register and leave the enable alone.
    const fn irq(&self) -> bool {
        (self.irq1 && self.ctl & ctl::C1_IRQ_ENABLE != 0)
            || (self.irq2 && self.ctl & ctl::C2_IRQ_ENABLE != 0)
    }

    /// Writes the data address: the peripheral register or the direction
    /// register, whichever is selected.
    const fn write_data(&mut self, value: u8) {
        if self.ctl & ctl::DATA_SELECTED == 0 {
            self.ddr = value;
        } else {
            self.out = value;
        }
    }

    /// Writes the control register. The two flags are read-only and a write
    /// cannot touch them — the only way to clear one is to read the data
    /// register.
    const fn write_control(&mut self, value: u8) {
        self.ctl = value & ctl::WRITABLE;
    }

    /// Drives the C1 line, which is edge-triggered.
    ///
    /// The flag is set on the transition the control register selects, and on
    /// no other. A line held at its active level fires once.
    const fn set_c1(&mut self, level: bool) {
        let rising = self.ctl & ctl::C1_RISING != 0;
        if level != self.c1 && level == rising {
            self.irq1 = true;
        }
        self.c1 = level;
    }

    /// Drives the C2 line. Same edge rule, and only while C2 is an input: as
    /// an output it is the chip driving the pin, not the world.
    const fn set_c2(&mut self, level: bool) {
        let rising = self.ctl & ctl::C2_RISING != 0;
        if self.ctl & ctl::C2_OUTPUT == 0 && level != self.c2 && level == rising {
            self.irq2 = true;
        }
        self.c2 = level;
    }

    /// What the output pins are driving.
    ///
    /// A pin that is an input drives nothing and reads as zero here, which is
    /// what MAME's `b_output` does and what the keyboard row select relies on.
    const fn output(&self) -> u8 {
        self.out & self.ddr
    }
}

/// Which register a read or write addresses, in the datasheet's order.
///
/// The machine's decoder is what turns an address into one of these; see
/// [`crate::machine`], because the TO7/70 does not wire them in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reg {
    /// Port A's data address: `PRA` or `DDRA`.
    DataA,
    ControlA,
    /// Port B's data address: `PRB` or `DDRB`.
    DataB,
    ControlB,
}

/// What the outside world is driving on the two ports.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pins {
    pub a: u8,
    pub b: u8,
}

/// One MC6821.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pia {
    pub a: Half,
    pub b: Half,
}

impl Pia {
    /// A chip out of reset: every register zero, both lines low, no flag set.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            a: Half {
                ddr: 0,
                out: 0,
                ctl: 0,
                irq1: false,
                irq2: false,
                c1: false,
                c2: false,
            },
            b: Half {
                ddr: 0,
                out: 0,
                ctl: 0,
                irq1: false,
                irq2: false,
                c1: false,
                c2: false,
            },
        }
    }

    /// Reads a register **without the side effect**, for inspection.
    ///
    /// See [`crate::machine::Machine::peek`]: a debugger that read through
    /// [`Pia::read`] would clear the very flags it was trying to look at.
    #[must_use]
    pub const fn peek(&self, reg: Reg, pins: Pins) -> u8 {
        match reg {
            Reg::DataA => self.a.data(pins.a),
            Reg::ControlA => self.a.control(),
            Reg::DataB => self.b.data(pins.b),
            Reg::ControlB => self.b.control(),
        }
    }

    /// Reads a register, with everything reading one really does.
    ///
    /// Reading either data register clears that half's two interrupt flags,
    /// and with them the interrupt output. That is the whole acknowledgement
    /// mechanism of this chip.
    pub const fn read(&mut self, reg: Reg, pins: Pins) -> u8 {
        let value = self.peek(reg, pins);
        match reg {
            Reg::DataA => {
                self.a.irq1 = false;
                self.a.irq2 = false;
            }
            Reg::DataB => {
                self.b.irq1 = false;
                self.b.irq2 = false;
            }
            Reg::ControlA | Reg::ControlB => {}
        }
        value
    }

    /// Writes a register.
    pub const fn write(&mut self, reg: Reg, value: u8) {
        match reg {
            Reg::DataA => self.a.write_data(value),
            Reg::ControlA => self.a.write_control(value),
            Reg::DataB => self.b.write_data(value),
            Reg::ControlB => self.b.write_control(value),
        }
    }

    /// Drives the `CA1` line.
    ///
    /// Edge-triggered: the flag is set on the transition the control register
    /// selects and on no other, so a line held at its active level fires once.
    ///
    /// On a TO7/70 the system PIA's `CA1` carries the 50 Hz video signal, and
    /// what drives it is the machine's [`crate::Clocked::tick`], once per
    /// instruction, from the frame clock in [`crate::frame`].
    pub const fn set_ca1(&mut self, level: bool) {
        self.a.set_c1(level);
    }

    /// Drives the `CB1` line.
    pub const fn set_cb1(&mut self, level: bool) {
        self.b.set_c1(level);
    }

    /// Drives the `CA2` line, which only listens while it is an input.
    pub const fn set_ca2(&mut self, level: bool) {
        self.a.set_c2(level);
    }

    /// Drives the `CB2` line.
    pub const fn set_cb2(&mut self, level: bool) {
        self.b.set_c2(level);
    }

    /// Whether the chip is asserting either of its two interrupt outputs.
    ///
    /// The TO7/70 wires `IRQA` and `IRQB` of a PIA to the same CPU line, so
    /// what the machine needs is the OR of the two.
    #[must_use]
    pub const fn irq(&self) -> bool {
        self.a.irq() || self.b.irq()
    }

    /// What port A's output pins are driving.
    #[must_use]
    pub const fn output_a(&self) -> u8 {
        self.a.output()
    }

    /// What port B's output pins are driving.
    #[must_use]
    pub const fn output_b(&self) -> u8 {
        self.b.output()
    }

    /// Port B's direction register, which on this machine is not only a
    /// direction register: its complement selects the RAM bank.
    #[must_use]
    pub const fn ddr_b(&self) -> u8 {
        self.b.ddr
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chip with port A's data register selected, which is where every
    /// program puts it before doing anything.
    fn with_data_selected() -> Pia {
        let mut pia = Pia::new();
        pia.write(Reg::ControlA, ctl::DATA_SELECTED);
        pia.write(Reg::ControlB, ctl::DATA_SELECTED);
        pia
    }

    const NO_PINS: Pins = Pins { a: 0, b: 0 };

    #[test]
    fn control_bit_two_switches_the_data_address_between_ddr_and_the_port() {
        let mut pia = Pia::new();
        // Out of reset the direction register is what answers, and it is zero.
        assert_eq!(pia.read(Reg::DataA, Pins { a: 0xFF, b: 0 }), 0x00);

        pia.write(Reg::DataA, 0x0F); // this is a DDR write
        assert_eq!(pia.read(Reg::DataA, NO_PINS), 0x0F);

        pia.write(Reg::ControlA, ctl::DATA_SELECTED);
        assert_eq!(
            pia.read(Reg::DataA, Pins { a: 0xF0, b: 0 }),
            0xF0,
            "now the pins answer, through the four input bits"
        );

        pia.write(Reg::ControlA, 0);
        assert_eq!(pia.read(Reg::DataA, NO_PINS), 0x0F, "and back to the DDR");
    }

    /// Output pins read back the output register; input pins read the world.
    #[test]
    fn the_direction_register_decides_which_half_of_a_read_comes_from_outside() {
        let mut pia = Pia::new();
        pia.write(Reg::DataA, 0x0F); // DDRA: low nibble is output
        pia.write(Reg::ControlA, ctl::DATA_SELECTED);
        pia.write(Reg::DataA, 0xAA); // the output register

        assert_eq!(pia.read(Reg::DataA, Pins { a: 0x55, b: 0 }), 0x5A);
    }

    #[test]
    fn a_transition_on_c1_sets_the_flag_only_on_the_selected_edge() {
        let mut pia = with_data_selected();
        pia.write(Reg::ControlA, ctl::DATA_SELECTED); // C1 on the falling edge

        pia.set_ca1(true);
        assert_eq!(pia.read(Reg::ControlA, NO_PINS) & ctl::IRQ1_FLAG, 0);
        pia.set_ca1(false);
        assert_ne!(
            pia.read(Reg::ControlA, NO_PINS) & ctl::IRQ1_FLAG,
            0,
            "high to low is the edge this control register asked for"
        );

        let mut pia = with_data_selected();
        pia.write(Reg::ControlA, ctl::DATA_SELECTED | ctl::C1_RISING);
        pia.set_ca1(true);
        assert_ne!(pia.read(Reg::ControlA, NO_PINS) & ctl::IRQ1_FLAG, 0);
    }

    /// The line is an edge, not a level: holding it fires once.
    #[test]
    fn a_line_held_at_its_active_level_sets_the_flag_once() {
        let mut pia = with_data_selected();
        pia.write(
            Reg::ControlA,
            ctl::DATA_SELECTED | ctl::C1_RISING | ctl::C1_IRQ_ENABLE,
        );

        pia.set_ca1(true);
        assert!(pia.irq());
        pia.read(Reg::DataA, NO_PINS);
        assert!(!pia.irq(), "the read acknowledged it");

        pia.set_ca1(true);
        assert!(!pia.irq(), "and the level alone does not set it again");
    }

    /// The whole reason `Bus::read` takes `&mut self`.
    #[test]
    fn reading_the_data_register_clears_both_flags_and_writing_control_does_not() {
        let mut pia = with_data_selected();
        pia.write(
            Reg::ControlA,
            ctl::DATA_SELECTED | ctl::C1_RISING | ctl::C2_RISING,
        );
        pia.set_ca1(true);
        pia.set_ca2(true);
        let flags = ctl::IRQ1_FLAG | ctl::IRQ2_FLAG;
        assert_eq!(pia.read(Reg::ControlA, NO_PINS) & flags, flags);

        // A write that tries to set both flag bits, and keeps C2 an input so
        // that both flags are still visible if they survive.
        pia.write(Reg::ControlA, !ctl::C2_OUTPUT);
        assert_eq!(
            pia.read(Reg::ControlA, NO_PINS) & flags,
            flags,
            "there is no acknowledge bit on this chip"
        );

        pia.write(
            Reg::ControlA,
            ctl::DATA_SELECTED | ctl::C1_RISING | ctl::C2_RISING,
        );
        pia.read(Reg::DataA, NO_PINS);
        assert_eq!(pia.read(Reg::ControlA, NO_PINS) & flags, 0);
    }

    #[test]
    fn the_flags_are_read_only_and_a_write_cannot_raise_one() {
        let mut pia = Pia::new();
        pia.write(Reg::ControlA, 0xFF);

        let control = pia.read(Reg::ControlA, NO_PINS);
        assert_eq!(control & (ctl::IRQ1_FLAG | ctl::IRQ2_FLAG), 0);
        assert_eq!(control, 0x3F, "the six writable bits, and no more");
        assert!(!pia.irq(), "enables without flags assert nothing");
    }

    #[test]
    fn the_interrupt_output_needs_a_flag_and_its_enable_bit() {
        let mut pia = with_data_selected();

        // The edge without the enable.
        pia.write(Reg::ControlA, ctl::DATA_SELECTED | ctl::C1_RISING);
        pia.set_ca1(true);
        assert!(!pia.irq(), "the flag is set, the interrupt is not enabled");

        // Enabling it afterwards asserts the line: the flag was there all
        // along, which is what the datasheet describes.
        pia.write(
            Reg::ControlA,
            ctl::DATA_SELECTED | ctl::C1_RISING | ctl::C1_IRQ_ENABLE,
        );
        assert!(pia.irq());
    }

    /// C2 as an output is the chip driving the pin, so the world cannot raise
    /// a flag on it — and no flag shows in the control register either.
    #[test]
    fn an_output_c2_reports_nothing() {
        let mut pia = with_data_selected();
        pia.write(
            Reg::ControlA,
            ctl::DATA_SELECTED | ctl::C2_OUTPUT | ctl::C2_RISING | ctl::C2_IRQ_ENABLE,
        );

        pia.set_ca2(true);
        assert_eq!(pia.read(Reg::ControlA, NO_PINS) & ctl::IRQ2_FLAG, 0);
        assert!(!pia.irq());
    }

    /// Only output pins drive anything, which is what the keyboard row select
    /// depends on.
    #[test]
    fn the_output_is_the_register_masked_by_the_direction() {
        let mut pia = Pia::new();
        pia.write(Reg::DataB, 0x0F); // DDRB
        pia.write(Reg::ControlB, ctl::DATA_SELECTED);
        pia.write(Reg::DataB, 0xF5);

        assert_eq!(pia.output_b(), 0x05);
        assert_eq!(pia.ddr_b(), 0x0F);
    }

    /// The two halves are one type, so they must not be one *instance*.
    #[test]
    fn the_two_halves_are_independent() {
        let mut pia = with_data_selected();
        pia.write(
            Reg::ControlA,
            ctl::DATA_SELECTED | ctl::C1_RISING | ctl::C1_IRQ_ENABLE,
        );
        pia.set_ca1(true);
        assert!(pia.irq());

        pia.read(Reg::DataB, NO_PINS);
        assert!(pia.irq(), "reading port B acknowledged nothing on port A");
        pia.read(Reg::DataA, NO_PINS);
        assert!(!pia.irq());
    }
}
