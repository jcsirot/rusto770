//! The push/pull register set, and the order the 6809 stacks things in.
//!
//! Like [`crate::indexed`], this module is **pure**: it describes what a
//! postbyte names and in which order, without touching the CPU or the bus.
//! Execution lives in [`crate::exec`], and the disassembler will print from the
//! same description.
//!
//! # Why the order matters more than it looks
//!
//! `PSHS` and `PULS` walk the register list in opposite directions, so a push
//! and a pull with the same mask round-trip even if *both* are wrong in the
//! same way. The same trap waits one level up: an interrupt pushes and `RTI`
//! pulls, and two matching mistakes cancel out perfectly.
//!
//! A round-trip test therefore proves nothing about the order. Only reading the
//! bytes off the stack does — see `the_stack_layout_matches_the_datasheet` in
//! the integration tests.

/// Which stack pointer an instruction operates on.
///
/// The 6809 has two, and each push instruction can stack *the other* one —
/// never itself. `PSHS` stacks U, `PSHU` stacks S.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackReg {
    /// The system stack, `S`. Interrupts always use this one.
    S,
    /// The user stack, `U`.
    U,
}

impl StackReg {
    /// The register that bit 6 of a postbyte names for this stack: the other
    /// one.
    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::S => Self::U,
            Self::U => Self::S,
        }
    }
}

impl core::fmt::Display for StackReg {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::S => "S",
            Self::U => "U",
        })
    }
}

/// One register a push/pull postbyte can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackedReg {
    Pc,
    /// Whichever stack pointer the instruction is *not* using.
    OtherStack,
    Y,
    X,
    Dp,
    B,
    A,
    Cc,
}

impl StackedReg {
    /// The postbyte bit that names this register.
    #[must_use]
    pub const fn mask(self) -> u8 {
        match self {
            Self::Cc => 0b0000_0001,
            Self::A => 0b0000_0010,
            Self::B => 0b0000_0100,
            Self::Dp => 0b0000_1000,
            Self::X => 0b0001_0000,
            Self::Y => 0b0010_0000,
            Self::OtherStack => 0b0100_0000,
            Self::Pc => 0b1000_0000,
        }
    }

    /// How many bytes it occupies on the stack.
    #[must_use]
    pub const fn width(self) -> u8 {
        match self {
            Self::Cc | Self::A | Self::B | Self::Dp => 1,
            Self::X | Self::Y | Self::OtherStack | Self::Pc => 2,
        }
    }
}

/// The registers in the order `PSHS` stacks them.
///
/// Highest bit first, so that after the push the stack reads back in bit order
/// from the low address upwards. `PULS` walks this list backwards.
///
/// Source: MC6809 datasheet, the `PSHS` / `PULS` stacking diagram.
pub const PUSH_ORDER: [StackedReg; 8] = [
    StackedReg::Pc,
    StackedReg::OtherStack,
    StackedReg::Y,
    StackedReg::X,
    StackedReg::Dp,
    StackedReg::B,
    StackedReg::A,
    StackedReg::Cc,
];

/// A set of registers named by a push/pull postbyte.
///
/// ```text
///  7   6   5   4   3   2   1   0
/// ┌───┬───┬───┬───┬───┬───┬───┬───┐
/// │PC │U/S│ Y │ X │DP │ B │ A │CC │
/// └───┴───┴───┴───┴───┴───┴───┴───┘
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(transparent)]
pub struct RegisterSet(pub u8);

impl RegisterSet {
    /// Every register: what an interrupt stacks, and what `RTI` pulls back
    /// when it finds E set.
    pub const ALL: Self = Self(0xFF);

    /// What a `FIRQ` stacks, and what `RTI` pulls when it finds E clear.
    pub const FAST: Self = Self(StackedReg::Pc.mask() | StackedReg::Cc.mask());

    #[must_use]
    pub const fn contains(self, reg: StackedReg) -> bool {
        self.0 & reg.mask() != 0
    }

    /// The same set without `reg`.
    ///
    /// `RTI` needs this: it pulls CC first to read E, then pulls the rest.
    #[must_use]
    pub const fn without(self, reg: StackedReg) -> Self {
        Self(self.0 & !reg.mask())
    }

    /// How many bytes this set moves.
    ///
    /// The push and pull instructions charge one cycle per byte on top of
    /// their base cost, so this is also their variable cycle count.
    #[must_use]
    pub const fn byte_count(self) -> u8 {
        let mut total = 0;
        let mut i = 0;
        while i < PUSH_ORDER.len() {
            let reg = PUSH_ORDER[i];
            if self.0 & reg.mask() != 0 {
                total += reg.width();
            }
            i += 1;
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_set_moves_nothing() {
        assert_eq!(RegisterSet(0).byte_count(), 0);
    }

    #[test]
    fn the_full_set_is_twelve_bytes() {
        // CC, A, B, DP one byte each; X, Y, the other stack and PC two each.
        assert_eq!(RegisterSet::ALL.byte_count(), 12);
    }

    #[test]
    fn a_fast_interrupt_stacks_three_bytes() {
        assert_eq!(RegisterSet::FAST.byte_count(), 3, "PC and CC only");
    }

    #[test]
    fn each_register_has_the_width_its_size_implies() {
        for reg in PUSH_ORDER {
            let expected = match reg {
                StackedReg::Cc | StackedReg::A | StackedReg::B | StackedReg::Dp => 1,
                StackedReg::X | StackedReg::Y | StackedReg::OtherStack | StackedReg::Pc => 2,
            };
            assert_eq!(RegisterSet(reg.mask()).byte_count(), expected, "{reg:?}");
        }
    }

    #[test]
    fn the_push_order_covers_every_bit_exactly_once() {
        let mut seen = 0u8;
        for reg in PUSH_ORDER {
            assert_eq!(seen & reg.mask(), 0, "{reg:?} listed twice");
            seen |= reg.mask();
        }
        assert_eq!(seen, 0xFF, "some bit is missing from the push order");
    }

    #[test]
    fn the_push_order_runs_from_the_high_bit_down() {
        // PC first, CC last. Getting this backwards is the classic bug, and it
        // is invisible to any round-trip test.
        assert_eq!(PUSH_ORDER[0], StackedReg::Pc);
        assert_eq!(PUSH_ORDER[7], StackedReg::Cc);
        for pair in PUSH_ORDER.windows(2) {
            assert!(pair[0].mask() > pair[1].mask(), "the order must descend");
        }
    }

    #[test]
    fn without_removes_exactly_one_register() {
        let rest = RegisterSet::ALL.without(StackedReg::Cc);
        assert!(!rest.contains(StackedReg::Cc));
        assert_eq!(rest.byte_count(), 11, "twelve bytes less CC's one");
        for reg in PUSH_ORDER {
            if reg != StackedReg::Cc {
                assert!(rest.contains(reg), "{reg:?} should have survived");
            }
        }
    }

    #[test]
    fn each_stack_names_the_other_one() {
        assert_eq!(StackReg::S.other(), StackReg::U);
        assert_eq!(StackReg::U.other(), StackReg::S);
    }
}
