//! The 8-bit arithmetic and logic unit.
//!
//! Pure functions: values in, value and flags out. No CPU, no bus, no state.
//! This is where the correctness of the whole emulator is decided — every
//! conditional branch in every program that ever ran on a TO7/70 depends on
//! these flags being right — so it is isolated and tested exhaustively.
//!
//! # The half-carry decision
//!
//! The MC6809 datasheet declares H *undefined* after `SUB`, `SBC`, `CMP` and
//! `NEG`. Logic-analyzer capture of real silicon shows it is in fact left
//! **unchanged**. We follow the silicon: [`Alu8::h`] is `None` for those
//! operations, meaning "do not touch H".
//!
//! Source: the 6809Decoder undocumented-behaviour notes (see CLAUDE.md).
//!
//! # The carry convention
//!
//! On the 6809, subtraction sets C when a **borrow** was needed — C is not
//! inverted the way it is on the 6502. `SBC` computes `A − M − C` directly.

/// The outcome of an 8-bit ALU operation.
///
/// `None` on a flag means the operation leaves it as it was. That is a real
/// distinction on this CPU, not a convenience: the logic operations leave C
/// alone, and subtraction leaves H alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Alu8 {
    /// The result. Discarded by `CMP` and `BIT`, which only want the flags.
    pub value: u8,
    /// Half carry — carry out of bit 3. Only `ADD` and `ADC` define it.
    pub h: Option<bool>,
    /// Negative: bit 7 of the result.
    pub n: bool,
    /// Zero.
    pub z: bool,
    /// Signed overflow.
    pub v: bool,
    /// Carry out, or borrow for subtraction. The logic operations leave it
    /// alone.
    pub c: Option<bool>,
}

/// `A + M + carry` — the core of `ADDA`, `ADDB`, `ADCA` and `ADCB`.
///
/// Defines every flag, including H.
#[must_use]
pub const fn add8(a: u8, m: u8, carry_in: bool) -> Alu8 {
    let carry = carry_in as u16;
    let sum = a as u16 + m as u16 + carry;
    let value = sum as u8;

    Alu8 {
        value,
        // Carry out of the low nibble into the high one. This is the flag DAA
        // needs, and the only reason it exists.
        h: Some((a & 0x0F) + (m & 0x0F) + carry_in as u8 > 0x0F),
        n: value & 0x80 != 0,
        z: value == 0,
        // Signed overflow: both operands had the same sign and the result has
        // the other one. Adding numbers of opposite signs can never overflow.
        v: ((a ^ value) & (m ^ value) & 0x80) != 0,
        c: Some(sum > 0xFF),
    }
}

/// `A − M − borrow` — the core of `SUBA`, `SUBB`, `SBCA`, `SBCB`, `CMPA`
/// and `CMPB`.
///
/// Leaves H alone: the datasheet says undefined, the silicon says unchanged.
#[must_use]
pub const fn sub8(a: u8, m: u8, borrow_in: bool) -> Alu8 {
    let borrow = borrow_in as u16;
    let diff = (a as u16).wrapping_sub(m as u16).wrapping_sub(borrow);
    let value = diff as u8;

    Alu8 {
        value,
        h: None,
        n: value & 0x80 != 0,
        z: value == 0,
        // Signed overflow: the operands differed in sign and the result took
        // the sign of the subtrahend.
        v: ((a ^ m) & (a ^ value) & 0x80) != 0,
        // Borrow, not its complement.
        c: Some((a as u16) < m as u16 + borrow),
    }
}

/// `A & M` — the core of `ANDA`, `ANDB`, `BITA` and `BITB`.
#[must_use]
pub const fn and8(a: u8, m: u8) -> Alu8 {
    logic8(a & m)
}

/// `A | M` — the core of `ORA` and `ORB`.
#[must_use]
pub const fn or8(a: u8, m: u8) -> Alu8 {
    logic8(a | m)
}

/// `A ^ M` — the core of `EORA` and `EORB`.
#[must_use]
pub const fn eor8(a: u8, m: u8) -> Alu8 {
    logic8(a ^ m)
}

/// The shared flag rule of the logic operations: N and Z from the result,
/// V cleared, C and H untouched.
const fn logic8(value: u8) -> Alu8 {
    Alu8 {
        value,
        h: None,
        n: value & 0x80 != 0,
        z: value == 0,
        v: false,
        c: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The tests below check the bit-twiddling above against a second,
    // independently written definition of the same thing. The implementation
    // is fast and opaque; the reference is slow and obviously correct. If they
    // agree over the entire input space, the fast one is right.

    /// Reference definition of signed overflow: the true mathematical result
    /// does not fit in an `i8`.
    fn overflow_add(a: u8, m: u8, carry: bool) -> bool {
        let exact = i16::from(a as i8) + i16::from(m as i8) + i16::from(carry);
        !(-128..=127).contains(&exact)
    }

    fn overflow_sub(a: u8, m: u8, borrow: bool) -> bool {
        let exact = i16::from(a as i8) - i16::from(m as i8) - i16::from(borrow);
        !(-128..=127).contains(&exact)
    }

    #[test]
    fn add8_matches_the_reference_over_the_whole_input_space() {
        for a in 0..=u8::MAX {
            for m in 0..=u8::MAX {
                for carry in [false, true] {
                    let r = add8(a, m, carry);
                    let exact = u16::from(a) + u16::from(m) + u16::from(carry);

                    assert_eq!(r.value, exact as u8, "{a:#04X}+{m:#04X}+{carry}");
                    assert_eq!(r.c, Some(exact > 0xFF), "C for {a:#04X}+{m:#04X}+{carry}");
                    assert_eq!(
                        r.v,
                        overflow_add(a, m, carry),
                        "V for {a:#04X}+{m:#04X}+{carry}"
                    );
                    assert_eq!(
                        r.h,
                        Some(u16::from(a & 0x0F) + u16::from(m & 0x0F) + u16::from(carry) > 0x0F),
                        "H for {a:#04X}+{m:#04X}+{carry}"
                    );
                    assert_eq!(r.n, (exact as u8) & 0x80 != 0);
                    assert_eq!(r.z, exact as u8 == 0);
                }
            }
        }
    }

    #[test]
    fn sub8_matches_the_reference_over_the_whole_input_space() {
        for a in 0..=u8::MAX {
            for m in 0..=u8::MAX {
                for borrow in [false, true] {
                    let r = sub8(a, m, borrow);
                    let exact = i32::from(a) - i32::from(m) - i32::from(borrow);

                    assert_eq!(r.value, exact as u8, "{a:#04X}-{m:#04X}-{borrow}");
                    // C is the borrow: set when the unsigned result went below
                    // zero.
                    assert_eq!(r.c, Some(exact < 0), "C for {a:#04X}-{m:#04X}-{borrow}");
                    assert_eq!(
                        r.v,
                        overflow_sub(a, m, borrow),
                        "V for {a:#04X}-{m:#04X}-{borrow}"
                    );
                    assert_eq!(r.h, None, "H must be left alone by subtraction");
                    assert_eq!(r.n, (exact as u8) & 0x80 != 0);
                    assert_eq!(r.z, exact as u8 == 0);
                }
            }
        }
    }

    #[test]
    fn the_logic_operations_never_touch_carry_or_half_carry() {
        for a in 0..=u8::MAX {
            for m in 0..=u8::MAX {
                for r in [and8(a, m), or8(a, m), eor8(a, m)] {
                    assert_eq!(r.c, None);
                    assert_eq!(r.h, None);
                    assert!(!r.v, "the logic operations always clear V");
                    assert_eq!(r.n, r.value & 0x80 != 0);
                    assert_eq!(r.z, r.value == 0);
                }
                assert_eq!(and8(a, m).value, a & m);
                assert_eq!(or8(a, m).value, a | m);
                assert_eq!(eor8(a, m).value, a ^ m);
            }
        }
    }

    // A handful of cases spelled out, so a failure names the situation rather
    // than a coordinate in a 131072-case loop.

    #[test]
    fn adding_two_positives_can_overflow_into_negative() {
        let r = add8(0x7F, 0x01, false);
        assert_eq!(r.value, 0x80);
        assert!(r.v, "127 + 1 does not fit in an i8");
        assert!(r.n);
        assert_eq!(r.c, Some(false), "no unsigned carry out of 127 + 1");
    }

    #[test]
    fn adding_opposite_signs_never_overflows() {
        let r = add8(0x80, 0x7F, false);
        assert_eq!(r.value, 0xFF);
        assert!(!r.v);
    }

    #[test]
    fn the_half_carry_crosses_bit_3() {
        assert_eq!(add8(0x0F, 0x01, false).h, Some(true));
        assert_eq!(add8(0x0E, 0x01, false).h, Some(false));
        // The incoming carry counts towards it.
        assert_eq!(add8(0x0E, 0x01, true).h, Some(true));
    }

    #[test]
    fn subtracting_a_larger_value_sets_the_borrow() {
        let r = sub8(0x00, 0x01, false);
        assert_eq!(r.value, 0xFF);
        assert_eq!(r.c, Some(true), "C is the borrow on the 6809");
        assert!(r.n);
    }

    #[test]
    fn equal_operands_compare_zero_with_no_borrow() {
        let r = sub8(0x42, 0x42, false);
        assert_eq!(r.value, 0x00);
        assert!(r.z);
        assert_eq!(r.c, Some(false));
        assert!(!r.v);
    }

    #[test]
    fn the_incoming_borrow_can_tip_the_result() {
        // $01 - $01 - 1 wraps to $FF and borrows.
        let r = sub8(0x01, 0x01, true);
        assert_eq!(r.value, 0xFF);
        assert_eq!(r.c, Some(true));
    }
}
