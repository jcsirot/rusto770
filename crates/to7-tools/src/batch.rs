//! Building one batch: the 6809 program, the debugger script that loads it,
//! and the manifest that says what each case was.
//!
//! # The shape of a case
//!
//! ```text
//! case_N:   <the instruction under test>
//! tramp_N:  lds   #frame_{N+1}
//!           rti
//! ```
//!
//! Two instructions set the whole machine: `LDS` points at a twelve-byte
//! interrupt frame, `RTI` pulls `CC`, `A`, `B`, `DP`, `X`, `Y`, `U` and `PC`
//! out of it in one go and lands on the next case. No setup code whose
//! correctness matters, and two traced lines per case instead of seven.
//!
//! `S` is not chosen — after the `RTI` it is whatever the frame layout leaves.
//! That is fine. Nothing needs to *control* `S`, only to vary it, and the
//! trace records what it really was.

#[cfg(test)]
use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::corpus::{OPERAND_RANGE, SCRATCH_BASE, SCRATCH_LEN};
use crate::rng::SplitMix64;

/// Where the program goes. Base RAM on a TO7/70 is `$6000-$9FFF` and nothing
/// here may leave it.
const CODE_ORG: u16 = RAM_LO;

/// Where the interrupt frames go, clear of both the code and the scratch page.
const FRAME_ORG: u16 = 0x8000;

/// Where the run stops. The last trampoline points its frame here and the
/// debugger script breaks on it.
const HALT: u16 = 0x9FFD;

/// The TO7/70's unbanked base RAM, the only memory a batch may touch.
const RAM_LO: u16 = 0x6000;
const RAM_HI: u16 = 0x9FFF;

/// The address MAME's MC6809E core reads during its internal cycles.
///
/// Every instruction with a dead cycle touches it, so it is the one address
/// outside base RAM that a healthy run reads constantly. Established by
/// experiment: a runaway watchpoint over `$A000-$FFFF` fired on the first
/// four-cycle instruction of a batch, reporting `wpaddr = FFFF` from a `PC`
/// that was exactly where it should have been.
///
/// It costs nothing here — the corpus compares registers, scratch and cycles,
/// not bus accesses — but the watchpoint has to know about it. `$FFFE` is
/// still watched, so a real vector fetch is still caught.
const MAME_DEAD_CYCLE: u16 = 0xFFFF;

/// The direct page register every case runs with, so that direct-mode operands
/// land in the scratch window.
const DP: u8 = (SCRATCH_BASE >> 8) as u8;

/// `E`, `F` and `I`, set in every generated `CC`.
///
/// `E` because the setup `RTI` pulls three bytes instead of twelve without it.
/// `F` and `I` because an interrupt landing between two traced lines corrupts
/// a case — the monitor never runs so nothing should raise one, but the mask
/// costs nothing and the belt is worth the braces.
const CC_FLOOR: u8 = 0b1101_0000;

/// The flags a generated `CC` may vary: `H`, `N`, `Z`, `V`, `C`.
const CC_RANDOM: u8 = 0b0010_1111;

/// The trace action, verified by hand against a running `to770`.
///
/// Seventeen arguments is the limit and this uses all seventeen. The `@` forms
/// suppress side effects, which matters: the `!` forms would let reading
/// memory from a trace action acknowledge a PIA interrupt.
const TRACE_ACTION: &str = concat!(
    r#"{tracelog "%d A=%02X B=%02X X=%04X Y=%04X U=%04X S=%04X DP=%02X CC=%02X "#,
    r#"S0=%04X S2=%04X S4=%04X S6=%04X S8=%04X SA=%04X SC=%04X SE=%04X | ","#,
    "totalcycles,a,b,x,y,u,s,dp,cc,",
    "w@7000,w@7002,w@7004,w@7006,w@7008,w@700A,w@700C,w@700E}"
);

/// One of the four addressing modes this batch exercises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Immediate,
    Direct,
    Indexed,
    Extended,
}

impl Mode {
    /// The spelling that goes in the manifest and in the case name.
    const fn as_str(self) -> &'static str {
        match self {
            Self::Immediate => "immediate",
            Self::Direct => "direct",
            Self::Indexed => "indexed",
            Self::Extended => "extended",
        }
    }
}

/// The register state one case starts from, as it sits in its interrupt frame.
#[derive(Debug, Clone, Copy)]
struct Frame {
    cc: u8,
    a: u8,
    b: u8,
    x: u16,
    y: u16,
    u: u16,
}

/// One generated case, before assembly.
#[derive(Debug, Clone)]
struct Spec {
    name: String,
    mnemonic: &'static str,
    mode: Mode,
    /// The operand as the assembler will read it, `"#$42"` or `"-3,x"`.
    operand: String,
    frame: Frame,
    /// Every address the instruction will read or write.
    ///
    /// Computed constructively — the target address is picked first and the
    /// register and offset are derived from it — rather than checked after the
    /// fact. This is an assertion about *addresses*, not about results, so it
    /// does not predict anything the trace is supposed to tell us.
    touched: Vec<u16>,
}

/// What the trace cannot tell the replay test: which bytes each case was.
///
/// MAME's trace carries its own disassembly text but not the instruction
/// bytes, so this is the one thing the generator knows that the harvester
/// cannot rediscover.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    /// The batch name, `"batch-00"`.
    pub batch: String,
    /// Where the scratch window starts.
    pub scratch_base: u16,
    /// How many bytes of it the trace carries.
    pub scratch_len: usize,
    /// The cases, sorted by address.
    ///
    /// A sorted list rather than a JSON object: object keys would have to be
    /// strings, and `"24576"` sorting before `"6000"` is a diff nobody wants
    /// to read.
    pub cases: Vec<ManifestCase>,
}

impl Manifest {
    /// The case starting at `address`, if there is one.
    #[must_use]
    pub fn case_at(&self, address: u16) -> Option<&ManifestCase> {
        self.cases
            .binary_search_by_key(&address, |c| c.address)
            .ok()
            .map(|i| &self.cases[i])
    }
}

/// One case, as the manifest records it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestCase {
    /// Where the instruction under test begins.
    pub address: u16,
    /// `"ADDA immediate #1"`.
    pub name: String,
    pub mnemonic: String,
    pub addressing_mode: String,
    /// The instruction's bytes, opcode first.
    pub bytes: Vec<u8>,
    /// Where the trampoline that follows it begins.
    ///
    /// The harvester checks the second trace line landed exactly here. That
    /// check is the only evidence an interrupt was taken between the two
    /// lines: the vector fetch produces no trace line at all.
    pub trampoline: u16,
}

/// Everything one batch produces.
#[derive(Debug, Clone)]
pub struct Batch {
    /// The assembly source, kept so a human can read what ran.
    pub source: String,
    /// The MAME debugger script.
    pub script: String,
    /// The manifest.
    pub manifest: Manifest,
}

/// Builds the forty-case smoke batch: `ADDA` and `ADDB`, four addressing
/// modes, five cases each.
///
/// `trace_path` is written into the script verbatim, so an absolute path makes
/// the run independent of MAME's working directory.
///
/// # Errors
///
/// If `asm6809` refuses the generated source, which would be a bug here or a
/// gap in the assembler.
pub fn smoke(seed: u64, trace_path: &str) -> Result<Batch, asm6809::Error> {
    let mut rng = SplitMix64::new(seed);

    let scratch: Vec<u8> = (0..SCRATCH_LEN).map(|_| rng.next_u8()).collect();

    let mut specs = Vec::new();
    for mnemonic in ["ADDA", "ADDB"] {
        for mode in [Mode::Immediate, Mode::Direct, Mode::Indexed, Mode::Extended] {
            for n in 1..=5 {
                specs.push(spec(&mut rng, mnemonic, mode, n));
            }
        }
    }

    for spec in &specs {
        for &addr in &spec.touched {
            assert!(
                window().contains(&addr),
                "{}: ${addr:04X} is outside the logged window — \
                 the replay could not restore it and a difference there would go unseen",
                spec.name
            );
        }
    }

    let source = source(&specs);
    let assembled = asm6809::assemble(&source)?;

    let manifest = Manifest {
        batch: "batch-00".to_owned(),
        scratch_base: SCRATCH_BASE,
        scratch_len: SCRATCH_LEN,
        cases: specs
            .iter()
            .enumerate()
            .map(|(i, spec)| {
                let address = symbol(&assembled, &format!("case_{i}"));
                let trampoline = symbol(&assembled, &format!("tramp_{i}"));
                ManifestCase {
                    address,
                    name: spec.name.clone(),
                    mnemonic: spec.mnemonic.to_owned(),
                    addressing_mode: spec.mode.as_str().to_owned(),
                    bytes: extract(&assembled, address, (trampoline - address) as usize),
                    trampoline,
                }
            })
            .collect(),
    };

    let script = script(&assembled, &scratch, trace_path);

    Ok(Batch {
        source,
        script,
        manifest,
    })
}

/// The logged scratch window, as a range.
fn window() -> std::ops::Range<u16> {
    SCRATCH_BASE..SCRATCH_BASE + SCRATCH_LEN as u16
}

/// An address in the eight bytes in the middle of the window.
fn operand_address(rng: &mut SplitMix64) -> u16 {
    let span = u32::from(OPERAND_RANGE.end() - OPERAND_RANGE.start() + 1);
    OPERAND_RANGE.start() + rng.below(span) as u16
}

/// One case: a random machine state, and an operand that addresses the scratch
/// window from it.
///
/// The target address is picked first and everything else derived from it.
/// That is the difference between a generator that is *known* to stay in the
/// window and one that is merely expected to.
fn spec(rng: &mut SplitMix64, mnemonic: &'static str, mode: Mode, n: u32) -> Spec {
    // The index registers sit in the operand range too, which keeps every
    // offset small enough for the 5-bit indexed form.
    let frame = Frame {
        cc: CC_FLOOR | (rng.next_u8() & CC_RANDOM),
        a: rng.next_u8(),
        b: rng.next_u8(),
        x: operand_address(rng),
        y: operand_address(rng),
        u: operand_address(rng),
    };

    let target = operand_address(rng);

    // `ADDA` and `ADDB` read one byte and write none, and an immediate operand
    // is in the instruction stream rather than in memory.
    let touched = match mode {
        Mode::Immediate => Vec::new(),
        _ => vec![target],
    };

    let operand = match mode {
        Mode::Immediate => format!("#${:02X}", rng.next_u8()),
        Mode::Direct => format!("<${:02X}", target as u8),
        Mode::Extended => format!(">${target:04X}"),
        Mode::Indexed => {
            // A 5-bit constant offset from X, Y or U.
            let (register, base) = match rng.below(3) {
                0 => ("x", frame.x),
                1 => ("y", frame.y),
                _ => ("u", frame.u),
            };
            format!("{},{register}", i32::from(target) - i32::from(base))
        }
    };

    Spec {
        name: format!("{mnemonic} {} #{n}", mode.as_str()),
        mnemonic,
        mode,
        operand,
        frame,
        touched,
    }
}

/// The whole batch as assembly.
fn source(specs: &[Spec]) -> String {
    let mut s = String::new();
    s.push_str("; Generated by to7-tools. Do not edit.\n");
    s.push_str(&format!("        org   ${CODE_ORG:04X}\n"));
    s.push_str("entry:  lds   #frame_0\n        rti\n");

    for (i, spec) in specs.iter().enumerate() {
        let _ = writeln!(s, "; --- {} ---", spec.name);
        let _ = writeln!(
            s,
            "case_{i}:  {}   {}",
            spec.mnemonic.to_lowercase(),
            spec.operand
        );
        let _ = writeln!(s, "tramp_{i}: lds   #frame_{}", i + 1);
        s.push_str("        rti\n");
    }

    let _ = writeln!(s, "        org   ${FRAME_ORG:04X}");
    for i in 0..=specs.len() {
        // The last frame lands on the halt instruction the breakpoint watches.
        let pc = if i == specs.len() {
            "halt".to_owned()
        } else {
            format!("case_{i}")
        };
        let f = specs.get(i).map_or(
            Frame {
                cc: CC_FLOOR,
                a: 0,
                b: 0,
                x: SCRATCH_BASE,
                y: SCRATCH_BASE,
                u: SCRATCH_BASE,
            },
            |spec| spec.frame,
        );
        let _ = writeln!(s, "frame_{i}: fcb   ${:02X}       ; CC", f.cc);
        let _ = writeln!(s, "        fcb   ${:02X}       ; A", f.a);
        let _ = writeln!(s, "        fcb   ${:02X}       ; B", f.b);
        let _ = writeln!(s, "        fcb   ${DP:02X}       ; DP");
        let _ = writeln!(s, "        fdb   ${:04X}     ; X", f.x);
        let _ = writeln!(s, "        fdb   ${:04X}     ; Y", f.y);
        let _ = writeln!(s, "        fdb   ${:04X}     ; U", f.u);
        let _ = writeln!(s, "        fdb   {pc}       ; PC");
    }

    let _ = writeln!(s, "        org   ${HALT:04X}");
    s.push_str("halt:   nop\n");
    s
}

/// The debugger script: the bytes, the entry point, the breakpoint, the trace.
///
/// # Every literal carries its base, and that is not decoration
///
/// The MAME debugger's right-hand side is an **expression**, not a literal, and
/// a bare hex byte is ambiguous in two ways that both fail silently:
///
/// * `CC` is the condition code register. `b@607C = CC` does not store `$CC`,
///   it stores whatever `CC` held when the script ran — and the corrupted byte
///   was the low half of an `LDS #` operand, so the run reloaded `S` from an
///   address twelve-byte frames never land on, pulled a frame out of alignment
///   and vanished into video RAM. Of the 256 byte values, `CC` is the only one
///   that spells a debugger symbol.
/// * `0B` starts with the `0b` binary prefix and has no binary digits after
///   it, so it reads as zero. Every `$0B` in the batch — twenty-one of them,
///   in operands, in index registers and in the code itself — was loaded as
///   `$00`.
///
/// `0x` in front of both sides settles both, and it settles them for the whole
/// class rather than for the two members of it we happened to trip over.
fn script(assembled: &asm6809::Assembled, scratch: &[u8], trace_path: &str) -> String {
    let mut s = String::new();
    s.push_str("# Generated by to7-tools. Do not edit.\n");
    s.push_str("# The monitor never runs: this script sets PC before the first\n");
    s.push_str("# instruction, which both protects the program from the monitor's\n");
    s.push_str("# low-RAM clear and leaves the MC6846 and both PIAs unarmed.\n");

    s.push_str("\n# The scratch window.\n");
    for (i, byte) in scratch.iter().enumerate() {
        poke(&mut s, SCRATCH_BASE + i as u16, *byte);
    }

    s.push_str("\n# The program and the interrupt frames.\n");
    for (addr, bytes) in assembled.segments() {
        for (i, byte) in bytes.iter().enumerate() {
            poke(&mut s, addr.wrapping_add(i as u16), *byte);
        }
    }

    let _ = writeln!(s, "\ndo pc = 0x{CODE_ORG:04X}");
    let _ = writeln!(s, "bp 0x{HALT:04X},1,{{traceflush; quit}}");

    // Every access the batch makes is inside base RAM, so a read anywhere else
    // -- bar MAME's dead-cycle address -- is an opcode fetch by a PC that is no
    // longer ours. Without this the run does not stop: it wanders through
    // unmapped memory reading `$FF`, which disassembles as `STU $FFFF`, and
    // walks forward for ever.
    //
    // The message carries `wpaddr` as well as `curpc`. Which address was
    // touched is what tells a false positive from a real runaway, and it is
    // the difference between diagnosing one in a single run and guessing.
    s.push_str("\n# A PC that leaves base RAM stops the run where it left.\n");
    let below = (0x0000, RAM_LO);
    let above = (RAM_HI + 1, MAME_DEAD_CYCLE - RAM_HI - 1);
    for (base, len) in [below, above] {
        let _ = writeln!(
            s,
            "wp 0x{base:04X},0x{len:04X},r,1,\
             {{tracelog \"!! stray access at %04X from pc %04X\\n\",wpaddr,curpc; \
             traceflush; quit}}"
        );
    }
    let _ = writeln!(s, "trace {trace_path},,noloop,{TRACE_ACTION}");
    s.push_str("go\n");
    s
}

/// One byte written into the machine's memory.
///
/// The `@` form suppresses side effects. Both operands carry an explicit base
/// — see [`script`] for the two ways a bare hex byte lies.
fn poke(script: &mut String, addr: u16, byte: u8) {
    let _ = writeln!(script, "b@0x{addr:04X} = 0x{byte:02X}");
}

/// A label's address, or a panic: every label this module asks for is one it
/// emitted itself a few lines earlier.
fn symbol(assembled: &asm6809::Assembled, name: &str) -> u16 {
    assembled
        .symbol(name)
        .unwrap_or_else(|| panic!("`{name}` was emitted and then not found"))
}

/// `len` bytes of the assembled program, starting at `addr`.
fn extract(assembled: &asm6809::Assembled, addr: u16, len: usize) -> Vec<u8> {
    for (base, bytes) in assembled.segments() {
        let Some(offset) = addr.checked_sub(base).map(usize::from) else {
            continue;
        };
        if offset + len <= bytes.len() {
            return bytes[offset..offset + len].to_vec();
        }
    }
    panic!("no segment holds {len} bytes at ${addr:04X}");
}

/// Every address the batch writes to, for the test that checks it stays in
/// base RAM.
#[cfg(test)]
fn written_addresses(assembled: &asm6809::Assembled) -> BTreeSet<u16> {
    let mut set = BTreeSet::new();
    for (addr, bytes) in assembled.segments() {
        for i in 0..bytes.len() {
            set.insert(addr.wrapping_add(i as u16));
        }
    }
    set
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch() -> Batch {
        smoke(0x0D15_EA5E, "/tmp/batch-00.trace").expect("the generated source must assemble")
    }

    #[test]
    fn every_byte_the_batch_writes_is_in_base_ram() {
        let batch = batch();
        let assembled = asm6809::assemble(&batch.source).unwrap();
        for addr in written_addresses(&assembled) {
            assert!(
                (RAM_LO..=RAM_HI).contains(&addr),
                "${addr:04X} is outside the TO7/70's base RAM"
            );
        }
    }

    #[test]
    fn the_program_never_overlaps_the_scratch_window() {
        let batch = batch();
        let assembled = asm6809::assemble(&batch.source).unwrap();
        for addr in written_addresses(&assembled) {
            assert!(
                !window().contains(&addr),
                "the program would overwrite the scratch window at ${addr:04X}"
            );
        }
    }

    /// The window is the only memory the corpus can see, so an address
    /// outside it is either a case that fails for no reason or — worse — a
    /// change MAME made that the corpus silently fails to record.
    #[test]
    fn every_address_a_case_touches_is_inside_the_logged_window() {
        let mut rng = SplitMix64::new(99);
        for mode in [Mode::Immediate, Mode::Direct, Mode::Indexed, Mode::Extended] {
            for _ in 0..2000 {
                let spec = spec(&mut rng, "ADDA", mode, 1);
                for addr in spec.touched {
                    assert!(window().contains(&addr), "${addr:04X} for {}", spec.name);
                    assert!(
                        OPERAND_RANGE.contains(&addr),
                        "${addr:04X} is in the window but outside the operand range"
                    );
                }
            }
        }
    }

    /// The 5-bit indexed form only reaches -16..15, and the batch depends on
    /// every indexed case fitting in it: a wider form would be two bytes
    /// longer than the trampoline arithmetic assumes.
    #[test]
    fn every_indexed_case_fits_the_five_bit_offset_form() {
        let batch = batch();
        for case in &batch.manifest.cases {
            if case.addressing_mode == "indexed" {
                assert_eq!(case.bytes.len(), 2, "{}", case.name);
            }
        }
    }

    #[test]
    fn there_are_forty_cases_and_the_manifest_is_sorted() {
        let batch = batch();
        assert_eq!(batch.manifest.cases.len(), 40);
        assert!(
            batch
                .manifest
                .cases
                .windows(2)
                .all(|w| w[0].address < w[1].address)
        );
    }

    #[test]
    fn every_case_carries_the_bytes_of_one_instruction() {
        let batch = batch();
        for case in &batch.manifest.cases {
            assert!(
                (1..=3).contains(&case.bytes.len()),
                "{}: {} bytes",
                case.name,
                case.bytes.len()
            );
            assert_eq!(case.trampoline - case.address, case.bytes.len() as u16);
        }
    }

    /// The debugger's right-hand side is an expression, not a literal. `CC`
    /// names the condition code register and `0B` reads as an empty binary
    /// literal, so a bare hex byte can be silently loaded as something else.
    /// Both operands of every poke carry their base.
    #[test]
    fn every_literal_in_the_script_carries_its_base() {
        let batch = batch();
        for line in batch.script.lines() {
            let Some((target, value)) = line.split_once(" = ") else {
                continue;
            };
            if !target.starts_with("b@") {
                continue; // `do pc = 0x6000` names a register, not an address.
            }
            assert!(
                target.starts_with("b@0x") && value.starts_with("0x"),
                "an unprefixed literal: {line}"
            );
        }
    }

    /// The two values that actually broke a run, kept as a named regression:
    /// `$CC` was loaded as the CC register and `$0B` as zero.
    #[test]
    fn the_two_values_that_lie_when_bare_are_written_prefixed() {
        let batch = batch();
        assert!(batch.script.contains("= 0xCC"));
        assert!(batch.script.contains("= 0x0B"));
        assert!(!batch.script.contains("= CC"));
        assert!(!batch.script.contains("= 0B"));
    }

    /// The generator must be a pure function of its seed, or the corpus stops
    /// being reproducible.
    #[test]
    fn the_same_seed_produces_the_same_batch() {
        let a = smoke(7, "/tmp/t").unwrap();
        let b = smoke(7, "/tmp/t").unwrap();
        assert_eq!(a.source, b.source);
        assert_eq!(a.script, b.script);
    }

    /// Every generated `CC` masks both interrupts and has `E` set, or the
    /// setup `RTI` would pull three bytes instead of twelve.
    #[test]
    fn every_frame_masks_the_interrupts_and_sets_e() {
        let mut rng = SplitMix64::new(1);
        for _ in 0..1000 {
            let spec = spec(&mut rng, "ADDA", Mode::Immediate, 1);
            assert_eq!(
                spec.frame.cc & CC_FLOOR,
                CC_FLOOR,
                "CC={:02X}",
                spec.frame.cc
            );
        }
    }
}
