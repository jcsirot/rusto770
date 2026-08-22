//! One test per row of the sizing table.
//!
//! The rule the whole design rests on: **the assembler never guesses a size
//! from a symbol.** It takes the widest form and you make it smaller
//! explicitly. That is what makes assembly a single deterministic pass over
//! sizes — no convergence loop — so a test can never depend on the
//! assembler's mood.

use asm6809::assemble;

fn bytes(source: &str) -> Vec<u8> {
    assemble(source)
        .unwrap_or_else(|e| panic!("{source:?}: {e}"))
        .bytes()
        .to_vec()
}

/// Assembles one line at `$0000` with `sym` defined on the very next byte.
///
/// The `NOP` that `sym` labels is part of the result — `$12` at the end of
/// every expectation below — which is what makes the address of `sym`, and so
/// the offset that was encoded, readable straight off the assertion.
fn with_symbol(line: &str) -> Vec<u8> {
    let source = format!("        {line}\nsym:    nop\n");
    assemble(&source)
        .unwrap_or_else(|e| panic!("{source:?}: {e}"))
        .bytes()
        .to_vec()
}

#[test]
fn a_bare_address_is_extended() {
    assert_eq!(bytes("lda $1234"), [0xB6, 0x12, 0x34]);
    // Even one that would fit in a byte: nothing is ever narrowed for you.
    assert_eq!(bytes("lda $34"), [0xB6, 0x00, 0x34]);
}

#[test]
fn a_less_than_forces_the_direct_page() {
    assert_eq!(bytes("lda <$34"), [0x96, 0x34]);
}

#[test]
fn a_greater_than_forces_extended() {
    assert_eq!(bytes("lda >$34"), [0xB6, 0x00, 0x34]);
}

#[test]
fn a_literal_indexed_offset_takes_the_smallest_form_it_fits_in() {
    assert_eq!(bytes("lda 5,x"), [0xA6, 0x05], "5 bits");
    assert_eq!(bytes("lda 16,x"), [0xA6, 0x88, 0x10], "8 bits");
    assert_eq!(bytes("lda 128,x"), [0xA6, 0x89, 0x00, 0x80], "16 bits");
    assert_eq!(bytes("lda -16,x"), [0xA6, 0x10], "5 bits, signed");
    assert_eq!(bytes("lda -129,x"), [0xA6, 0x89, 0xFF, 0x7F], "16 bits");
}

#[test]
fn a_symbolic_indexed_offset_is_always_sixteen_bits() {
    // Even though `sym` is $0004 here and would fit in five bits.
    assert_eq!(with_symbol("lda sym,x"), [0xA6, 0x89, 0x00, 0x04, 0x12]);
}

#[test]
fn a_symbolic_indexed_offset_can_be_forced_to_eight_bits() {
    assert_eq!(with_symbol("lda <sym,x"), [0xA6, 0x88, 0x03, 0x12]);
}

#[test]
fn a_forced_eight_bit_offset_is_range_checked_in_pass_two() {
    let error = assemble(
        r"
        lda   <sym,x
        rmb   300
sym:    nop
",
    )
    .unwrap_err();
    assert!(
        error.message.contains("does not fit in a signed byte"),
        "{error}"
    );
}

#[test]
fn a_pc_relative_operand_is_sixteen_bits_unless_forced() {
    // `sym` is at $0004 and the instruction ends at $0004, so the offset is
    // zero. That the instruction is *four* bytes long is the point.
    assert_eq!(with_symbol("lda sym,pcr"), [0xA6, 0x8D, 0x00, 0x00, 0x12]);
}

#[test]
fn a_pc_relative_operand_forced_to_eight_bits_is_range_checked() {
    assert_eq!(with_symbol("lda <sym,pcr"), [0xA6, 0x8C, 0x00, 0x12]);
    let error = assemble(
        r"
        lda   <sym,pcr
        rmb   300
sym:    nop
",
    )
    .unwrap_err();
    assert!(
        error.message.contains("8-bit PC-relative offset"),
        "{error}"
    );
}

#[test]
fn a_bare_address_falls_through_to_the_relative_forms() {
    // BNE has no extended form, so the bare-address lookup keeps going and
    // lands on 8-bit relative. That fallback is the whole mechanism behind
    // `bne loop`.
    assert_eq!(bytes("bne $0000"), [0x26, 0xFE]);
    // LBRA has neither extended nor 8-bit relative, so it falls one further.
    assert_eq!(bytes("lbra $0000"), [0x16, 0xFF, 0xFD]);
    // And JMP, which does have an extended form, stops there.
    assert_eq!(bytes("jmp $0000"), [0x7E, 0x00, 0x00]);
}

#[test]
fn an_indirect_operand_never_takes_the_five_bit_form() {
    // The 5-bit encoding has no indirection bit, so the assembler steps up.
    assert_eq!(bytes("lda 5,x"), [0xA6, 0x05]);
    assert_eq!(bytes("lda [5,x]"), [0xA6, 0x98, 0x05]);
}

#[test]
fn an_immediate_operand_is_a_byte_signed_or_not() {
    assert_eq!(bytes("lda #$FF"), [0x86, 0xFF]);
    assert_eq!(bytes("lda #-1"), [0x86, 0xFF]);
    assert_eq!(bytes("lda #%1010"), [0x86, 0x0A]);
}
