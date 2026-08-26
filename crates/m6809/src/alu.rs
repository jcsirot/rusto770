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
//!
//! # The 16-bit pair
//!
//! [`add16`] and [`sub16`] serve `ADDD`, `SUBD` and the five 16-bit compares.
//! They take no carry in, because no carry-in form exists: there is no `ADCD`
//! and no `SBCD` on this CPU. They define no H either — see [`Alu16`].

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
    /// Signed overflow. The three right shifts leave it alone.
    pub v: Option<bool>,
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
        v: Some(((a ^ value) & (m ^ value) & 0x80) != 0),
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
        v: Some(((a ^ m) & (a ^ value) & 0x80) != 0),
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
        v: Some(false),
        c: None,
    }
}

// The read-modify-write block: NEG, COM, LSR, ROR, ASR, ASL, ROL, DEC, INC,
// TST and CLR. Each is a function of one byte -- plus the incoming carry for
// the two rotates -- which is what makes the whole group testable over its
// entire input space.
//
// What the datasheet says about V: LSR, ROR and ASR leave it **unaffected**.
// Worth stating, because the 6800 computed it as `N XOR C` for these and
// secondary sources still repeat that. The M6809 Programming Manual, Appendix
// A, says "V - Not affected" for all three, and the 6809Decoder notes list no
// divergence from the datasheet here. ASL and ROL do define it, as bit 7 XOR
// bit 6 of the operand.
//
// And about H: nothing in this block touches it. The datasheet calls it
// undefined after NEG, ASL and ASR, and unaffected everywhere else; the
// silicon leaves it alone in every case, which is the same choice `sub8`
// already makes.

/// `0 − M` — the core of `NEG`, `NEGA` and `NEGB`.
///
/// C is the borrow out of `0 − M`, so it is set for every operand but `$00`.
/// V marks the one value that cannot be negated: `$80`.
#[must_use]
pub const fn neg8(m: u8) -> Alu8 {
    let value = 0u8.wrapping_sub(m);

    Alu8 {
        value,
        h: None,
        n: value & 0x80 != 0,
        z: value == 0,
        v: Some(m == 0x80),
        c: Some(m != 0),
    }
}

/// `!M` — the core of `COM`, `COMA` and `COMB`.
///
/// C is **always set**, and nothing computes it. The 6800 defined `COM` as
/// `$FF − M`, which always borrows; the 6809 kept the flag for compatibility
/// even though it no longer subtracts.
#[must_use]
pub const fn com8(m: u8) -> Alu8 {
    let value = !m;

    Alu8 {
        value,
        h: None,
        n: value & 0x80 != 0,
        z: value == 0,
        v: Some(false),
        c: Some(true),
    }
}

/// `M >> 1`, zero in at the top — the core of `LSR`, `LSRA` and `LSRB`.
///
/// N is always cleared: bit 7 of the result is the zero shifted in.
#[must_use]
pub const fn lsr8(m: u8) -> Alu8 {
    let value = m >> 1;

    Alu8 {
        value,
        h: None,
        n: false,
        z: value == 0,
        v: None,
        c: Some(m & 0x01 != 0),
    }
}

/// `M >> 1`, sign preserved — the core of `ASR`, `ASRA` and `ASRB`.
#[must_use]
pub const fn asr8(m: u8) -> Alu8 {
    let value = ((m as i8) >> 1) as u8;

    Alu8 {
        value,
        h: None,
        n: value & 0x80 != 0,
        z: value == 0,
        v: None,
        c: Some(m & 0x01 != 0),
    }
}

/// `M >> 1` through the carry — the core of `ROR`, `RORA` and `RORB`.
#[must_use]
pub const fn ror8(m: u8, carry_in: bool) -> Alu8 {
    let value = (m >> 1) | ((carry_in as u8) << 7);

    Alu8 {
        value,
        h: None,
        n: value & 0x80 != 0,
        z: value == 0,
        v: None,
        c: Some(m & 0x01 != 0),
    }
}

/// `M << 1`, zero in at the bottom — the core of `ASL`, `ASLA` and `ASLB`.
///
/// `LSL` is the same instruction under another name: a left shift does not
/// care whether its operand is signed.
#[must_use]
pub const fn asl8(m: u8) -> Alu8 {
    let value = m << 1;

    Alu8 {
        value,
        h: None,
        n: value & 0x80 != 0,
        z: value == 0,
        // Bit 7 XOR bit 6 of the operand: the sign is about to change exactly
        // when those two differ, which is what doubling can overflow on.
        v: Some((m ^ (m << 1)) & 0x80 != 0),
        c: Some(m & 0x80 != 0),
    }
}

/// `M << 1` through the carry — the core of `ROL`, `ROLA` and `ROLB`.
#[must_use]
pub const fn rol8(m: u8, carry_in: bool) -> Alu8 {
    let value = (m << 1) | carry_in as u8;

    Alu8 {
        value,
        h: None,
        n: value & 0x80 != 0,
        z: value == 0,
        v: Some((m ^ (m << 1)) & 0x80 != 0),
        c: Some(m & 0x80 != 0),
    }
}

/// `M + 1` — the core of `INC`, `INCA` and `INCB`.
///
/// C is left alone, which is the whole point: `INC` is usable inside a
/// multi-byte addition without breaking the carry chain.
#[must_use]
pub const fn inc8(m: u8) -> Alu8 {
    let value = m.wrapping_add(1);

    Alu8 {
        value,
        h: None,
        n: value & 0x80 != 0,
        z: value == 0,
        v: Some(m == 0x7F),
        c: None,
    }
}

/// `M − 1` — the core of `DEC`, `DECA` and `DECB`.
///
/// Leaves C alone, for the same reason [`inc8`] does.
#[must_use]
pub const fn dec8(m: u8) -> Alu8 {
    let value = m.wrapping_sub(1);

    Alu8 {
        value,
        h: None,
        n: value & 0x80 != 0,
        z: value == 0,
        v: Some(m == 0x80),
        c: None,
    }
}

/// `M` — the core of `TST`, `TSTA` and `TSTB`: flags only, value untouched.
///
/// The caller must not write the value back. In the memory forms that is not
/// a detail: a write to an I/O register is not a no-op just because the value
/// matches.
#[must_use]
pub const fn tst8(m: u8) -> Alu8 {
    Alu8 {
        value: m,
        h: None,
        n: m & 0x80 != 0,
        z: m == 0,
        v: Some(false),
        c: None,
    }
}

/// `0` — the core of `CLR`, `CLRA` and `CLRB`.
///
/// Takes no operand and yet is not free of one: the memory form still *reads*
/// the location before overwriting it. That read is the instruction's visible
/// effect on an I/O register, and it belongs to the caller — see
/// [`Cpu::rmw_mem`][crate::Cpu].
///
/// Clearing C is deliberate. The undocumented `$4E`/`$5E` clear the
/// accumulator and leave C alone; the documented `CLRA`/`CLRB` at `$4F`/`$5F`
/// do not, which is what makes the difference between them observable.
#[must_use]
pub const fn clr8() -> Alu8 {
    Alu8 {
        value: 0,
        h: None,
        n: false,
        z: true,
        v: Some(false),
        c: Some(false),
    }
}

/// The packed-BCD fixup of `DAA`, and the only reason H exists.
///
/// After `ADDA` or `ADCA` of two packed-BCD bytes, the binary sum is wrong
/// wherever a nibble went past 9 without carrying at 10. `DAA` adds `$06`,
/// `$60` or `$66` to put it right. It takes both H and C because a nibble may
/// have carried into the one above without the byte itself carrying.
///
/// **C is set, never cleared**: an already-set carry survives, and that is
/// exactly what makes a multi-byte BCD addition work — `ADCA`/`DAA` repeated
/// along the operands.
///
/// `DAA` is defined only after `ADDA` or `ADCA`. After a subtraction the
/// result is meaningless; that is a property of the instruction, not a gap.
///
/// # V, and a deliberate divergence from MAME
///
/// The datasheet calls V undefined here and says it is cleared. The silicon
/// computes it as the new C **XOR** bit 7 of the result, per the 6809Decoder
/// undocumented-behaviour notes, and that is what this returns — the same
/// choice `sub8` makes about H, and for the same reason.
///
/// **MAME disagrees, and we keep ours.** MAME clears V after every `DAA`,
/// following the datasheet; the corpus harvested from it differs from us on 20
/// of the 32 `DAA` cases, and those 20 are the only cases in the whole corpus
/// that are exempted rather than fixed. `CLAUDE.md`'s source hierarchy puts
/// hoglet67's logic-analyzer captures above MAME, and this is precisely the
/// case that hierarchy exists for.
///
/// Worth recording alongside it: **MAME is not consistent with itself here.**
/// It follows the measured silicon for `SEX` leaving V alone and for H
/// surviving `SUB`, `CMP` and `NEG` — the corpus agrees with us on both, over
/// cases that genuinely exercise them — and the datasheet only for this one.
///
/// If a real program ever misbehaves in a way that traces back to `DAA`'s V,
/// **this is the first thing to reconsider.** The exemption is declared in
/// `crates/m6809/tests/corpus.rs` and explained in `corpus/DISAGREEMENTS.md`.
#[must_use]
pub const fn daa(a: u8, half_carry: bool, carry_in: bool) -> Alu8 {
    let lsn = a & 0x0F;
    let msn = a & 0xF0;

    let mut correction = 0u8;
    // The low nibble is out of range if it exceeds 9, or if it carried into
    // the high one — which is what H records and nothing else can tell.
    if half_carry || lsn > 0x09 {
        correction |= 0x06;
    }
    // The high nibble likewise, plus the case where fixing the low nibble is
    // about to push it out of range: $8n with n > 9 becomes $9n + 6.
    if carry_in || msn > 0x90 || (msn > 0x80 && lsn > 0x09) {
        correction |= 0x60;
    }

    let sum = a as u16 + correction as u16;
    let value = sum as u8;
    let carry = carry_in || sum > 0xFF;

    Alu8 {
        value,
        h: None,
        n: value & 0x80 != 0,
        z: value == 0,
        v: Some(carry != (value & 0x80 != 0)),
        c: Some(carry),
    }
}

/// The outcome of a 16-bit ALU operation.
///
/// Two things differ from [`Alu8`]. There is no `h`: the half carry is a
/// four-bit notion, it exists so `DAA` can fix up one packed-BCD byte, and
/// 16-bit arithmetic simply does not define it — the flag is left untouched.
/// And `c` is a plain `bool` rather than an `Option`: every operation that
/// goes through here defines the carry, because the 16-bit block has no logic
/// operations.
// Four bools in a row is what a flag register is. Clippy's suggestion --
// a state machine, or two-variant enums -- would describe N, Z, V and C as
// something they are not.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Alu16 {
    /// The result. Discarded by the compares, which only want the flags.
    pub value: u16,
    /// Negative: bit 15 of the result.
    pub n: bool,
    /// Zero.
    pub z: bool,
    /// Signed overflow.
    pub v: bool,
    /// Carry out, or borrow for subtraction.
    pub c: bool,
}

/// `A + M` — the core of `ADDD`.
#[must_use]
pub const fn add16(a: u16, m: u16) -> Alu16 {
    let sum = a as u32 + m as u32;
    let value = sum as u16;

    Alu16 {
        value,
        n: value & 0x8000 != 0,
        z: value == 0,
        // Signed overflow: both operands had the same sign and the result has
        // the other one — the same rule as add8, one bit higher.
        v: ((a ^ value) & (m ^ value) & 0x8000) != 0,
        c: sum > 0xFFFF,
    }
}

/// `A − M` — the core of `SUBD` and of every 16-bit compare.
///
/// Leaves H alone, as [`sub8`] does, and for a stronger reason: here the flag
/// has no meaning at all.
#[must_use]
pub const fn sub16(a: u16, m: u16) -> Alu16 {
    let value = a.wrapping_sub(m);

    Alu16 {
        value,
        n: value & 0x8000 != 0,
        z: value == 0,
        // Signed overflow: the operands differed in sign and the result took
        // the sign of the subtrahend.
        v: ((a ^ m) & (a ^ value) & 0x8000) != 0,
        // Borrow, not its complement.
        c: a < m,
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
                        Some(overflow_add(a, m, carry)),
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
                        Some(overflow_sub(a, m, borrow)),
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
                    assert_eq!(r.v, Some(false), "the logic operations always clear V");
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
        assert_eq!(r.v, Some(true), "127 + 1 does not fit in an i8");
        assert!(r.n);
        assert_eq!(r.c, Some(false), "no unsigned carry out of 127 + 1");
    }

    #[test]
    fn adding_opposite_signs_never_overflows() {
        let r = add8(0x80, 0x7F, false);
        assert_eq!(r.value, 0xFF);
        assert_eq!(r.v, Some(false));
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
        assert_eq!(r.v, Some(false));
    }

    #[test]
    fn the_incoming_borrow_can_tip_the_result() {
        // $01 - $01 - 1 wraps to $FF and borrows.
        let r = sub8(0x01, 0x01, true);
        assert_eq!(r.value, 0xFF);
        assert_eq!(r.c, Some(true));
    }

    // -- the read-modify-write block ---------------------------------------
    //
    // Every operation here is a function of one byte, so "the whole input
    // space" is 256 values, or 512 for the two rotates. Each is checked
    // against a definition written from the datasheet's words rather than
    // from the implementation's bit-twiddling.

    /// The flag rule the whole block shares: H is never touched.
    fn check_leaves_h_alone(r: Alu8, what: &str) {
        assert_eq!(r.h, None, "{what} must leave H alone");
    }

    #[test]
    fn neg8_matches_the_reference_over_the_whole_input_space() {
        for m in 0..=u8::MAX {
            let r = neg8(m);
            assert_eq!(r.value, 0u8.wrapping_sub(m), "NEG {m:#04X}");
            // The one byte that cannot be negated inside an i8.
            assert_eq!(
                r.v,
                Some((m as i8).checked_neg().is_none()),
                "V for NEG {m:#04X}"
            );
            // C is the borrow out of 0 - M, so every operand but zero borrows.
            assert_eq!(r.c, Some(m != 0), "C for NEG {m:#04X}");
            assert_eq!(r.n, r.value & 0x80 != 0);
            assert_eq!(r.z, r.value == 0);
            check_leaves_h_alone(r, "NEG");
        }
    }

    #[test]
    fn com8_matches_the_reference_over_the_whole_input_space() {
        for m in 0..=u8::MAX {
            let r = com8(m);
            assert_eq!(r.value, !m, "COM {m:#04X}");
            assert_eq!(r.v, Some(false));
            assert_eq!(r.c, Some(true), "COM always sets C, on every operand");
            assert_eq!(r.n, r.value & 0x80 != 0);
            assert_eq!(r.z, r.value == 0);
            check_leaves_h_alone(r, "COM");
        }
    }

    #[test]
    fn lsr8_matches_the_reference_over_the_whole_input_space() {
        for m in 0..=u8::MAX {
            let r = lsr8(m);
            assert_eq!(r.value, m >> 1, "LSR {m:#04X}");
            assert_eq!(r.c, Some(m & 1 != 0), "C for LSR {m:#04X}");
            assert!(!r.n, "LSR shifts a zero into bit 7, so N is always clear");
            assert_eq!(r.z, r.value == 0);
            assert_eq!(r.v, None, "the datasheet says V is not affected");
            check_leaves_h_alone(r, "LSR");
        }
    }

    #[test]
    fn asr8_matches_the_reference_over_the_whole_input_space() {
        for m in 0..=u8::MAX {
            let r = asr8(m);
            // The sign is preserved, which is what Rust's i8 shift does.
            assert_eq!(r.value, ((m as i8) >> 1) as u8, "ASR {m:#04X}");
            assert_eq!(r.c, Some(m & 1 != 0), "C for ASR {m:#04X}");
            assert_eq!(r.n, r.value & 0x80 != 0);
            assert_eq!(r.z, r.value == 0);
            assert_eq!(r.v, None, "the datasheet says V is not affected");
            check_leaves_h_alone(r, "ASR");
        }
    }

    #[test]
    fn asr8_preserves_the_sign_where_lsr8_destroys_it() {
        // The pair is the point: same direction, different top bit.
        assert_eq!(asr8(0x80).value, 0xC0);
        assert_eq!(lsr8(0x80).value, 0x40);
        // And ASR of -1 is still -1, forever.
        assert_eq!(asr8(0xFF).value, 0xFF);
    }

    #[test]
    fn ror8_matches_the_reference_over_the_whole_input_space() {
        for m in 0..=u8::MAX {
            for carry in [false, true] {
                let r = ror8(m, carry);
                assert_eq!(
                    r.value,
                    (m >> 1) | ((carry as u8) << 7),
                    "ROR {m:#04X} with C={carry}"
                );
                assert_eq!(r.c, Some(m & 1 != 0), "C for ROR {m:#04X}");
                assert_eq!(r.n, r.value & 0x80 != 0);
                assert_eq!(r.z, r.value == 0);
                assert_eq!(r.v, None, "the datasheet says V is not affected");
                check_leaves_h_alone(r, "ROR");
            }
        }
    }

    #[test]
    fn asl8_matches_the_reference_over_the_whole_input_space() {
        for m in 0..=u8::MAX {
            let r = asl8(m);
            assert_eq!(r.value, m << 1, "ASL {m:#04X}");
            assert_eq!(r.c, Some(m & 0x80 != 0), "C for ASL {m:#04X}");
            // "Bit 7 XOR bit 6 of the operand" says how; doubling not fitting
            // in an i8 says why. They agree on all 256 inputs.
            assert_eq!(
                r.v,
                Some((m as i8).checked_mul(2).is_none()),
                "V for ASL {m:#04X}"
            );
            assert_eq!(r.n, r.value & 0x80 != 0);
            assert_eq!(r.z, r.value == 0);
            check_leaves_h_alone(r, "ASL");
        }
    }

    #[test]
    fn rol8_matches_the_reference_over_the_whole_input_space() {
        for m in 0..=u8::MAX {
            for carry in [false, true] {
                let r = rol8(m, carry);
                assert_eq!(
                    r.value,
                    (m << 1) | carry as u8,
                    "ROL {m:#04X} with C={carry}"
                );
                assert_eq!(r.c, Some(m & 0x80 != 0), "C for ROL {m:#04X}");
                // V is read off the operand, so the carry coming in cannot
                // change it -- unlike the result, N and Z.
                assert_eq!(
                    r.v,
                    Some((m as i8).checked_mul(2).is_none()),
                    "V for ROL {m:#04X}"
                );
                assert_eq!(r.n, r.value & 0x80 != 0);
                assert_eq!(r.z, r.value == 0);
                check_leaves_h_alone(r, "ROL");
            }
        }
    }

    #[test]
    fn inc8_matches_the_reference_over_the_whole_input_space() {
        for m in 0..=u8::MAX {
            let r = inc8(m);
            assert_eq!(r.value, m.wrapping_add(1), "INC {m:#04X}");
            assert_eq!(
                r.v,
                Some((m as i8).checked_add(1).is_none()),
                "V for INC {m:#04X}"
            );
            assert_eq!(r.c, None, "INC must leave the carry chain alone");
            assert_eq!(r.n, r.value & 0x80 != 0);
            assert_eq!(r.z, r.value == 0);
            check_leaves_h_alone(r, "INC");
        }
    }

    #[test]
    fn dec8_matches_the_reference_over_the_whole_input_space() {
        for m in 0..=u8::MAX {
            let r = dec8(m);
            assert_eq!(r.value, m.wrapping_sub(1), "DEC {m:#04X}");
            assert_eq!(
                r.v,
                Some((m as i8).checked_sub(1).is_none()),
                "V for DEC {m:#04X}"
            );
            assert_eq!(r.c, None, "DEC must leave the carry chain alone");
            assert_eq!(r.n, r.value & 0x80 != 0);
            assert_eq!(r.z, r.value == 0);
            check_leaves_h_alone(r, "DEC");
        }
    }

    #[test]
    fn tst8_reports_the_operand_without_changing_it() {
        for m in 0..=u8::MAX {
            let r = tst8(m);
            assert_eq!(r.value, m, "TST must hand its operand back untouched");
            assert_eq!(r.n, m & 0x80 != 0);
            assert_eq!(r.z, m == 0);
            assert_eq!(r.v, Some(false));
            assert_eq!(r.c, None, "TST leaves C alone");
            check_leaves_h_alone(r, "TST");
        }
    }

    #[test]
    fn clr8_is_a_constant() {
        let r = clr8();
        assert_eq!(r.value, 0);
        assert!(!r.n);
        assert!(r.z, "CLR is the one operation that always sets Z");
        assert_eq!(r.v, Some(false));
        assert_eq!(
            r.c,
            Some(false),
            "and clears C, unlike the undocumented $4E"
        );
        check_leaves_h_alone(r, "CLR");
    }

    #[test]
    fn nothing_in_the_read_modify_write_block_touches_the_half_carry() {
        // The uniform rule, stated once over every operation and every input.
        // The datasheet calls H undefined after NEG, ASL and ASR; the silicon
        // leaves it alone, and so does everything else in the group.
        for m in 0..=u8::MAX {
            for r in [
                neg8(m),
                com8(m),
                lsr8(m),
                asr8(m),
                ror8(m, false),
                ror8(m, true),
                asl8(m),
                rol8(m, false),
                rol8(m, true),
                inc8(m),
                dec8(m),
                tst8(m),
                clr8(),
            ] {
                assert_eq!(r.h, None, "operand {m:#04X}");
            }
        }
    }

    // ------------------------------------------------------------------ DAA

    /// Turns a packed-BCD byte into the number it stands for, or `None` if it
    /// is not valid BCD. This is the independent definition the oracle below
    /// is written against.
    fn from_bcd(byte: u8) -> Option<u32> {
        let hi = u32::from(byte >> 4);
        let lo = u32::from(byte & 0x0F);
        (hi <= 9 && lo <= 9).then_some(hi * 10 + lo)
    }

    fn to_bcd(n: u32) -> u8 {
        assert!(n <= 99);
        (((n / 10) << 4) | (n % 10)) as u8
    }

    /// The whole point of `DAA`, checked against decimal arithmetic.
    ///
    /// Every pair of valid packed-BCD bytes — 100 values each — and both
    /// incoming carries: 20,000 additions. The expectation is written in
    /// decimal rather than as a second copy of the correction table, so a
    /// wrong correction is reported as the decimal sum that came out wrong.
    ///
    /// `ADCA` rather than `ADDA` because the incoming carry is half the case:
    /// with C clear the two are the same instruction.
    #[test]
    fn adc_then_daa_is_decimal_addition() {
        for x in 0..=99u32 {
            for y in 0..=99u32 {
                for carry_in in [false, true] {
                    let sum = add8(to_bcd(x), to_bcd(y), carry_in);
                    let r = daa(sum.value, sum.h == Some(true), sum.c == Some(true));

                    let decimal = x + y + u32::from(carry_in);
                    assert_eq!(
                        from_bcd(r.value),
                        Some(decimal % 100),
                        "{x} + {y} + {} came out as {:#04X}",
                        u32::from(carry_in),
                        r.value
                    );
                    assert_eq!(
                        r.c,
                        Some(decimal > 99),
                        "carry for {x} + {y} + {}",
                        u32::from(carry_in)
                    );
                }
            }
        }
    }

    // The corpus `the_daa_correction_table_has_not_moved` is written against.
    // One row per high nibble, one column per low nibble; `.` = no correction,
    // `l` = $06, `h` = $60, `b` = $66. Row 9 is the one to look at — its last
    // six entries are where `msn > $80 && lsn > 9` earns its place.
    const CORPUS_H0_C0: [&str; 16] = [
        "..........llllll",
        "..........llllll",
        "..........llllll",
        "..........llllll",
        "..........llllll",
        "..........llllll",
        "..........llllll",
        "..........llllll",
        "..........llllll",
        "..........bbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
    ];
    const CORPUS_H0_C1: [&str; 16] = [
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
        "hhhhhhhhhhbbbbbb",
    ];
    const CORPUS_H1_C0: [&str; 16] = [
        "llllllllllllllll",
        "llllllllllllllll",
        "llllllllllllllll",
        "llllllllllllllll",
        "llllllllllllllll",
        "llllllllllllllll",
        "llllllllllllllll",
        "llllllllllllllll",
        "llllllllllllllll",
        "llllllllllbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
    ];
    const CORPUS_H1_C1: [&str; 16] = [
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
        "bbbbbbbbbbbbbbbb",
    ];

    /// The frozen corpus: what `DAA` does for all 256 × 2 × 2 inputs.
    ///
    /// **This test pins behaviour, it does not prove it.** For an operand that
    /// is not valid BCD there is no correct answer — `DAA` is only defined
    /// after `ADDA` or `ADCA` of BCD operands — so the only thing worth
    /// asserting is that the answer has not changed. The oracle above is what
    /// proves the cases that have a right answer.
    ///
    /// The correction is the whole of the frozen data: the result and every
    /// flag follow from it arithmetically, so they are checked against it
    /// rather than frozen a second time.
    #[test]
    fn the_daa_correction_table_has_not_moved() {
        for (half_carry, carry_in, corpus) in [
            (false, false, CORPUS_H0_C0),
            (false, true, CORPUS_H0_C1),
            (true, false, CORPUS_H1_C0),
            (true, true, CORPUS_H1_C1),
        ] {
            for a in 0..=u8::MAX {
                let symbol = corpus[usize::from(a >> 4)]
                    .as_bytes()
                    .get(usize::from(a & 0x0F))
                    .copied()
                    .expect("every corpus row is sixteen characters long");
                let correction = match symbol {
                    b'.' => 0x00u8,
                    b'l' => 0x06,
                    b'h' => 0x60,
                    b'b' => 0x66,
                    other => panic!("unknown corpus symbol {:?}", other as char),
                };

                let r = daa(a, half_carry, carry_in);
                let expected = a.wrapping_add(correction);
                assert_eq!(
                    r.value, expected,
                    "DAA {a:#04X} with H={half_carry} C={carry_in}"
                );

                // The flags follow from the correction, so they are checked
                // against it rather than frozen separately.
                let carry = carry_in || u16::from(a) + u16::from(correction) > 0xFF;
                assert_eq!(r.c, Some(carry), "C for {a:#04X}");
                assert_eq!(r.n, expected & 0x80 != 0, "N for {a:#04X}");
                assert_eq!(r.z, expected == 0, "Z for {a:#04X}");
                assert_eq!(r.v, Some(carry != (expected & 0x80 != 0)), "V for {a:#04X}");
            }
        }
    }

    #[test]
    fn daa_never_clears_an_incoming_carry() {
        // What makes a multi-byte BCD addition work: the carry into the next
        // byte survives whether or not the correction itself carries.
        for a in 0..=u8::MAX {
            for half_carry in [false, true] {
                assert_eq!(
                    daa(a, half_carry, true).c,
                    Some(true),
                    "DAA {a:#04X} with H={half_carry} dropped the carry"
                );
            }
        }
    }

    #[test]
    fn daa_leaves_the_half_carry_alone() {
        for a in 0..=u8::MAX {
            check_leaves_h_alone(daa(a, false, false), "DAA");
            check_leaves_h_alone(daa(a, true, true), "DAA");
        }
    }

    #[test]
    fn a_left_shift_and_a_right_shift_undo_each_other_through_the_carry() {
        // What the rotates are for: ROL then ROR returns the operand, with
        // the bit that fell off coming back out of C.
        for m in 0..=u8::MAX {
            let left = rol8(m, false);
            let back = ror8(left.value, left.c == Some(true));
            assert_eq!(back.value, m, "ROL then ROR on {m:#04X}");
        }
    }

    // -- the 16-bit pair ---------------------------------------------------
    //
    // The exhaustive sweep that validates add8 does not scale: 2^32 pairs is
    // too many. What replaces it is not a random sample but a structured one.
    // Every operand value is still exercised — against the nine values where
    // the sign and carry boundaries live — and those nine are exercised
    // against each other exhaustively. No PRNG, so a failure reproduces.

    /// The values a 16-bit boundary can sit on: zero and its neighbours, the
    /// signed limit on both sides, and the unsigned limit.
    const BOUNDARY: [u16; 9] = [
        0x0000, 0x0001, 0x0002, 0x7FFE, 0x7FFF, 0x8000, 0x8001, 0xFFFE, 0xFFFF,
    ];

    /// Reference definition of signed overflow, as for the 8-bit pair: the
    /// true mathematical result does not fit in an `i16`.
    fn overflow_add16(a: u16, m: u16) -> bool {
        let exact = i32::from(a as i16) + i32::from(m as i16);
        !(-32768..=32767).contains(&exact)
    }

    fn overflow_sub16(a: u16, m: u16) -> bool {
        let exact = i32::from(a as i16) - i32::from(m as i16);
        !(-32768..=32767).contains(&exact)
    }

    fn check_add16(a: u16, m: u16) {
        let r = add16(a, m);
        let exact = u32::from(a) + u32::from(m);

        assert_eq!(r.value, exact as u16, "{a:#06X}+{m:#06X}");
        assert_eq!(r.c, exact > 0xFFFF, "C for {a:#06X}+{m:#06X}");
        assert_eq!(r.v, overflow_add16(a, m), "V for {a:#06X}+{m:#06X}");
        assert_eq!(r.n, (exact as u16) & 0x8000 != 0, "N for {a:#06X}+{m:#06X}");
        assert_eq!(r.z, exact as u16 == 0, "Z for {a:#06X}+{m:#06X}");
    }

    fn check_sub16(a: u16, m: u16) {
        let r = sub16(a, m);
        let exact = i32::from(a) - i32::from(m);

        assert_eq!(r.value, exact as u16, "{a:#06X}-{m:#06X}");
        assert_eq!(r.c, exact < 0, "C for {a:#06X}-{m:#06X}");
        assert_eq!(r.v, overflow_sub16(a, m), "V for {a:#06X}-{m:#06X}");
        assert_eq!(r.n, (exact as u16) & 0x8000 != 0, "N for {a:#06X}-{m:#06X}");
        assert_eq!(r.z, exact as u16 == 0, "Z for {a:#06X}-{m:#06X}");
    }

    #[test]
    fn the_16_bit_pair_matches_the_reference_on_the_boundary_grid() {
        for a in BOUNDARY {
            for m in BOUNDARY {
                check_add16(a, m);
                check_sub16(a, m);
            }
        }
    }

    #[test]
    fn add16_matches_the_reference_for_every_value_against_a_boundary() {
        for value in 0..=u16::MAX {
            for boundary in BOUNDARY {
                check_add16(value, boundary);
                check_add16(boundary, value);
            }
        }
    }

    #[test]
    fn sub16_matches_the_reference_for_every_value_against_a_boundary() {
        for value in 0..=u16::MAX {
            for boundary in BOUNDARY {
                check_sub16(value, boundary);
                check_sub16(boundary, value);
            }
        }
    }

    #[test]
    fn adding_two_positive_words_can_overflow_into_negative() {
        let r = add16(0x7FFF, 0x0001);
        assert_eq!(r.value, 0x8000);
        assert!(r.v, "32767 + 1 does not fit in an i16");
        assert!(r.n);
        assert!(!r.c, "no unsigned carry out of 32767 + 1");
    }

    #[test]
    fn the_word_carry_comes_out_of_bit_15() {
        let r = add16(0xFFFF, 0x0001);
        assert_eq!(r.value, 0x0000);
        assert!(r.c);
        assert!(r.z);
        assert!(!r.v, "-1 + 1 fits in an i16");
    }

    #[test]
    fn subtracting_a_larger_word_sets_the_borrow() {
        let r = sub16(0x0000, 0x0001);
        assert_eq!(r.value, 0xFFFF);
        assert!(r.c, "C is the borrow on the 6809, at 16 bits too");
        assert!(r.n);
    }

    #[test]
    fn equal_words_compare_zero_with_no_borrow() {
        let r = sub16(0x1234, 0x1234);
        assert_eq!(r.value, 0x0000);
        assert!(r.z);
        assert!(!r.c);
        assert!(!r.v);
    }
}
