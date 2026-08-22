//! The indexed postbyte, one assertion per syntax form, and then all 256 of
//! them at once.
//!
//! The assembler is the inverse of [`m6809::indexed::decode`], so the strongest
//! test available is to run the two against each other over the whole postbyte
//! space. The hand-written table below is still worth having: it is what says
//! which syntax means which mode, and the round-trip cannot say that.

use asm6809::assemble;
use m6809::{IndexMode, IndexReg, Indexed, indexed};

/// Assembles one `LDA` with the given indexed operand and returns everything
/// after the opcode: the postbyte, and whatever follows it.
fn postbyte_and_operands(operand: &str) -> Vec<u8> {
    let source = format!("lda {operand}");
    let assembled = assemble(&source).unwrap_or_else(|e| panic!("{source:?}: {e}"));
    assembled.bytes()[1..].to_vec()
}

#[test]
fn the_no_offset_form_names_its_register_in_bits_6_and_5() {
    assert_eq!(postbyte_and_operands(",x"), [0x84]);
    assert_eq!(postbyte_and_operands(",y"), [0xA4]);
    assert_eq!(postbyte_and_operands(",u"), [0xC4]);
    assert_eq!(postbyte_and_operands(",s"), [0xE4]);
}

#[test]
fn the_auto_increment_and_decrement_forms() {
    assert_eq!(postbyte_and_operands(",x+"), [0x80]);
    assert_eq!(postbyte_and_operands(",x++"), [0x81]);
    assert_eq!(postbyte_and_operands(",-x"), [0x82]);
    assert_eq!(postbyte_and_operands(",--x"), [0x83]);
    assert_eq!(postbyte_and_operands(",-s"), [0xE2]);
}

#[test]
fn the_accumulator_offsets() {
    assert_eq!(postbyte_and_operands("b,x"), [0x85]);
    assert_eq!(postbyte_and_operands("a,x"), [0x86]);
    assert_eq!(postbyte_and_operands("d,x"), [0x8B]);
    assert_eq!(postbyte_and_operands("A,Y"), [0xA6], "case-insensitive");
}

#[test]
fn a_five_bit_offset_is_signed_over_five_bits() {
    assert_eq!(postbyte_and_operands("0,x"), [0x00]);
    assert_eq!(postbyte_and_operands("15,x"), [0x0F]);
    assert_eq!(postbyte_and_operands("-16,x"), [0x10]);
    assert_eq!(postbyte_and_operands("-1,x"), [0x1F]);
    assert_eq!(postbyte_and_operands("-1,s"), [0x7F]);
}

#[test]
fn an_eight_bit_offset_follows_the_postbyte() {
    assert_eq!(postbyte_and_operands("16,x"), [0x88, 0x10]);
    assert_eq!(postbyte_and_operands("-17,x"), [0x88, 0xEF]);
    assert_eq!(postbyte_and_operands("127,y"), [0xA8, 0x7F]);
}

#[test]
fn a_sixteen_bit_offset_is_big_endian() {
    assert_eq!(postbyte_and_operands("$1234,x"), [0x89, 0x12, 0x34]);
    assert_eq!(postbyte_and_operands(">-2,u"), [0xC9, 0xFF, 0xFE]);
    assert_eq!(postbyte_and_operands("[$1234,x]"), [0x99, 0x12, 0x34]);
}

#[test]
fn the_pc_relative_forms_measure_from_the_next_instruction() {
    // `LDA <$0000,PCR` is three bytes long, so the offset is -3.
    assert_eq!(postbyte_and_operands("<$0000,pcr"), [0x8C, 0xFD]);
    // Four bytes for the 16-bit form, so -4.
    assert_eq!(postbyte_and_operands("$0000,pcr"), [0x8D, 0xFF, 0xFC]);
    assert_eq!(postbyte_and_operands("$0000,pc"), [0x8D, 0xFF, 0xFC]);
}

#[test]
fn the_indirect_bit_is_bit_4() {
    assert_eq!(postbyte_and_operands("[,x]"), [0x94]);
    assert_eq!(postbyte_and_operands("[,x++]"), [0x91]);
    assert_eq!(postbyte_and_operands("[,--x]"), [0x93]);
    assert_eq!(postbyte_and_operands("[b,x]"), [0x95]);
    assert_eq!(postbyte_and_operands("[a,y]"), [0xB6]);
    assert_eq!(postbyte_and_operands("[d,s]"), [0xFB]);
}

#[test]
fn an_indirect_operand_never_takes_the_five_bit_form() {
    // There is no indirect 5-bit encoding: bit 7 clear means the whole low
    // byte is the offset. So the assembler steps up to eight bits.
    assert_eq!(postbyte_and_operands("[5,x]"), [0x98, 0x05]);
    assert_eq!(
        postbyte_and_operands("5,x"),
        [0x05],
        "and only when indirect"
    );
}

#[test]
fn the_extended_indirect_form_carries_a_full_address() {
    assert_eq!(postbyte_and_operands("[$3000]"), [0x9F, 0x30, 0x00]);
}

/// Renders an [`IndexMode`] as source text that should assemble back to the
/// postbyte it came from.
///
/// `next` is the address of the byte after the instruction, which is what the
/// PC-relative forms are measured from.
fn render(mode: IndexMode, indirect: bool, next: u16) -> Option<String> {
    fn reg(r: IndexReg) -> &'static str {
        match r {
            IndexReg::X => "x",
            IndexReg::Y => "y",
            IndexReg::U => "u",
            IndexReg::S => "s",
        }
    }
    let inner = match mode {
        IndexMode::NoOffset(r) => format!(",{}", reg(r)),
        IndexMode::PostInc1(r) => format!(",{}+", reg(r)),
        IndexMode::PostInc2(r) => format!(",{}++", reg(r)),
        IndexMode::PreDec1(r) => format!(",-{}", reg(r)),
        IndexMode::PreDec2(r) => format!(",--{}", reg(r)),
        IndexMode::AccA(r) => format!("a,{}", reg(r)),
        IndexMode::AccB(r) => format!("b,{}", reg(r)),
        IndexMode::AccD(r) => format!("d,{}", reg(r)),
        // A 5-bit offset is what the assembler picks on its own for a small
        // literal, so it is written bare.
        IndexMode::Offset5(r, n) => format!("{n},{}", reg(r)),
        IndexMode::Offset8(r, n) => format!("<{n},{}", reg(r)),
        IndexMode::Offset16(r, n) => format!(">{n},{}", reg(r)),
        // The source names the target; the assembler works out the offset.
        IndexMode::PcRel8(n) => format!("<${:04X},pcr", next.wrapping_add(n as u16)),
        IndexMode::PcRel16(n) => format!(">${:04X},pcr", next.wrapping_add(n as u16)),
        IndexMode::ExtendedIndirect(a) => format!("[${a:04X}]"),
        IndexMode::Invalid(_) => return None,
    };
    Some(
        if indirect && !matches!(mode, IndexMode::ExtendedIndirect(_)) {
            format!("[{inner}]")
        } else {
            inner
        },
    )
}

#[test]
fn every_decodable_postbyte_round_trips_through_the_assembler() {
    let operands = [0x12u8, 0x34];
    let mut checked = 0;

    for pb in 0x00u8..=0xFF {
        let decoded = indexed::decode(pb, operands);
        if decoded.is_undefined() {
            continue; // nothing the assembler should be able to write
        }
        // Two forms do not decode the register field at all — the silicon
        // ignores it — so only their canonical spelling can come back out.
        if matches!(decoded.mode, IndexMode::ExtendedIndirect(_)) && pb != 0x9F {
            continue;
        }
        if matches!(decoded.mode, IndexMode::PcRel8(_) | IndexMode::PcRel16(_))
            && pb & 0b0110_0000 != 0
        {
            continue;
        }

        let len = 2 + u16::from(Indexed::operand_len(pb));
        let Some(operand) = render(decoded.mode, decoded.indirect, len) else {
            continue;
        };
        let source = format!("lda {operand}");
        let bytes = assemble(&source)
            .unwrap_or_else(|e| panic!("postbyte {pb:#04X} rendered as {source:?}: {e}"))
            .bytes()
            .to_vec();

        assert_eq!(bytes[1], pb, "{source:?} -> {bytes:02X?}");
        let extra = usize::from(Indexed::operand_len(pb));
        assert_eq!(
            &bytes[2..2 + extra],
            &operands[..extra],
            "{source:?} -> {bytes:02X?}"
        );
        checked += 1;
    }

    // 128 five-bit offsets, plus 92 of the 128 postbytes with bit 7 set — the
    // other 36 being undefined — less the 15 spellings whose register field
    // the silicon does not decode: 3 for extended indirect, 12 for PCR.
    assert_eq!(checked, 128 + 92 - 15);
}
