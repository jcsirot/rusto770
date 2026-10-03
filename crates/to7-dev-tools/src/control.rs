//! The control sweep: branches, jumps, calls and returns, laid out in batches
//! of their own.
//!
//! A linear case has one place it may land, the trampoline right after it. A
//! case that moves `PC` has a *set*: see [`crate::batch::ManifestCase::landings`].
//! Every landing is a trampoline in its own right (`lds #frame_{N+1}`, `rti`),
//! so every path leads to the next case.
//!
//! ```text
//! case_N:   beq   land_N          ; the instruction under test
//! tramp_N:  lds   #frame_{N+1}    ; landing if not taken
//!           rti
//!           ...                   ; other cases' code
//! land_N:   lds   #frame_{N+1}    ; landing if taken
//!           rti
//! ```
//!
//! A call's target is an `rts` instead, and the `rts` is itself a case: it
//! returns to the call's `tramp_N`, so the return address it pops is the one the
//! call just pushed, and the trace recorded both.
//!
//! # Offsets come from placement, not from filler
//!
//! The offset has to vary, positive and negative, small and large. It does so by
//! **interleaving the landings among the other cases' code**: a batch is a
//! sequence of blocks, and each landing goes a random number of blocks before or
//! after its case. No byte is ever there just to take up space, and every byte
//! of the program is something a correct CPU might execute.
//!
//! The exception, stated rather than hidden: after `BRA`, `LBRA` and `JMP` the
//! trampoline is dead code for a correct CPU. It is there on purpose. It keeps
//! the fall-through address occupied, so that the target can never *be* the
//! fall-through (a case where taken and not taken go to the same place cannot
//! tell them apart), and a CPU that falls through anyway lands somewhere
//! unplanned and the harvest says so.
//!
//! # Two passes, and why the second is safe
//!
//! Where a landing ends up is only known after assembly, and the frame has to
//! name it: `DP` for a direct `JMP`, a register for an indexed one, a carrier
//! for an indirect one. The assembler has no expressions, so the batch is
//! assembled twice. **Frames live in a separate `org`, so changing their content
//! moves no code**; the first pass fills them with placeholders, the symbols
//! are read, the frames are filled in and the second pass must come out with
//! every symbol where it was and every code byte as it was. The one byte that
//! legitimately differs is the operand of a direct `JMP` or `JSR`, which *is* the
//! landing's low byte; it is masked in the comparison and nothing else is.

use std::collections::HashSet;
use std::fmt::Write as _;

use crate::batch::{
    Batch, FRAME_SIZE, Manifest, ManifestCase, TRAMPOLINE_SIZE, check, check_segments, extract,
    fresh_scratch, script, symbol, write_frame,
};
use crate::case::{Case, Fixup, build_control};
use crate::catalog::control_opcodes;
use crate::layout::{CODE, FRAMES, HALT};
use crate::rng::{self, SplitMix64};

/// What keeps the control stream apart from the first sweep's: the generator
/// is seeded with `seed ^ CONTROL_STREAM`, so the existing batches are drawn
/// exactly as they always were and regenerate byte for byte.
///
/// Changing it changes which control cases exist, and nothing else.
pub const CONTROL_STREAM: u64 = 0xC0DE_0004_C0DE_0004;

/// How many blocks away a short branch's landing may be put at first. A block is
/// ten or so bytes, so this is comfortably inside a signed byte most of the
/// time; the repair loop deals with the rest.
const SHORT_SPAN: u32 = 10;

/// `lds #frame`, `rti`.
const LANDING_SIZE: u16 = TRAMPOLINE_SIZE;

/// `rts`.
const SUBROUTINE_SIZE: u16 = 1;

/// The entry: `lds #frame_0`, `rti`.
const ENTRY_SIZE: u16 = TRAMPOLINE_SIZE;

/// One block of a batch's program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Block {
    Entry,
    /// `[prologue] case tramp`.
    Case(usize),
    /// The landing, or for a call the subroutine, of case `n`.
    Target(usize),
}

/// Generates the control sweep: every branch, jump and call, `cases_per_op`
/// cases each, packed into as many batches as it takes.
///
/// `RTS` has no count of its own: each call gets one, so it has as many cases
/// as there are calls.
///
/// # Errors
///
/// If `asm6809` refuses a generated program, which would be a bug here or a gap
/// in the assembler.
pub fn sweep(seed: u64, cases_per_op: u32, trace_dir: &str) -> Result<Vec<Batch>, asm6809::Error> {
    let mut rng = SplitMix64::new(seed ^ CONTROL_STREAM);
    let mut cases = Vec::new();
    for op in control_opcodes().into_iter().filter(|op| op.name != "RTS") {
        for index in 1..=cases_per_op {
            cases.push(build_control(&mut rng, op, index));
        }
    }
    // Scatters the branches among the jumps and the calls, as the first sweep
    // does for its stores and its loads.
    rng::shuffle(&mut rng, &mut cases);

    let mut batches = Vec::new();
    for chunk in pack(&cases) {
        let name = format!("control-{:02}", batches.len());
        let trace = format!("{trace_dir}/{name}.trace");
        batches.push(assemble(&mut rng, &name, chunk, &trace)?);
    }
    Ok(batches)
}

/// How many bytes of program one case costs: its own block and its target's.
fn program_size(case: &Case) -> u16 {
    block_size(case, Block::Case(0)) + block_size(case, Block::Target(0))
}

fn block_size(case: &Case, block: Block) -> u16 {
    match block {
        Block::Entry => ENTRY_SIZE,
        Block::Case(_) => case.prologue_len() + case.encoded_len() + TRAMPOLINE_SIZE,
        Block::Target(_) if case.control.as_ref().is_some_and(|c| c.call) => SUBROUTINE_SIZE,
        Block::Target(_) => LANDING_SIZE,
    }
}

/// Splits the sweep into batches that fit in the code and frame regions.
fn pack(cases: &[Case]) -> Vec<&[Case]> {
    let code_room = CODE.end() - CODE.start() + 1 - ENTRY_SIZE;
    let frame_room = (FRAMES.end() - FRAMES.start() + 1) / FRAME_SIZE - 1;

    let mut chunks = Vec::new();
    let mut start = 0;
    let mut code = 0;
    for (i, case) in cases.iter().enumerate() {
        let cost = program_size(case);
        if code + cost > code_room || i - start + 1 > usize::from(frame_room) {
            chunks.push(&cases[start..i]);
            start = i;
            code = 0;
        }
        code += cost;
    }
    if start < cases.len() {
        chunks.push(&cases[start..]);
    }
    chunks
}

/// Which side of its case a landing was put on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Before,
    After,
}

/// Decides the order of a batch's blocks.
///
/// The case blocks go in execution order, so the frames chain forwards. Each
/// landing is then inserted among them: a few blocks away for something that
/// must stay within a signed byte, anywhere in the batch for something that
/// need not. What is asked of a short reach is checked afterwards from the
/// sizes, and a landing that ended up out of reach is moved right next to its
/// case.
///
/// That repair terminates. A landing next to its case is *settled*: only its own
/// case's neighbours are ever inserted beside it, so nothing is ever put between
/// the two and its offset never changes again. Every round settles at least one
/// violator, and there are only so many landings.
pub(crate) fn place(rng: &mut SplitMix64, cases: &[Case]) -> Vec<Block> {
    let mut order = vec![Block::Entry];
    order.extend((0..cases.len()).map(Block::Case));
    let mut sides = Vec::with_capacity(cases.len());

    for (i, case) in cases.iter().enumerate() {
        let short = case.control.as_ref().is_some_and(|c| c.short);
        let at = position(&order, Block::Case(i));
        let forward = rng.below(2) == 0;
        let gap = if short {
            let skipped = rng.below(SHORT_SPAN) as usize;
            if forward {
                at + 1 + skipped
            } else {
                at.saturating_sub(skipped)
            }
        } else {
            1 + rng.below(order.len() as u32) as usize
        };
        // Never ahead of the entry, which has to be where the batch starts.
        let gap = gap.clamp(1, order.len());
        sides.push(if gap > at { Side::After } else { Side::Before });
        order.insert(gap, Block::Target(i));
    }

    let mut settled = vec![false; cases.len()];
    loop {
        let layout = Layout::of(&order, cases);
        let violators: Vec<usize> = (0..cases.len())
            .filter(|&i| !settled[i] && !layout.in_reach(i, cases))
            .collect();
        if violators.is_empty() {
            return order;
        }
        for (i, side) in sides.iter().enumerate() {
            if !violators.contains(&i) {
                continue;
            }
            order.retain(|b| *b != Block::Target(i));
            let at = position(&order, Block::Case(i));
            let gap = match side {
                Side::After => at + 1,
                Side::Before => at,
            };
            order.insert(gap, Block::Target(i));
            settled[i] = true;
        }
    }
}

fn position(order: &[Block], block: Block) -> usize {
    order
        .iter()
        .position(|b| *b == block)
        .expect("every block is in the order")
}

/// Where everything is, worked out from the sizes alone.
///
/// This is a prediction, and [`assemble`] confronts it with the assembler's
/// symbols: a layout that is computed and never confronted is how a layout
/// quietly goes wrong.
pub(crate) struct Layout {
    /// Where the block of case `i` starts, prologue included.
    block: Vec<u16>,
    /// Where case `i`'s landing or subroutine is.
    pub(crate) target: Vec<u16>,
    /// Where the next free byte is.
    pub(crate) end: u16,
}

impl Layout {
    pub(crate) fn of(order: &[Block], cases: &[Case]) -> Self {
        let mut block = vec![0; cases.len()];
        let mut target = vec![0; cases.len()];
        let mut at = *CODE.start();
        for b in order {
            match *b {
                Block::Entry => {}
                Block::Case(i) => block[i] = at,
                Block::Target(i) => target[i] = at,
            }
            at += match *b {
                Block::Entry => ENTRY_SIZE,
                Block::Case(i) | Block::Target(i) => block_size(&cases[i], *b),
            };
        }
        Self {
            block,
            target,
            end: at,
        }
    }

    /// Where the instruction under test is.
    pub(crate) fn instruction(&self, i: usize, cases: &[Case]) -> u16 {
        self.block[i] + cases[i].prologue_len()
    }

    /// Where `PC` goes if the instruction does not branch.
    pub(crate) fn fall_through(&self, i: usize, cases: &[Case]) -> u16 {
        self.instruction(i, cases) + cases[i].encoded_len()
    }

    /// The signed distance from the end of the instruction to its target.
    pub(crate) fn offset(&self, i: usize, cases: &[Case]) -> i32 {
        i32::from(self.target[i]) - i32::from(self.fall_through(i, cases))
    }

    /// Whether the target is where the instruction can reach.
    fn in_reach(&self, i: usize, cases: &[Case]) -> bool {
        let short = cases[i].control.as_ref().is_some_and(|c| c.short);
        !short || (-128..=127).contains(&self.offset(i, cases))
    }
}

/// Assembles one batch, twice, and checks the assembler agreed with the plan.
fn assemble(
    rng: &mut SplitMix64,
    name: &str,
    cases: &[Case],
    trace: &str,
) -> Result<Batch, asm6809::Error> {
    let order = place(rng, cases);
    let layout = Layout::of(&order, cases);
    assert!(
        layout.end <= *CODE.end() + 1,
        "{name}: the code runs to ${:04X}, past the code region",
        layout.end
    );

    // Pass one: placeholders for everything that depends on where a landing is.
    let first = asm6809::assemble(&source(cases, &order, &vec![0; cases.len()]))?;
    let landings: Vec<u16> = (0..cases.len())
        .map(|i| symbol(&first, &target_label(&cases[i], i)))
        .collect();

    // Pass two: the real thing.
    let source = source(cases, &order, &landings);
    let assembled = asm6809::assemble(&source)?;
    same_layout(name, cases, &first, &assembled);

    let mut manifest = Manifest {
        batch: name.to_owned(),
        cases: Vec::new(),
    };
    for (i, case) in cases.iter().enumerate() {
        let address = symbol(&assembled, &format!("case_{i}"));
        let trampoline = symbol(&assembled, &format!("tramp_{i}"));
        let target = landings[i];

        // The assembler against the plan.
        assert_eq!(address, layout.instruction(i, cases), "{}", case.name);
        assert_eq!(trampoline, layout.fall_through(i, cases), "{}", case.name);
        assert_eq!(target, layout.target[i], "{}", case.name);
        if !case.prologue.is_empty() {
            let pre = symbol(&assembled, &format!("pre_{i}"));
            assert_eq!(
                address - pre,
                case.prologue_len(),
                "{}: prologue size",
                case.name
            );
        }

        let bytes = extract(&assembled, address, (trampoline - address) as usize);
        check(case, address, &bytes);
        let control = case.control.as_ref().expect("a control case");

        // Falling through is a legal path only for a conditional branch. For
        // the others the trampoline is there and is not a landing.
        let mut allowed = Vec::new();
        if control.falls_through {
            allowed.push(trampoline);
        }
        allowed.push(target);
        manifest.cases.push(ManifestCase {
            address,
            name: case.name.clone(),
            mnemonic: case.op.name.to_owned(),
            group: case.op.group.dir().to_owned(),
            addressing_mode: format!("{:?}", case.op.mode).to_lowercase(),
            bytes,
            trampoline: Some(trampoline),
            landings: allowed,
        });

        // The `rts` every call returns from, which is a case of its own: its
        // "before" is the call's "after", and it lands on the call's trampoline.
        if control.call {
            let rts = extract(&assembled, target, 1);
            assert_eq!(rts, [0x39], "{}: the subroutine is not an RTS", case.name);
            manifest.cases.push(ManifestCase {
                address: target,
                name: format!("RTS inherent (returns from {})", case.name),
                mnemonic: "RTS".to_owned(),
                group: case.op.group.dir().to_owned(),
                addressing_mode: "inherent".to_owned(),
                bytes: rts,
                trampoline: None,
                landings: vec![trampoline],
            });
        }
    }
    manifest.cases.sort_by_key(|c| c.address);

    check_segments(name, &assembled);
    let scratch = fresh_scratch(rng);
    Ok(Batch {
        name: name.to_owned(),
        source,
        script: script(&assembled, &scratch, trace),
        manifest,
    })
}

fn target_label(case: &Case, i: usize) -> String {
    if case.control.as_ref().is_some_and(|c| c.call) {
        format!("sub_{i}")
    } else {
        format!("land_{i}")
    }
}

/// The two passes agree: every symbol where it was, every code byte as it was,
/// bar the direct operands that are the landing's low byte.
///
/// This is what makes filling the frames in afterwards legitimate. If the second
/// pass moved anything, the landings read off the first would be wrong, and the
/// frames would send the cases somewhere nobody planned.
fn same_layout(
    name: &str,
    cases: &[Case],
    first: &asm6809::Assembled,
    second: &asm6809::Assembled,
) {
    let mut masked = HashSet::new();
    for (i, case) in cases.iter().enumerate() {
        for label in [
            format!("case_{i}"),
            format!("tramp_{i}"),
            target_label(case, i),
        ] {
            assert_eq!(
                symbol(first, &label),
                symbol(second, &label),
                "{name}: {label} moved"
            );
        }
        if case.fixups.contains(&Fixup::Dp) {
            masked.insert(symbol(second, &format!("case_{i}")) + 1);
        }
    }
    for i in 0..=cases.len() {
        let label = format!("frame_{i}");
        assert_eq!(
            symbol(first, &label),
            symbol(second, &label),
            "{name}: {label} moved"
        );
    }

    let (a, b) = (first.segments(), second.segments());
    assert_eq!(
        a.len(),
        b.len(),
        "{name}: the second pass has a different shape"
    );
    for ((base_a, bytes_a), (base_b, bytes_b)) in a.iter().zip(&b) {
        assert_eq!(base_a, base_b, "{name}: a segment moved");
        assert_eq!(
            bytes_a.len(),
            bytes_b.len(),
            "{name}: a segment changed size"
        );
        if *base_a >= *FRAMES.start() {
            continue; // the frames are what the second pass fills in
        }
        for (k, (x, y)) in bytes_a.iter().zip(*bytes_b).enumerate() {
            let at = base_a + k as u16;
            assert!(
                x == y || masked.contains(&at),
                "{name}: code byte at ${at:04X} differs between the passes"
            );
        }
    }
}

/// The whole batch as assembly. `landings[i]` is where case `i`'s target is, or
/// zero on the first pass.
fn source(cases: &[Case], order: &[Block], landings: &[u16]) -> String {
    let mut out = String::new();
    out.push_str("; Generated by to7-dev-tools. Do not edit.\n;\n");
    out.push_str("; The control sweep. A case that moves PC has several places it may land,\n");
    out.push_str("; and every one of them is a trampoline: LDS points at the next twelve-byte\n");
    out.push_str("; interrupt frame and RTI pulls CC, A, B, DP, X, Y, U and PC out of it.\n");
    out.push_str("; The landings sit among the other cases' code, which is what varies the\n");
    out.push_str("; offsets without a byte of filler.\n");
    let _ = writeln!(out, "        org   ${:04X}", CODE.start());

    for block in order {
        match *block {
            Block::Entry => out.push_str("entry:  lds   #frame_0\n        rti\n"),
            Block::Case(i) => case_block(&mut out, i, &cases[i], landings[i]),
            Block::Target(i) => target_block(&mut out, i, &cases[i]),
        }
    }

    let _ = writeln!(out, "\n        org   ${:04X}", FRAMES.start());
    for i in 0..=cases.len() {
        let landing = match cases.get(i) {
            None => "halt".to_owned(),
            Some(case) if !case.prologue.is_empty() => format!("pre_{i}"),
            Some(_) => format!("case_{i}"),
        };
        let frame = cases
            .get(i)
            .zip(landings.get(i))
            .map_or(crate::case::Frame::CLOSING, |(case, &landing)| {
                case.frame.resolved(&case.fixups, landing)
            });
        write_frame(&mut out, i, frame, &landing);
    }

    let _ = writeln!(out, "\n        org   ${HALT:04X}");
    out.push_str("halt:   nop\n");
    out
}

fn case_block(out: &mut String, i: usize, case: &Case, landing: u16) {
    let control = case.control.as_ref().expect("a control case");
    let _ = writeln!(out, "\n; --- {} ---", case.name);
    if !case.prologue.is_empty() {
        out.push_str(
            "; A prologue. A call pushes two bytes onto S, and after the RTI S is out among\n\
             ; the frames, so an LDS puts it in the window. An indirect jump needs a pointer\n\
             ; that follows the case: the frame loads the landing's address into a spare\n\
             ; register and the store puts it at $700C-$700D, the only place a prologue may\n\
             ; write. The store sets N, Z and V, which is harmless: the case's `before`\n\
             ; state is the trace line taken after the prologue.\n",
        );
        for (n, prologue) in case.prologue.iter().enumerate() {
            if n == 0 {
                let _ = writeln!(out, "pre_{i}:   {}", prologue.text());
            } else {
                let _ = writeln!(out, "        {}", prologue.text());
            }
        }
    }
    let label = target_label(case, i);
    let body = case
        .body
        .replace("@LO", &format!("{:02X}", landing & 0xFF))
        .replace("@L", &label);
    let _ = writeln!(out, "case_{i}:  {body}");
    if !control.falls_through {
        out.push_str(
            "; Never reached by a correct CPU. It keeps the fall-through address occupied,\n\
             ; so the target can never be the fall-through, and a CPU that falls through\n\
             ; anyway lands somewhere unplanned.\n",
        );
    }
    let _ = writeln!(out, "tramp_{i}: lds   #frame_{}", i + 1);
    out.push_str("        rti\n");
}

fn target_block(out: &mut String, i: usize, case: &Case) {
    if case.control.as_ref().is_some_and(|c| c.call) {
        let _ = writeln!(out, "\n; --- the subroutine of {} ---", case.name);
        out.push_str("; An RTS case of its own: it returns to the call's trampoline.\n");
        let _ = writeln!(out, "sub_{i}:  rts");
    } else {
        let _ = writeln!(out, "\n; --- the landing of {} ---", case.name);
        let _ = writeln!(out, "land_{i}: lds   #frame_{}", i + 1);
        out.push_str("        rti\n");
    }
}

/// Which batches belong to this sweep, by name.
#[must_use]
pub fn is_control_batch(batch: &Batch) -> bool {
    batch.name.starts_with("control-")
}

#[cfg(test)]
mod tests {
    use super::*;
    use m6809::AddrMode;

    /// Four cases per opcode rather than thirty-two: the tests here are about
    /// the layout and the assembler agreeing, and both show up at any scale.
    fn batches() -> Vec<Batch> {
        sweep(0x0D15_EA5E, 4, "/tmp").expect("the generated source must assemble")
    }

    #[test]
    fn every_case_lands_in_exactly_one_batch_and_every_call_has_its_return() {
        let total: usize = batches().iter().map(|b| b.manifest.cases.len()).sum();
        // 40 opcodes with a case of their own, four each, and an RTS for each of
        // the 5 x 4 calls.
        assert_eq!(total, 40 * 4 + 5 * 4);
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

    #[test]
    fn the_trampoline_is_exactly_one_instruction_past_the_case() {
        for batch in batches() {
            for case in &batch.manifest.cases {
                let Some(trampoline) = case.trampoline else {
                    assert_eq!(case.mnemonic, "RTS", "{}", case.name);
                    continue;
                };
                assert_eq!(
                    trampoline - case.address,
                    case.bytes.len() as u16,
                    "{}",
                    case.name
                );
            }
        }
    }

    /// Read back off the bytes, independently of the generator: every branch,
    /// short or long, goes to a landing that was planned, and never to the
    /// fall-through.
    #[test]
    fn every_branch_target_is_a_planned_landing_and_never_the_fall_through() {
        let mut short = 0;
        let mut long = 0;
        for batch in batches() {
            for case in &batch.manifest.cases {
                let len = case.bytes.len() as i32;
                let offset = match (case.addressing_mode.as_str(), case.bytes.len()) {
                    ("relative8", 2) => {
                        short += 1;
                        i32::from(case.bytes[1] as i8)
                    }
                    ("relative16", 3) => {
                        long += 1;
                        i32::from(i16::from_be_bytes([case.bytes[1], case.bytes[2]]))
                    }
                    ("relative16", 4) => {
                        long += 1;
                        i32::from(i16::from_be_bytes([case.bytes[2], case.bytes[3]]))
                    }
                    _ => continue,
                };
                let target = (i32::from(case.address) + len + offset) as u16;
                assert!(
                    case.landings.contains(&target),
                    "{}: lands on ${target:04X}",
                    case.name
                );
                assert_ne!(
                    Some(target),
                    case.trampoline,
                    "{}: taken is the fall-through",
                    case.name
                );
                assert_ne!(offset, 0, "{}", case.name);
            }
        }
        assert!(short > 0 && long > 0);
    }

    /// Short branches cover both signs, and long ones go well beyond a byte.
    #[test]
    fn offsets_are_positive_and_negative_and_the_long_ones_are_long() {
        let mut offsets: Vec<(bool, i32)> = Vec::new();
        for batch in sweep(0x0D15_EA5E, 32, "/tmp").unwrap() {
            for case in &batch.manifest.cases {
                match (case.addressing_mode.as_str(), case.bytes.len()) {
                    ("relative8", 2) => offsets.push((true, i32::from(case.bytes[1] as i8))),
                    ("relative16", 4) => {
                        let o = i16::from_be_bytes([case.bytes[2], case.bytes[3]]);
                        offsets.push((false, i32::from(o)));
                    }
                    _ => {}
                }
            }
        }
        let of = |short: bool| {
            offsets
                .iter()
                .filter(move |(s, _)| *s == short)
                .map(|(_, o)| *o)
        };
        assert!(of(true).any(|o| o < 0) && of(true).any(|o| o > 0));
        assert!(of(false).any(|o| o < -128) && of(false).any(|o| o > 127));
    }

    /// Only a conditional branch may fall through; a call's only landing is its
    /// subroutine, and its `RTS` lands on the call's trampoline.
    #[test]
    fn the_landing_sets_are_what_each_kind_of_instruction_allows() {
        for batch in batches() {
            for case in &batch.manifest.cases {
                match case.mnemonic.as_str() {
                    "BRA" | "LBRA" | "JMP" | "BSR" | "LBSR" | "JSR" => {
                        assert_eq!(case.landings.len(), 1, "{}", case.name);
                        assert_ne!(Some(case.landings[0]), case.trampoline, "{}", case.name);
                    }
                    "RTS" => {
                        assert_eq!(case.trampoline, None);
                        assert_eq!(case.landings.len(), 1);
                    }
                    _ => {
                        assert_eq!(case.landings.len(), 2, "{}", case.name);
                        assert!(
                            case.landings.contains(&case.trampoline.unwrap()),
                            "{}",
                            case.name
                        );
                    }
                }
            }
        }
    }

    /// An `RTS` returns to the trampoline of the call whose target it is.
    #[test]
    fn every_rts_returns_to_the_trampoline_of_the_call_that_reached_it() {
        for batch in batches() {
            let rts: Vec<_> = batch
                .manifest
                .cases
                .iter()
                .filter(|c| c.mnemonic == "RTS")
                .collect();
            assert!(!rts.is_empty());
            for rts in rts {
                let call = batch
                    .manifest
                    .cases
                    .iter()
                    .find(|c| c.landings == [rts.address] && c.mnemonic != "RTS")
                    .unwrap_or_else(|| panic!("{} has no call", rts.name));
                assert_eq!(rts.landings, [call.trampoline.unwrap()], "{}", rts.name);
            }
        }
    }

    /// Everything fits: the code stays in the code region and the frames chain.
    #[test]
    fn nothing_is_placed_outside_the_code_region() {
        for batch in batches() {
            for case in &batch.manifest.cases {
                assert!(CODE.contains(&case.address), "{}", case.name);
                for landing in &case.landings {
                    assert!(CODE.contains(landing), "{}", case.name);
                }
            }
        }
    }

    #[test]
    fn every_indexed_jump_is_a_jmp_or_a_jsr() {
        for batch in batches() {
            for case in &batch.manifest.cases {
                if case.addressing_mode == format!("{:?}", AddrMode::Indexed).to_lowercase() {
                    assert!(matches!(case.mnemonic.as_str(), "JMP" | "JSR"));
                }
            }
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

    /// The control stream is its own: it does not share a draw with the first
    /// sweep, so that sweep's batches are exactly what they were.
    #[test]
    fn the_control_stream_is_not_the_first_sweeps() {
        assert_ne!(CONTROL_STREAM, 0);
        let linear = crate::batch::sweep(7, 1, "/tmp").unwrap();
        assert!(linear.iter().all(|b| !is_control_batch(b)));
        assert!(sweep(7, 1, "/tmp").unwrap().iter().all(is_control_batch));
    }

    /// The plan this module made, confronted with the assembler, is checked
    /// inside `assemble`; this is the same figure from outside, for the largest
    /// batch.
    #[test]
    fn a_batch_fills_the_code_region_without_leaving_it() {
        for batch in sweep(0x0D15_EA5E, 32, "/tmp").unwrap() {
            let last = batch
                .manifest
                .cases
                .iter()
                .map(|c| c.address)
                .max()
                .unwrap();
            assert!(last <= *CODE.end());
        }
    }
}
