//! Packing cases into batches, and emitting what MAME needs to run one.
//!
//! A batch is a self-contained 6809 program: its own scratch initialisation,
//! its own interrupt frames, its own trace file. It holds as many cases as fit
//! in the code region, which is what decides how many batches the sweep takes.
//!
//! Three things are checked against the assembler after it has run, because a
//! layout computed and never confronted is a layout that quietly goes wrong:
//! that each case encodes to the length [`Case::encoded_len`] predicted, that
//! it begins with the opcode the catalog named, and that every byte the batch
//! writes lands where it was meant to.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::case::{self, Case, Frame};
use crate::catalog::{Group, linear_opcodes};
use crate::layout::{CODE, FRAMES, HALT, POINTER, POINTER_TARGET, RAM, SCRATCH, scratch_len};
use crate::rng::{self, SplitMix64};

/// A twelve-byte interrupt frame: `CC A B DP X Y U PC`, the stacking order
/// `stack.rs` defines.
pub(crate) const FRAME_SIZE: u16 = 12;

/// `lds #frame` is four bytes on page two, `rti` is one.
pub(crate) const TRAMPOLINE_SIZE: u16 = 5;

/// `orcc #$D0`.
const GUARD_SIZE: u16 = 2;

/// The trace action, verified by hand against a running `to770`.
///
/// Seventeen arguments is the whole budget and this uses all seventeen. The
/// `@` forms suppress side effects, which matters: the `!` forms would let
/// reading memory from a trace action acknowledge a PIA interrupt.
const TRACE_ACTION: &str = concat!(
    r#"{tracelog "%d A=%02X B=%02X X=%04X Y=%04X U=%04X S=%04X DP=%02X CC=%02X "#,
    r#"S0=%04X S2=%04X S4=%04X S6=%04X S8=%04X SA=%04X SC=%04X SE=%04X | ","#,
    "totalcycles,a,b,x,y,u,s,dp,cc,",
    "w@7000,w@7002,w@7004,w@7006,w@7008,w@700A,w@700C,w@700E}"
);

/// What the trace cannot tell the replay test: which bytes each case was, and
/// which group it belongs to.
///
/// MAME's trace carries its own disassembly text but not the instruction
/// bytes, so this is the one thing the generator knows that the harvester
/// cannot rediscover.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub batch: String,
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
    pub name: String,
    pub mnemonic: String,
    /// The corpus directory this case's group writes to.
    pub group: String,
    pub addressing_mode: String,
    /// The instruction's bytes, opcode first.
    pub bytes: Vec<u8>,
    /// Where the trampoline that follows it begins. `None` for the one case
    /// with no trampoline of its own: an `RTS`, which returns to its call's.
    ///
    /// For a case that falls through, the harvester checks the second trace
    /// line landed exactly here. That check is the only evidence an interrupt
    /// was taken between the two lines: the vector fetch produces no trace line
    /// at all.
    ///
    /// Serialised as the bare address when there is one and left out when there
    /// is not, so that the manifests of the first sweep are what they always
    /// were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trampoline: Option<u16>,
    /// Every address the case may legitimately land on, when that is more than
    /// the trampoline: a branch's target, a subroutine, a return address.
    /// Empty for a case that only ever falls through, and left out of the
    /// manifest then.
    ///
    /// Landing anywhere else is still a discard, and a discard still fails the
    /// run: that check is the only interrupt detector there is, and it now also
    /// catches a branch MAME took somewhere nobody planned.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub landings: Vec<u16>,
}

impl ManifestCase {
    /// The addresses the instruction may land on.
    #[must_use]
    pub fn allowed(&self) -> Vec<u16> {
        if self.landings.is_empty() {
            self.trampoline.into_iter().collect()
        } else {
            self.landings.clone()
        }
    }
}

/// Everything one batch produces.
#[derive(Debug, Clone)]
pub struct Batch {
    /// `"batch-03"`.
    pub name: String,
    /// The assembly source, kept so a human can read what ran.
    pub source: String,
    /// The MAME debugger script.
    pub script: String,
    pub manifest: Manifest,
}

/// Removes what an earlier run left behind for a sweep: `<prefix>-NN.asm`,
/// `.dbg`, `.manifest.json` and `.trace`.
///
/// Generation writes only the batches of the sweep it was asked for, and
/// `harvest` reads every manifest in the directory. Without this, a run that
/// produces fewer batches than the last one (a lower `--cases-per-op`, a
/// tighter packing) leaves the old ones in place, and the harvest silently
/// mixes their cases into the corpus. Other sweeps' files are left alone.
///
/// # Errors
///
/// If the directory cannot be read or a file cannot be removed.
pub fn remove_stale(dir: &std::path::Path, prefix: &str) -> std::io::Result<usize> {
    let mut removed = 0;
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(rest) = name.strip_prefix(prefix).and_then(|r| r.strip_prefix('-')) else {
            continue;
        };
        let (number, extension) = rest.split_at(rest.find('.').unwrap_or(rest.len()));
        let generated = matches!(extension, ".asm" | ".dbg" | ".manifest.json" | ".trace");
        if generated && !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) {
            std::fs::remove_file(&path)?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Generates the whole sweep: every linear opcode, `cases_per_op` cases each,
/// packed into as many batches as it takes.
///
/// `trace_dir` is written into each script verbatim, so an absolute path makes
/// a run independent of MAME's working directory.
///
/// # Errors
///
/// If `asm6809` refuses a generated program, which would be a bug here or a
/// gap in the assembler.
pub fn sweep(seed: u64, cases_per_op: u32, trace_dir: &str) -> Result<Vec<Batch>, asm6809::Error> {
    let mut rng = SplitMix64::new(seed);
    let mut cases = Vec::new();
    for op in linear_opcodes() {
        for index in 1..=cases_per_op {
            cases.push(case::build(&mut rng, op, index));
        }
    }

    // The opcode table is not a random order, and that matters: the
    // read-modify-writes sit together at the bottom of page one, so every
    // `CLR` runs before every `TST`. `CLR` zeroes its operand and nothing
    // re-randomises the window inside a batch, which leaves a long tail of
    // cases reading nothing but zeros.
    rng::shuffle(&mut rng, &mut cases);

    let mut batches = Vec::new();
    for chunk in pack(&cases) {
        let name = format!("batch-{:02}", batches.len());
        let trace = format!("{trace_dir}/{name}.trace");
        batches.push(assemble(&mut rng, &name, chunk, &trace)?);
    }
    Ok(batches)
}

/// Splits the sweep into batches that fit in the code and frame regions.
///
/// The code region is what binds: a case costs a dozen bytes of program and
/// twelve of frame, and there is four times as much room for frames.
fn pack(cases: &[Case]) -> Vec<&[Case]> {
    let code_room = CODE.end() - CODE.start() + 1 - TRAMPOLINE_SIZE; // the entry costs one
    let frame_room = (FRAMES.end() - FRAMES.start() + 1) / FRAME_SIZE - 1; // one closes the batch

    let mut chunks = Vec::new();
    let mut start = 0;
    let mut code = 0;
    let mut frames = 0;
    for (i, case) in cases.iter().enumerate() {
        let cost = program_size(case);
        if code + cost > code_room || frames + 1 > frame_room {
            chunks.push(&cases[start..i]);
            start = i;
            code = 0;
            frames = 0;
        }
        code += cost;
        frames += 1;
    }
    if start < cases.len() {
        chunks.push(&cases[start..]);
    }
    chunks
}

/// How many bytes of program one case costs, prologue and trampoline included.
fn program_size(case: &Case) -> u16 {
    let prologue = case.prologue_len();
    let guard = if case.guard { GUARD_SIZE } else { 0 };
    prologue + case.encoded_len() + guard + TRAMPOLINE_SIZE
}

/// Assembles one batch and checks the assembler agreed with the plan.
fn assemble(
    rng: &mut SplitMix64,
    name: &str,
    cases: &[Case],
    trace: &str,
) -> Result<Batch, asm6809::Error> {
    let scratch = fresh_scratch(rng);

    let source = source(cases);
    let assembled = asm6809::assemble(&source)?;

    let mut manifest = Manifest {
        batch: name.to_owned(),
        cases: Vec::with_capacity(cases.len()),
    };
    for (i, case) in cases.iter().enumerate() {
        let address = symbol(&assembled, &format!("case_{i}"));
        let trampoline = symbol(&assembled, &format!("tramp_{i}"));
        let bytes = extract(&assembled, address, (trampoline - address) as usize);
        check(case, address, &bytes);
        manifest.cases.push(ManifestCase {
            address,
            name: case.name.clone(),
            mnemonic: case.op.name.to_owned(),
            group: case.op.group.dir().to_owned(),
            addressing_mode: format!("{:?}", case.op.mode).to_lowercase(),
            bytes,
            trampoline: Some(trampoline),
            landings: Vec::new(),
        });
    }

    check_segments(name, &assembled);

    Ok(Batch {
        name: name.to_owned(),
        source,
        script: script(&assembled, &scratch, trace),
        manifest,
    })
}

/// The scratch window is random except for its last word, which is the pointer
/// the indirect indexed modes dereference.
pub(crate) fn fresh_scratch(rng: &mut SplitMix64) -> Vec<u8> {
    let mut scratch: Vec<u8> = (0..scratch_len()).map(|_| rng.next_u8()).collect();
    let pointer = (POINTER - SCRATCH.start()) as usize;
    scratch[pointer..pointer + 2].copy_from_slice(&POINTER_TARGET.to_be_bytes());
    scratch
}

/// Every byte of the program is in base RAM and none of it is in the window.
pub(crate) fn check_segments(name: &str, assembled: &asm6809::Assembled) {
    for (addr, bytes) in assembled.segments() {
        for i in 0..bytes.len() {
            let addr = addr.wrapping_add(i as u16);
            assert!(
                RAM.contains(&addr),
                "{name}: ${addr:04X} is outside base RAM"
            );
            assert!(
                !SCRATCH.contains(&addr),
                "{name}: the program would overwrite the scratch window at ${addr:04X}"
            );
        }
    }
}

/// Confronts the plan with what the assembler produced.
///
/// A wrong length would put every later case at the wrong address, and a wrong
/// opcode would mean the sweep silently tested something other than what it
/// set out to. Both are cheap to check and expensive to miss.
pub(crate) fn check(case: &Case, address: u16, bytes: &[u8]) {
    assert_eq!(
        bytes.len() as u16,
        case.encoded_len(),
        "{} at ${address:04X}: the assembler emitted {} bytes, the layout planned {}",
        case.name,
        bytes.len(),
        case.encoded_len()
    );
    let expected: Vec<u8> = case
        .op
        .prefix()
        .into_iter()
        .chain(std::iter::once(case.op.opcode))
        .collect();
    assert_eq!(
        &bytes[..expected.len()],
        &expected[..],
        "{} assembled to an opcode the catalog did not ask for",
        case.name
    );
}

/// The whole batch as assembly.
fn source(cases: &[Case]) -> String {
    let mut out = String::new();
    out.push_str("; Generated by to7-dev-tools. Do not edit.\n;\n");
    out.push_str("; Each case is one instruction followed by a trampoline: `LDS` points at\n");
    out.push_str("; the next twelve-byte interrupt frame and `RTI` pulls CC, A, B, DP, X, Y,\n");
    out.push_str("; U and PC out of it in one go, landing on the next case.\n");
    let _ = writeln!(out, "        org   ${:04X}", CODE.start());
    out.push_str("entry:  lds   #frame_0\n        rti\n");

    for (i, case) in cases.iter().enumerate() {
        let _ = writeln!(out, "\n; --- {} ---", case.name);
        if !case.prologue.is_empty() {
            out.push_str(
                "; `S` is the one register a frame cannot choose: after the RTI it is\n\
                 ; whatever the frame layout leaves, which is out among the frames. A push\n\
                 ; from there would write twelve bytes the corpus cannot see, straight\n\
                 ; through the frames of later cases. So this case's frame points here, one\n\
                 ; instruction earlier, and the LDS puts S inside the scratch window.\n",
            );
            for (n, prologue) in case.prologue.iter().enumerate() {
                if n == 0 {
                    let _ = writeln!(out, "pre_{i}:   {}", prologue.text());
                } else {
                    let _ = writeln!(out, "        {}", prologue.text());
                }
            }
        }
        let _ = writeln!(out, "case_{i}:  {}", case.body);
        if case.guard {
            out.push_str(
                "; PULS CC took its new CC from the window, which holds whatever earlier\n\
                 ; cases left there. If E came back clear, the RTI below would pull three\n\
                 ; bytes instead of twelve and the run would end here.\n",
            );
            let _ = writeln!(out, "tramp_{i}: orcc  #$D0");
            let _ = writeln!(out, "        lds   #frame_{}", i + 1);
        } else {
            let _ = writeln!(out, "tramp_{i}: lds   #frame_{}", i + 1);
        }
        out.push_str("        rti\n");
    }

    let _ = writeln!(out, "\n        org   ${:04X}", FRAMES.start());
    for i in 0..=cases.len() {
        // The last frame lands on the halt instruction the breakpoint watches.
        let landing = match cases.get(i) {
            None => "halt".to_owned(),
            Some(case) if !case.prologue.is_empty() => format!("pre_{i}"),
            Some(_) => format!("case_{i}"),
        };
        let frame = cases.get(i).map_or(Frame::CLOSING, |case| case.frame);
        write_frame(&mut out, i, frame, &landing);
    }

    let _ = writeln!(out, "\n        org   ${HALT:04X}");
    out.push_str("halt:   nop\n");
    out
}

/// One twelve-byte interrupt frame, as assembly.
pub(crate) fn write_frame(out: &mut String, i: usize, frame: Frame, landing: &str) {
    let _ = writeln!(out, "frame_{i}: fcb   ${:02X}       ; CC", frame.cc);
    let _ = writeln!(out, "        fcb   ${:02X}       ; A", frame.a);
    let _ = writeln!(out, "        fcb   ${:02X}       ; B", frame.b);
    let _ = writeln!(out, "        fcb   ${:02X}       ; DP", frame.dp);
    let _ = writeln!(out, "        fdb   ${:04X}     ; X", frame.x);
    let _ = writeln!(out, "        fdb   ${:04X}     ; Y", frame.y);
    let _ = writeln!(out, "        fdb   ${:04X}     ; U", frame.u);
    let _ = writeln!(out, "        fdb   {landing}       ; PC");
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
///   it, so it reads as zero.
///
/// `0x` in front of both sides settles both, and it settles them for the whole
/// class rather than for the two members of it we happened to trip over.
pub(crate) fn script(assembled: &asm6809::Assembled, scratch: &[u8], trace: &str) -> String {
    let mut s = String::new();
    s.push_str("# Generated by to7-dev-tools. Do not edit.\n");
    s.push_str("# The monitor never runs: this script sets PC before the first\n");
    s.push_str("# instruction, which both protects the program from the monitor's\n");
    s.push_str("# low-RAM clear and leaves the MC6846 and both PIAs unarmed.\n");

    s.push_str("\n# The scratch window. Its last word is the pointer the indirect\n");
    s.push_str("# indexed modes dereference; nothing in the batch ever writes to it.\n");
    for (i, byte) in scratch.iter().enumerate() {
        poke(&mut s, SCRATCH.start() + i as u16, *byte);
    }

    s.push_str("\n# The program and the interrupt frames.\n");
    for (addr, bytes) in assembled.segments() {
        for (i, byte) in bytes.iter().enumerate() {
            poke(&mut s, addr.wrapping_add(i as u16), *byte);
        }
    }

    let _ = writeln!(s, "\ndo pc = 0x{:04X}", CODE.start());
    let _ = writeln!(s, "bp 0x{HALT:04X},1,{{traceflush; quit}}");

    // Every access the batch makes is inside base RAM, bar MAME's dead-cycle
    // address, so a read anywhere else is an opcode fetch by a PC that is no
    // longer ours. Without this the run does not stop: it wanders through
    // unmapped memory reading `$FF`, which disassembles as `STU $FFFF`, and
    // walks forward for ever.
    //
    // The message carries `wpaddr` as well as `curpc`. Which address was
    // touched is what tells a false positive from a real runaway.
    s.push_str("\n# A PC that leaves base RAM stops the run where it left.\n");
    let below = (0x0000, *RAM.start());
    let above = (RAM.end() + 1, MAME_DEAD_CYCLE - RAM.end() - 1);
    for (base, len) in [below, above] {
        let _ = writeln!(
            s,
            "wp 0x{base:04X},0x{len:04X},r,1,\
             {{tracelog \"!! stray access at %04X from pc %04X\\n\",wpaddr,curpc; \
             traceflush; quit}}"
        );
    }

    let _ = writeln!(s, "trace {trace},,noloop,{TRACE_ACTION}");
    s.push_str("go\n");
    s
}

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

/// One byte written into the machine's memory.
///
/// The `@` form suppresses side effects. Both operands carry an explicit base
/// — see [`script`] for the two ways a bare hex byte lies.
fn poke(script: &mut String, addr: u16, byte: u8) {
    let _ = writeln!(script, "b@0x{addr:04X} = 0x{byte:02X}");
}

/// A label's address, or a panic: every label this module asks for is one it
/// emitted itself a few lines earlier.
pub(crate) fn symbol(assembled: &asm6809::Assembled, name: &str) -> u16 {
    assembled
        .symbol(name)
        .unwrap_or_else(|| panic!("`{name}` was emitted and then not found"))
}

/// `len` bytes of the assembled program, starting at `addr`.
pub(crate) fn extract(assembled: &asm6809::Assembled, addr: u16, len: usize) -> Vec<u8> {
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

/// Every group the sweep produces cases for, with how many.
#[must_use]
pub fn coverage(batches: &[Batch]) -> Vec<(Group, usize)> {
    let mut counts = Vec::new();
    for group in Group::ALL {
        let n = batches
            .iter()
            .flat_map(|b| &b.manifest.cases)
            .filter(|c| c.group == group.dir())
            .count();
        counts.push((group, n));
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four cases per opcode rather than thirty-two: the tests here are about
    /// the packing and the assembler agreeing, and both show up at any scale.
    fn batches() -> Vec<Batch> {
        sweep(0x0D15_EA5E, 4, "/tmp").expect("the generated source must assemble")
    }

    #[test]
    fn every_case_in_the_sweep_lands_in_exactly_one_batch() {
        let batches = batches();
        let total: usize = batches.iter().map(|b| b.manifest.cases.len()).sum();
        assert_eq!(total, 221 * 4);
    }

    #[test]
    fn each_batch_is_sorted_and_its_cases_are_distinct() {
        for batch in batches() {
            assert!(
                batch
                    .manifest
                    .cases
                    .windows(2)
                    .all(|w| w[0].address < w[1].address),
                "{} is not sorted",
                batch.name
            );
        }
    }

    /// The trampoline follows the instruction immediately, which is what lets
    /// the harvester read the state after it off the next trace line.
    #[test]
    fn the_trampoline_is_exactly_one_instruction_past_the_case() {
        for batch in batches() {
            for case in &batch.manifest.cases {
                assert_eq!(
                    case.trampoline.unwrap() - case.address,
                    case.bytes.len() as u16,
                    "{}",
                    case.name
                );
            }
        }
    }

    #[test]
    fn every_literal_in_every_script_carries_its_base() {
        for batch in batches() {
            for line in batch.script.lines() {
                let Some((target, value)) = line.split_once(" = ") else {
                    continue;
                };
                if !target.starts_with("b@") {
                    continue; // `do pc = 0x6000` names a register, not an address.
                }
                assert!(
                    target.starts_with("b@0x") && value.starts_with("0x"),
                    "{}: an unprefixed literal: {line}",
                    batch.name
                );
            }
        }
    }

    /// The two values that actually broke a run, kept as a named regression:
    /// `$CC` was loaded as the CC register and `$0B` as zero.
    #[test]
    fn the_two_values_that_lie_when_bare_are_written_prefixed() {
        for batch in batches() {
            assert!(!batch.script.contains("= CC"));
            assert!(!batch.script.contains("= 0B"));
        }
    }

    /// Every batch plants the pointer, or every indirect case in it walks off
    /// into whatever the scratch happened to hold.
    #[test]
    fn every_batch_plants_the_indirect_pointer() {
        for batch in batches() {
            let hi = format!("b@0x{POINTER:04X} = 0x{:02X}", POINTER_TARGET >> 8);
            let lo = format!("b@0x{:04X} = 0x{:02X}", POINTER + 1, POINTER_TARGET as u8);
            assert!(batch.script.contains(&hi), "{}", batch.name);
            assert!(batch.script.contains(&lo), "{}", batch.name);
        }
    }

    #[test]
    fn the_same_seed_produces_the_same_batches() {
        let a = sweep(7, 2, "/tmp").unwrap();
        let b = sweep(7, 2, "/tmp").unwrap();
        assert_eq!(a.len(), b.len());
        for (a, b) in a.iter().zip(&b) {
            assert_eq!(a.source, b.source);
            assert_eq!(a.script, b.script);
        }
    }

    #[test]
    fn a_stale_batch_of_the_selected_sweep_is_removed_and_the_others_are_not() {
        let dir = std::env::temp_dir().join(format!("to7-stale-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in [
            "control-00.asm",
            "control-07.manifest.json",
            "control-07.trace",
            "control-07.dbg",
            "batch-00.asm",
            "batch-12.trace",
            "control-notes.md",
            "run-mame.sh",
        ] {
            std::fs::write(dir.join(name), "").unwrap();
        }

        assert_eq!(remove_stale(&dir, "control").unwrap(), 4);
        for gone in [
            "control-00.asm",
            "control-07.manifest.json",
            "control-07.trace",
        ] {
            assert!(!dir.join(gone).exists(), "{gone} survived");
        }
        for kept in [
            "batch-00.asm",
            "batch-12.trace",
            "control-notes.md",
            "run-mame.sh",
        ] {
            assert!(dir.join(kept).exists(), "{kept} was removed");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
