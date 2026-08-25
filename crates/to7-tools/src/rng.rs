//! A hand-rolled `SplitMix64`.
//!
//! The corpus has to be reproducible in five years, and that means not
//! depending on a crate's sampling algorithm staying the same. Sixteen lines
//! of arithmetic frozen here are worth more than a dependency: regenerating
//! the corpus from the same seed must produce byte-identical JSON, and the
//! only way to promise that is to own the generator.

/// `SplitMix64`, as published by Steele, Lea and Flood.
#[derive(Debug, Clone)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// A generator seeded from a constant in the source.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// The next 64 bits.
    pub const fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// The next byte.
    pub const fn next_u8(&mut self) -> u8 {
        self.next_u64() as u8
    }

    /// A value in `0..n`.
    ///
    /// Modulo, with the bias that implies. The bias is irrelevant here: `n` is
    /// never more than a few dozen, and nothing in the corpus depends on the
    /// distribution being uniform — only on it being varied and reproducible.
    ///
    /// # Panics
    ///
    /// If `n` is zero.
    pub const fn below(&mut self, n: u32) -> u32 {
        assert!(n != 0, "below(0) has no answer");
        (self.next_u64() % n as u64) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reference vector: `SplitMix64` seeded with zero. If this ever
    /// changes, every committed corpus stops being reproducible.
    #[test]
    fn the_published_reference_vector_still_holds() {
        let mut rng = SplitMix64::new(0);
        assert_eq!(rng.next_u64(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(rng.next_u64(), 0x6E78_9E6A_A1B9_65F4);
        assert_eq!(rng.next_u64(), 0x06C4_5D18_8009_454F);
    }

    #[test]
    fn below_stays_in_range() {
        let mut rng = SplitMix64::new(12345);
        for _ in 0..1000 {
            assert!(rng.below(16) < 16);
        }
    }
}
