//! Where everything lives in the TO7/70's 16 KB of base RAM.
//!
//! ```text
//! $6000 ┌──────────────────────────┐
//!       │  program: cases and      │
//!       │  their trampolines       │
//! $7000 ├──────────────────────────┤
//!       │  $7000-$700B  operands   │  the only memory the trace records
//!       │  $700C-$700D  carrier    │  written by a prologue, never by a case
//!       │  $700E-$700F  pointer    │  for the indirect indexed modes
//! $7010 ├──────────────────────────┤
//!       │  interrupt frames        │
//! $9FFD ├──────────────────────────┤
//!       │  halt                    │
//! $9FFF └──────────────────────────┘
//! ```
//!
//! # Who may write where
//!
//! *The instruction under test* never writes above `$700B`. *A prologue* may
//! write `$700C-$700D` and nothing else: the control sweep's indirect `JMP` and
//! `JSR` store the landing address there (`sty <$0C`) so that the postbyte has a
//! pointer that follows the case, and nothing else in a batch reads or writes
//! that word. `$700E-$700F` is touched by nothing at all, prologues included, so
//! the fixed pointer planted at the start of a batch survives the whole run.
//!
//! Everything outside `$6000-$9FFF` is off limits: `$4000-$5FFF` is video RAM,
//! `$A000-$DFFF` is banked, `$E7C0-$E7FF` is the MC6846 and the two PIAs — a
//! read there has side effects a `FlatBus` replay cannot reproduce — and
//! `$F000-$FFFF` is the monitor ROM.

use core::ops::RangeInclusive;

/// The TO7/70's unbanked base RAM.
pub const RAM: RangeInclusive<u16> = 0x6000..=0x9FFF;

/// Where the program goes: cases, prologues and trampolines.
pub const CODE: RangeInclusive<u16> = 0x6000..=0x6FFF;

/// Where the twelve-byte interrupt frames go.
pub const FRAMES: RangeInclusive<u16> = 0x7010..=0x9FFC;

/// Where the run stops. The last trampoline points its frame here and the
/// debugger script breaks on it.
pub const HALT: u16 = 0x9FFD;

/// The scratch window: the only memory whose before and after the trace
/// records, and therefore the only memory a case may touch.
pub const SCRATCH: RangeInclusive<u16> = 0x7000..=0x700F;

/// Where operands live.
///
/// Twelve bytes rather than the whole window, because the top four are spoken
/// for: `$700C-$700D` is [`CARRIER`], which only a prologue writes, and
/// `$700E-$700F` holds the indirect pointer. `PSHS` with `S` at `$700C` writes exactly this range, which is
/// what fixes its lower bound.
pub const OPERANDS: RangeInclusive<u16> = 0x7000..=0x700B;

/// Where the address a memory operand names is drawn from.
///
/// Narrower than [`OPERANDS`] on purpose, leaving four bytes of headroom at
/// the bottom: `,--X` subtracts before it accesses, so a register may sit two
/// bytes below the address it reaches. The headroom is inside the logged
/// window rather than outside it.
pub const TARGETS: RangeInclusive<u16> = 0x7004..=0x700B;

/// The word the indirect indexed modes dereference.
///
/// An indirect postbyte reads two bytes of scratch and goes wherever they
/// point. With random scratch that lands anywhere, including the ROM and the
/// PIAs at `$E7C0`, so the pointer cannot be left to chance — but it cannot
/// simply be planted at generation time either, because a store in an earlier
/// case would overwrite it before a later case reads it.
///
/// So it lives above [`OPERANDS`], where **nothing in a batch ever writes**:
/// eight-bit writes stop at `$700B`, sixteen-bit ones at `$700A`, a full
/// `PSHS` writes `$7000-$700B`, and a prologue writes `$700C-$700D` and no
/// further. Planted once at batch start, it survives the whole run.
/// [`crate::batch`] asserts that.
pub const POINTER: u16 = 0x700E;

/// The word a prologue writes: `$700C-$700D`.
///
/// An indirect `JMP` or `JSR` needs a pointer that holds *this case's* landing
/// address, and the fixed pointer at [`POINTER`] cannot, because the landing
/// differs from one case to the next. So the frame puts the landing in a spare
/// index register and a prologue stores it here; the case's postbyte points at
/// it. This is the one place the rule "nothing writes above `$700B`" bends, and
/// it bends for a prologue only: the instruction under test still never does.
///
/// A prologue's `STY` sets `N`, `Z` and `V`. That is harmless and looks like a
/// bug: a case's "before" state is the trace line taken *after* the prologue.
pub const CARRIER: u16 = 0x700C;

/// Where `S` may be put for a call, so that the two bytes it pushes land at
/// `S-2..S-1`, inside [`OPERANDS`].
pub const CALL_STACK: RangeInclusive<u16> = 0x7002..=0x700C;

/// What the pointer points at: a byte well inside the operand range, with room
/// for a sixteen-bit access after it.
pub const POINTER_TARGET: u16 = 0x7008;

/// Where `S` or `U` must point for a push, so that a full twelve-byte one
/// writes `$7000-$700B` and not a byte more.
pub const STACK_TOP: u16 = 0x700C;

/// Where `S` or `U` must point for a pull, so that even a ten-byte one reads
/// only inside the operand range.
pub const STACK_BOTTOM: u16 = *OPERANDS.start();

/// The direct page register every case runs with, so that direct-mode operands
/// land in the scratch window.
///
/// **Not quite every case.** A direct-mode `JMP` or `JSR` takes its target from
/// the direct page, so its frame sets `DP` to the high byte of the landing
/// address (`$60-$6F`) and the operand is the low byte. That is the only place
/// in the corpus where `DP` is not `$70`.
pub const DP: u8 = (*SCRATCH.start() >> 8) as u8;

/// `E`, `F` and `I`.
///
/// `E` because the trampoline's `RTI` pulls three bytes instead of twelve
/// without it, and the run derails on the spot. `F` and `I` because an
/// interrupt landing between two traced lines corrupts a case — the monitor
/// never runs so nothing should raise one, but the mask costs nothing.
pub const CC_FLOOR: u8 = 0b1101_0000;

/// The flags a generated `CC` may vary: `H`, `N`, `Z`, `V`, `C`.
pub const CC_RANDOM: u8 = 0b0010_1111;

/// The highest address an operand `width` bytes wide may be given.
///
/// A word operand spans two bytes, so it has to start one lower than a byte
/// operand may. Getting this wrong writes a byte the corpus does not record,
/// which is the failure mode that does not announce itself.
#[must_use]
pub const fn last_target(width: u16) -> u16 {
    *TARGETS.end() - (width - 1)
}

/// How many bytes of the window the trace carries.
#[must_use]
pub const fn scratch_len() -> usize {
    (*SCRATCH.end() - *SCRATCH.start() + 1) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pointer is only usable because nothing writes to it. Everything
    /// that can write is bounded by `OPERANDS`, so this is the one comparison
    /// that keeps the whole indirect scheme honest.
    #[test]
    fn nothing_that_can_be_written_reaches_the_pointer() {
        assert!(*OPERANDS.end() < POINTER);
        assert!(STACK_TOP > *OPERANDS.end());
        // The carrier sits between the operands and the pointer, and a
        // prologue's two bytes end exactly where the pointer begins.
        assert_eq!(CARRIER, *OPERANDS.end() + 1);
        assert_eq!(CARRIER + 2, POINTER);
        assert!(SCRATCH.contains(&POINTER));
        assert!(SCRATCH.contains(&(POINTER + 1)));
    }

    #[test]
    fn every_region_is_inside_base_ram() {
        for range in [&CODE, &FRAMES, &SCRATCH] {
            assert!(RAM.contains(range.start()) && RAM.contains(range.end()));
        }
        assert!(RAM.contains(&HALT));
    }

    /// A sixteen-bit access at the top of `TARGETS` must still land inside
    /// `OPERANDS`, and a `,--X` at the bottom must not fall out of the window.
    #[test]
    fn the_headroom_at_each_end_is_wide_enough() {
        assert!(last_target(1) <= *OPERANDS.end());
        assert!(last_target(2) < *OPERANDS.end());
        assert!(*TARGETS.start() >= *SCRATCH.start() + 2);
    }

    /// A call pushes two bytes below `S`: from every `S` it may be given they
    /// must land in the operand range.
    #[test]
    fn a_call_pushes_inside_the_operand_range_from_any_permitted_s() {
        for s in CALL_STACK {
            assert!(
                OPERANDS.contains(&(s - 2)) && OPERANDS.contains(&(s - 1)),
                "S=${s:04X}"
            );
        }
    }

    #[test]
    fn the_pointer_points_somewhere_a_sixteen_bit_access_fits() {
        assert!(OPERANDS.contains(&POINTER_TARGET));
        assert!(OPERANDS.contains(&(POINTER_TARGET + 1)));
    }
}
