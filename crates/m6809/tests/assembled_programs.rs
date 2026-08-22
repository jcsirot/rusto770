//! Programs written in assembly rather than hex, and run.
//!
//! This is what `asm6809` exists for, and what makes the dev-dependency cycle
//! between the two crates worth having: the assembler depends on `m6809` for
//! its opcode table, and `m6809` dev-depends on the assembler so its tests can
//! be read. Cargo allows the cycle because dev-dependencies are not part of
//! the normal build graph, and it is what keeps the CPU core dependency-free
//! and `no_std`.
//!
//! The existing hex-written tests are deliberately left alone: they are
//! known-good, and `asm6809`'s own suite already checks that assembling them
//! reproduces exactly their bytes.

use asm6809::assemble;
use m6809::{Bus, Cpu, FlatBus};

/// Assembles, loads, and puts the PC on the first `ORG`.
fn run(source: &str) -> (Cpu, FlatBus, asm6809::Assembled) {
    let program = assemble(source).unwrap_or_else(|e| panic!("{e}"));
    let mut bus = FlatBus::new();
    program.load(&mut bus);
    let mut cpu = Cpu::new();
    cpu.pc = program.origin();
    cpu.s = 0x4000;
    (cpu, bus, program)
}

/// Steps until the PC reaches `target`, or gives up.
fn run_until(cpu: &mut Cpu, bus: &mut FlatBus, target: u16) {
    for _ in 0..1000 {
        if cpu.pc == target {
            return;
        }
        cpu.step(bus).expect("should not trap");
    }
    panic!("never reached {target:#06X}, stopped at {:#06X}", cpu.pc);
}

#[test]
fn a_loop_written_in_assembly_sums_a_table() {
    let (mut cpu, mut bus, program) = run(r"
        org   $1000
        lda   #$00
        ldb   #$04
loop:   adda  ,x+
        subb  #$01
        bne   loop
done:
");
    cpu.x = 0x2000;
    bus.load(0x2000, &[0x10, 0x20, 0x30, 0x40]);

    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());

    assert_eq!(cpu.a, 0xA0, "$10 + $20 + $30 + $40");
    assert_eq!(cpu.b, 0x00, "the counter ran out");
    assert_eq!(cpu.x, 0x2004, "the pointer walked the table exactly once");
}

#[test]
fn a_subroutine_that_saves_and_restores_its_registers() {
    let (mut cpu, mut bus, program) = run(r"
        org   $1000
        lda   #$42
        ldb   #$99
        jsr   sub
back:   nop

sub:    pshs  a,b
        lda   #$00
        ldb   #$00
        puls  a,b
        rts
");

    run_until(&mut cpu, &mut bus, program.symbol("back").unwrap());

    assert_eq!(cpu.a, 0x42, "A survived");
    assert_eq!(cpu.b, 0x99, "B survived");
    assert_eq!(cpu.s, 0x4000, "and the stack is balanced");
}

#[test]
fn a_multi_label_program_with_data_after_the_code() {
    // The shape the interrupt tests will need: several labels, a vector
    // written with FDB, and data the code reaches through an index register.
    let (mut cpu, mut bus, program) = run(r"
        org   $1000
start:  ldb   #$03
        lda   #$00
loop:   adda  ,x+
        subb  #$01
        bne   loop
        sta   total
done:   bra   done

total:  fcb   $00
");
    cpu.x = 0x2000;
    bus.load(0x2000, &[0x01, 0x02, 0x03]);

    run_until(&mut cpu, &mut bus, program.symbol("done").unwrap());

    let total = program.symbol("total").unwrap();
    assert_eq!(bus.read(total), 0x06, "$01 + $02 + $03");
    assert_eq!(program.symbol("start"), Some(0x1000));
}
