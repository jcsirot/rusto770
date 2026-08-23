//! What the assembler refuses, and where it says the problem is.
//!
//! Half of what this crate is for is the error message, so every case below
//! checks the line and the column as well as the text. The columns are
//! 1-based and the sources are written without indentation so they can be
//! counted off by eye.

use asm6809::{Error, assemble};

fn error(source: &str) -> Error {
    assemble(source).expect_err("this should not have assembled")
}

fn at(source: &str) -> (usize, usize) {
    let e = error(source);
    (e.line, e.column)
}

#[test]
fn an_unknown_mnemonic_points_at_the_mnemonic() {
    let e = error("nop\nxyzzy\n");
    assert_eq!((e.line, e.column), (2, 1));
    assert_eq!(e.message, "unknown mnemonic `XYZZY`");
}

#[test]
fn an_unknown_mnemonic_is_reported_even_when_indented() {
    //         1234567890
    assert_eq!(at("        xyzzy\n"), (1, 9));
}

#[test]
fn an_unknown_register_points_at_the_register() {
    //            12345 6
    let e = error("lda ,q");
    assert_eq!((e.line, e.column), (1, 6));
    assert_eq!(e.message, "unknown register `Q`");

    //            123456 7
    let e = error("lda 5,q");
    assert_eq!((e.line, e.column), (1, 7));
    assert_eq!(e.message, "unknown register `Q`");
}

#[test]
fn a_mode_the_mnemonic_does_not_have_points_at_the_mnemonic() {
    let e = error("nop #$12");
    assert_eq!((e.line, e.column), (1, 1));
    assert_eq!(e.message, "NOP has no immediate form (it has: inherent)");

    let e = error("bne <$34");
    assert_eq!(e.message, "BNE has no direct form (it has: 8-bit relative)");

    let e = error("lda ,x+ \nsta #$12");
    assert_eq!((e.line, e.column), (2, 1));
    assert!(e.message.starts_with("STA has no immediate form"), "{e}");
}

#[test]
fn a_stack_instruction_cannot_stack_its_own_pointer() {
    //            12345 6
    let e = error("pshs s");
    assert_eq!((e.line, e.column), (1, 6));
    assert_eq!(
        e.message,
        "PSHS cannot stack S: an instruction never stacks the pointer it uses"
    );

    let e = error("pulu a,u");
    assert_eq!((e.line, e.column), (1, 8));
    assert!(e.message.starts_with("PULU cannot stack U"), "{e}");

    // The other one is fine: bit 6 names the stack you are not using.
    assert!(assemble("pshs u").is_ok());
    assert!(assemble("pshu s").is_ok());
}

#[test]
fn a_branch_out_of_range_names_the_label_and_the_distance() {
    let e = error(
        r"
        bne   far
        rmb   200
far:    nop
",
    );
    assert_eq!(e.line, 2);
    assert!(
        e.message
            .contains("branch to `far` ($00CA) is 200 bytes away"),
        "{e}"
    );
    assert!(e.message.contains("use the long form"), "{e}");

    // Backwards too, and the long form really is the way out.
    assert!(
        assemble(
            r"
        lbra  far
        rmb   200
far:    nop
"
        )
        .is_ok()
    );
}

#[test]
fn a_branch_that_only_just_fits_is_accepted() {
    // 127 forward is the last byte in reach; 128 is one too far.
    let ok = assemble("        bne far\n        rmb 127\nfar:    nop\n");
    assert!(ok.is_ok(), "{:?}", ok.err());
    assert!(assemble("        bne far\n        rmb 128\nfar:    nop\n").is_err());
}

#[test]
fn a_duplicate_label_points_at_the_second_one() {
    let e = error("loop:   nop\nloop:   nop\n");
    assert_eq!((e.line, e.column), (2, 1));
    assert_eq!(e.message, "label `loop` is already defined");
}

#[test]
fn labels_are_case_sensitive_even_though_mnemonics_are_not() {
    assert!(assemble("Loop:   nop\nloop:   nop\n").is_ok());
    let e = error("loop:   nop\n        bne Loop\n");
    assert_eq!(e.message, "undefined symbol `Loop`");
}

#[test]
fn an_undefined_label_points_at_the_operand() {
    //            1234 5
    let e = error("bne nowhere");
    assert_eq!((e.line, e.column), (1, 5));
    assert_eq!(e.message, "undefined symbol `nowhere`");
}

#[test]
fn an_expression_is_an_error_rather_than_a_feature() {
    //            123456789 0
    let e = error("lda label+2");
    assert_eq!((e.line, e.column), (1, 10));
    assert!(e.message.contains("no expressions"), "{e}");

    let e = error("lda #1+1");
    assert!(e.message.contains("no expressions"), "{e}");
}

#[test]
fn an_unknown_character_is_rejected_by_the_lexer() {
    //            1234 5
    let e = error("nop @");
    assert_eq!((e.line, e.column), (1, 5));
    assert_eq!(e.message, "unexpected character `@`");
}

#[test]
fn the_indirect_single_step_forms_do_not_exist() {
    let e = error("lda [,x+]");
    assert!(e.message.contains("[,R+] does not exist"), "{e}");
    let e = error("lda [,-x]");
    assert!(e.message.contains("[,-R] does not exist"), "{e}");
    // The double forms are the legal ones.
    assert!(assemble("lda [,x++]").is_ok());
    assert!(assemble("lda [,--x]").is_ok());
}

#[test]
fn an_operand_cannot_both_decrement_and_increment() {
    let e = error("lda ,-x+");
    assert!(
        e.message.contains("cannot both decrement and increment"),
        "{e}"
    );
}

#[test]
fn a_value_that_does_not_fit_is_refused_rather_than_truncated() {
    assert!(
        error("lda #$100")
            .message
            .contains("does not fit in a byte")
    );
    assert!(error("fcb $100").message.contains("does not fit in a byte"));
    assert!(
        error("fdb $10000")
            .message
            .contains("does not fit in a word")
    );
    assert!(
        error("lda <$1234")
            .message
            .contains("not in the direct page")
    );
}

#[test]
fn a_register_list_needs_registers() {
    assert_eq!(error("pshs").message, "PSHS needs a register list");
    //            12345678
    let e = error("pshs a,a");
    assert_eq!((e.line, e.column), (1, 8));
    assert_eq!(e.message, "A appears twice in the list");
    assert_eq!(error("pshs d,b").message, "B appears twice in the list");
}

#[test]
fn a_register_pair_needs_two_registers_of_the_same_width() {
    assert_eq!(
        error("tfr").message,
        "TFR needs two registers, as in `TFR a,b`"
    );
    assert_eq!(
        error("exg a").message,
        "EXG takes two registers separated by a comma"
    );

    //            123456 7
    let e = error("tfr a,q");
    assert_eq!((e.line, e.column), (1, 7));
    assert_eq!(e.message, "unknown register `Q`");

    // The 6309 defines E and F. This is not a 6309, so they have no spelling
    // here and the undefined register codes cannot be written at all.
    assert_eq!(error("tfr e,f").message, "unknown register `E`");
}

#[test]
fn a_mixed_width_transfer_is_refused_at_assembly_time() {
    // The emulator traps on it; refusing it here means a test never assembles
    // to a byte sequence that would trap. Both ways round, and the column
    // points at the register that did not match.
    //            123456 7
    let e = error("tfr a,x");
    assert_eq!((e.line, e.column), (1, 7));
    assert!(e.message.starts_with("TFR A,X mixes widths:"), "{e}");
    assert!(e.message.contains("A is 8 bits and X is 16"), "{e}");
    assert!(e.message.contains("the emulator traps on it"), "{e}");

    let e = error("exg y,dp");
    assert!(e.message.starts_with("EXG Y,DP mixes widths:"), "{e}");
    assert!(e.message.contains("DP is 8 bits and Y is 16"), "{e}");

    // Same width both ways is fine, in either order.
    assert!(assemble("tfr a,dp").is_ok());
    assert!(assemble("exg pc,s").is_ok());
}

#[test]
fn the_pseudo_ops_check_their_own_operands() {
    assert_eq!(error("org").message, "ORG needs a value");
    assert_eq!(
        error("org start").message,
        "ORG needs a literal number, not a symbol"
    );
    assert_eq!(
        error("org $10000").message,
        "ORG value 65536 is not in the range 0..65535"
    );
    assert!(error("fcb").message.contains("at least one value"));
}

#[test]
fn an_error_reads_as_one_line() {
    let e = error("        nop\n        xyzzy\n");
    assert_eq!(e.to_string(), "line 2, column 9: unknown mnemonic `XYZZY`");
}
