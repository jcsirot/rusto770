//! The hand-assembled programs that already live in the `m6809` tests.
//!
//! Those byte sequences are known-good: they are the ones the CPU tests run,
//! and their behaviour is asserted there. Assembling them back is therefore a
//! free correctness check on the assembler, and the one place where the two
//! independent claims — the bytes and the comment saying what they mean — are
//! finally confronted.

use asm6809::assemble;

fn bytes(source: &str) -> Vec<u8> {
    assemble(source)
        .unwrap_or_else(|e| panic!("{e}"))
        .bytes()
        .to_vec()
}

#[test]
fn the_sixteen_bit_addition_from_the_arithmetic_tests() {
    // `crates/m6809/tests/arithmetic.rs`: LDB lo1 / ADDB lo2 / LDA hi1 /
    // ADCA hi2, all in the direct page.
    let program = bytes(
        r"
        ldb   <$01
        addb  <$03
        lda   <$00
        adca  <$02
",
    );
    assert_eq!(program, [0xD6, 0x01, 0xDB, 0x03, 0x96, 0x00, 0x99, 0x02]);
}

#[test]
fn the_accumulate_loop_from_the_branch_tests() {
    // `crates/m6809/tests/branches.rs`. The `FA` at the end is the backwards
    // displacement nobody should ever have to work out by hand again.
    let program = assemble(
        r"
        org   $1000
        lda   #$00
        ldb   #$04
loop:   adda  ,x+
        subb  #$01
        bne   loop
done:
",
    )
    .unwrap();
    assert_eq!(
        program.bytes(),
        [0x86, 0x00, 0xC6, 0x04, 0xAB, 0x80, 0xC0, 0x01, 0x26, 0xFA]
    );
    assert_eq!(program.origin(), 0x1000);
    assert_eq!(program.symbol("loop"), Some(0x1004));
    assert_eq!(program.symbol("done"), Some(0x100A));
}

#[test]
fn the_subroutine_call_from_the_stack_tests() {
    // `crates/m6809/tests/stack.rs`: BSR to a subroutine four bytes past the
    // end of the call.
    let program = assemble(
        r"
        org   $1000
        lda   #$42
        ldb   #$99
        bsr   sub
        rmb   4
sub:    rts
",
    )
    .unwrap();
    assert_eq!(
        program.segments()[0].1,
        [0x86, 0x42, 0xC6, 0x99, 0x8D, 0x04]
    );
    assert_eq!(program.symbol("sub"), Some(0x100A));
}

#[test]
fn the_balanced_subroutine_from_the_stack_tests() {
    let program = bytes(
        r"
        pshs  a,b
        lda   #$00
        ldb   #$00
        puls  a,b
        rts
",
    );
    assert_eq!(
        program,
        [0x34, 0x06, 0x86, 0x00, 0xC6, 0x00, 0x35, 0x06, 0x39]
    );
}

#[test]
fn a_register_list_is_a_bit_per_register() {
    // Bit 0 CC, 1 A, 2 B, 3 DP, 4 X, 5 Y, 6 the other stack, 7 PC.
    assert_eq!(bytes("pshs cc"), [0x34, 0x01]);
    assert_eq!(bytes("pshs a"), [0x34, 0x02]);
    assert_eq!(bytes("pshs b"), [0x34, 0x04]);
    assert_eq!(bytes("pshs d"), [0x34, 0x06], "D is A and B together");
    assert_eq!(bytes("pshs dp"), [0x34, 0x08]);
    assert_eq!(bytes("pshs x"), [0x34, 0x10]);
    assert_eq!(bytes("pshs y"), [0x34, 0x20]);
    assert_eq!(bytes("pshs pc"), [0x34, 0x80]);
    assert_eq!(bytes("pshs cc,a,b,dp,x,y,u,pc"), [0x34, 0xFF]);
    assert_eq!(bytes("puls a,b,x"), [0x35, 0x16]);
    assert_eq!(bytes("PSHS A,B,X"), [0x34, 0x16], "case-insensitive");
}

#[test]
fn bit_six_names_the_stack_the_instruction_is_not_using() {
    // The asymmetry: it is U for the system stack and S for the user one, and
    // an instruction can never stack the pointer it is using.
    assert_eq!(bytes("pshs u"), [0x34, 0x40]);
    assert_eq!(bytes("puls u"), [0x35, 0x40]);
    assert_eq!(bytes("pshu s"), [0x36, 0x40]);
    assert_eq!(bytes("pulu s"), [0x37, 0x40]);
}

#[test]
fn the_pseudo_ops_lay_out_data() {
    assert_eq!(bytes("fcb $01,$02"), [0x01, 0x02]);
    assert_eq!(bytes("fdb $1234"), [0x12, 0x34], "big-endian, like the CPU");
    assert_eq!(bytes("fcb -1,255"), [0xFF, 0xFF], "signed or unsigned");
    assert_eq!(bytes("fcb %1010,10,$0A"), [0x0A, 0x0A, 0x0A], "three bases");
}

#[test]
fn fdb_can_hold_a_forward_reference() {
    // What a vector table looks like, and the reason `FDB` takes a symbol.
    let program = assemble(
        r"
        org   $FFFA
        fdb   handler
        org   $E000
handler:
        rti
",
    )
    .unwrap();
    assert_eq!(program.symbol("handler"), Some(0xE000));
    assert_eq!(
        program.segments(),
        [(0xFFFAu16, &[0xE0u8, 0x00][..]), (0xE000, &[0x3B][..])]
    );
}

#[test]
fn rmb_reserves_space_without_emitting_anything() {
    let program = assemble(
        r"
        org   $1000
buffer: rmb   16
code:   nop
",
    )
    .unwrap();
    assert_eq!(program.symbol("buffer"), Some(0x1000));
    assert_eq!(program.symbol("code"), Some(0x1010));
    assert_eq!(program.segments(), [(0x1010u16, &[0x12u8][..])]);
}

#[test]
fn a_program_loads_where_its_labels_say_it_does() {
    use m6809::{Bus, FlatBus};

    let program = assemble(
        r"
        org   $1000
start:  nop
        org   $2000
other:  rts
",
    )
    .unwrap();
    let mut bus = FlatBus::new();
    program.load(&mut bus);
    assert_eq!(bus.read(program.symbol("start").unwrap()), 0x12);
    assert_eq!(bus.read(program.symbol("other").unwrap()), 0x39);
    assert_eq!(program.origin(), 0x1000, "the first ORG");
}

#[test]
fn a_comment_and_a_blank_line_change_nothing() {
    assert_eq!(bytes("; a header\n\n   nop   ; and a trailer\n\n"), [0x12]);
}
