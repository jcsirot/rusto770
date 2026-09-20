//! The condition code register (CC).

/// The 6809 CC register.
///
/// ```text
///  7   6   5   4   3   2   1   0
/// ┌───┬───┬───┬───┬───┬───┬───┬───┐
/// │ E │ F │ H │ I │ N │ Z │ V │ C │
/// └───┴───┴───┴───┴───┴───┴───┴───┘
///   │   │   │   │   │   │   │   └── Carry
///   │   │   │   │   │   │   └────── oVerflow (signed overflow)
///   │   │   │   │   │   └────────── Zero
///   │   │   │   │   └────────────── Negative
///   │   │   │   └────────────────── Interrupt mask (IRQ masked when 1)
///   │   │   └────────────────────── Half carry (carry from bit 3 to 4, for DAA)
///   │   └────────────────────────── Fast interrupt mask (FIRQ masked when 1)
///   └───────────────────────────── Entire (the full state was pushed)
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(transparent)]
pub struct Ccr(pub u8);

impl Ccr {
    pub const C: u8 = 0b0000_0001;
    pub const V: u8 = 0b0000_0010;
    pub const Z: u8 = 0b0000_0100;
    pub const N: u8 = 0b0000_1000;
    pub const I: u8 = 0b0001_0000;
    pub const H: u8 = 0b0010_0000;
    pub const F: u8 = 0b0100_0000;
    pub const E: u8 = 0b1000_0000;

    /// The state after RESET: FIRQ and IRQ masked, the rest undefined (zero here).
    pub const RESET: Self = Self(Self::F | Self::I);

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn contains(self, mask: u8) -> bool {
        self.0 & mask != 0
    }

    pub const fn set(&mut self, mask: u8) {
        self.0 |= mask;
    }

    pub const fn clear(&mut self, mask: u8) {
        self.0 &= !mask;
    }

    /// Sets the bits of `mask` to `value`. The mandatory path for every
    /// instruction that computes a flag.
    pub const fn set_to(&mut self, mask: u8, value: bool) {
        if value {
            self.0 |= mask;
        } else {
            self.0 &= !mask;
        }
    }

    #[must_use]
    pub const fn carry(self) -> bool {
        self.contains(Self::C)
    }
    #[must_use]
    pub const fn overflow(self) -> bool {
        self.contains(Self::V)
    }
    #[must_use]
    pub const fn zero(self) -> bool {
        self.contains(Self::Z)
    }
    #[must_use]
    pub const fn negative(self) -> bool {
        self.contains(Self::N)
    }
    #[must_use]
    pub const fn irq_masked(self) -> bool {
        self.contains(Self::I)
    }
    #[must_use]
    pub const fn firq_masked(self) -> bool {
        self.contains(Self::F)
    }
    #[must_use]
    pub const fn entire(self) -> bool {
        self.contains(Self::E)
    }
}

impl From<u8> for Ccr {
    fn from(v: u8) -> Self {
        Self(v)
    }
}

impl From<Ccr> for u8 {
    fn from(v: Ccr) -> Self {
        v.0
    }
}

/// Displays `EFHINZVC` with an uppercase letter for a bit set to 1 and a dot
/// for a bit set to 0 — the debug trace format.
impl core::fmt::Display for Ccr {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        const NAMES: [(u8, char); 8] = [
            (Ccr::E, 'E'),
            (Ccr::F, 'F'),
            (Ccr::H, 'H'),
            (Ccr::I, 'I'),
            (Ccr::N, 'N'),
            (Ccr::Z, 'Z'),
            (Ccr::V, 'V'),
            (Ccr::C, 'C'),
        ];
        for (mask, name) in NAMES {
            let c = if self.contains(mask) { name } else { '.' };
            write!(f, "{c}")?;
        }
        Ok(())
    }
}

impl core::fmt::Debug for Ccr {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Ccr({:02X} {self})", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_to_sets_and_clears() {
        let mut cc = Ccr(0);
        cc.set_to(Ccr::Z, true);
        assert!(cc.zero());
        cc.set_to(Ccr::Z, false);
        assert!(!cc.zero());
    }

    #[test]
    fn reset_masks_both_interrupts() {
        assert!(Ccr::RESET.firq_masked());
        assert!(Ccr::RESET.irq_masked());
        assert!(!Ccr::RESET.entire());
    }

    #[cfg(feature = "std")]
    #[test]
    fn readable_display() {
        assert_eq!(Ccr(0b1010_0101).to_string(), "E.H..Z.C");
        assert_eq!(Ccr(0).to_string(), "........");
        assert_eq!(Ccr(0xFF).to_string(), "EFHINZVC");
    }
}
