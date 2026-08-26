//! Building one test case: the machine state it starts from, the instruction,
//! and every address that instruction will touch.
//!
//! # The shape of a case
//!
//! ```text
//! case_N:   <the instruction under test>
//! tramp_N:  lds   #frame_{N+1}
//!           rti
//! ```
//!
//! `LDS` points at a twelve-byte interrupt frame and `RTI` pulls `CC`, `A`,
//! `B`, `DP`, `X`, `Y`, `U` and `PC` out of it in one go, landing on the next
//! case. Two instructions set the entire machine, so a case costs two traced
//! lines instead of seven and there is no setup code whose correctness
//! matters.
//!
//! Two variations exist, and both are there because something would otherwise
//! derail the whole run — see [`Case::prologue`] and [`Case::guard`].
//!
//! # Addresses are computed, not hoped for
//!
//! Every case carries the complete set of addresses its instruction will read
//! or write, built **constructively**: the target address is chosen first, and
//! the register value and offset that reach it are derived from it. That is an
//! assertion about addresses, not about results, so it does not predict
//! anything the trace is meant to tell us.
//!
//! It matters because the two ways of getting it wrong are not symmetric. An
//! address read outside the window holds a value the replay's `FlatBus` does
//! not have, and the case fails for no reason — annoying, and loud. An address
//! *written* outside the window is a change MAME made that the corpus cannot
//! record, so a real difference goes undetected. That one is silent, and it is
//! the one this module exists to prevent.

use m6809::{AddrMode, Mnemonic};

use crate::catalog::{Access, Op, Shape, Width, shape};
use crate::layout::{
    CC_FLOOR, CC_RANDOM, DP, POINTER, POINTER_TARGET, STACK_BOTTOM, STACK_TOP, TARGETS, last_target,
};
use crate::rng::SplitMix64;

/// The register state a case starts from, as it sits in its interrupt frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    pub cc: u8,
    pub a: u8,
    pub b: u8,
    pub dp: u8,
    pub x: u16,
    pub y: u16,
    pub u: u16,
}

impl Frame {
    /// The frame that closes a batch.
    ///
    /// It belongs to no case: the last trampoline pulls it to land on the halt
    /// instruction the debugger script breaks on. Its registers are never
    /// read, but `CC` still carries `E`, `F` and `I` so that nothing about a
    /// generated frame is ever an exception.
    pub const CLOSING: Self = Self {
        cc: CC_FLOOR,
        a: 0,
        b: 0,
        dp: DP,
        x: 0,
        y: 0,
        u: 0,
    };

    /// `A` and `B` as the 16-bit accumulator the `D,R` indexed form uses.
    const fn d(self) -> u16 {
        ((self.a as u16) << 8) | self.b as u16
    }
}

/// One generated case, before assembly.
#[derive(Debug, Clone)]
pub struct Case {
    pub op: Op,
    /// `"LDA indexed #7 (,X++)"`.
    pub name: String,
    pub frame: Frame,
    /// One instruction that runs *before* the case, with the frame's registers.
    ///
    /// `PSHS` and `PULS` need `S` inside the scratch window, and `S` is the one
    /// register a frame cannot choose — after the `RTI` it is whatever the
    /// frame layout leaves, which is out among the frames. A `PSHS` from there
    /// would write twelve bytes the corpus cannot see, straight through the
    /// frames of later cases.
    ///
    /// So for those cases the frame's `PC` points one instruction earlier, at
    /// an `LDS` that puts `S` where it belongs. It is still not setup code
    /// whose correctness matters: if the `LDS` were wrong the trace would say
    /// so, and the case would remain valid — it would merely test a state
    /// nobody intended.
    pub prologue: Option<String>,
    /// The instruction under test, as the assembler will read it.
    pub body: String,
    /// Whether the trampoline needs an `ORCC #$D0` before its `RTI`.
    ///
    /// `PULS CC` takes its new `CC` from the scratch window, which holds
    /// whatever earlier cases left there. If that byte has `E` clear, the
    /// trampoline's `RTI` pulls three bytes instead of twelve and the run is
    /// over. Everywhere else the value flowing into `CC` is one this module
    /// chose, and it is chosen with `E`, `F` and `I` set.
    pub guard: bool,
    /// Every address the instruction reads or writes.
    pub touched: Vec<u16>,
    /// The subset it writes. Kept apart because the pointer at `$700E` is only
    /// safe for as long as nothing writes above `$700B`.
    pub written: Vec<u16>,
}

impl Case {
    /// How many bytes the instruction itself encodes to.
    ///
    /// Used to lay a batch out before assembling it; [`crate::batch`] then
    /// checks the assembler agrees. A prediction that is never confronted is
    /// how a layout quietly goes wrong.
    #[must_use]
    pub fn encoded_len(&self) -> u16 {
        let prefix = u16::from(self.op.prefix().is_some());
        let operand = match self.op.mode {
            AddrMode::Inherent => 0,
            AddrMode::Immediate => shape(self.op.mnemonic).width.bytes(),
            AddrMode::Direct | AddrMode::RegisterList | AddrMode::RegisterPair => 1,
            AddrMode::Extended => 2,
            AddrMode::Indexed => 1 + indexed_operand_len(&self.body),
            AddrMode::Relative8 | AddrMode::Relative16 => unreachable!("not in scope"),
        };
        prefix + 1 + operand
    }
}

/// The bytes an indexed postbyte is followed by, read back off the operand
/// text this module produced.
fn indexed_operand_len(body: &str) -> u16 {
    // A sixteen-bit offset, a sixteen-bit PC-relative, or the extended
    // indirect address; then the eight-bit offset; then everything that fits
    // in the postbyte alone.
    if body.contains(",pcr") || body.contains('>') || body.contains("[$") {
        2
    } else {
        u16::from(body.contains('<'))
    }
}

/// Builds one case for `op`. `index` runs from 1 to the number of cases per
/// opcode and only ever appears in the name.
#[must_use]
pub fn build(rng: &mut SplitMix64, op: Op, index: u32) -> Case {
    let mut frame = Frame {
        cc: CC_FLOOR | (rng.next_u8() & CC_RANDOM),
        a: rng.next_u8(),
        b: rng.next_u8(),
        dp: DP,
        x: target(rng, Width::Byte),
        y: target(rng, Width::Byte),
        u: target(rng, Width::Byte),
    };

    let mut case = Case {
        op,
        name: String::new(),
        frame,
        prologue: None,
        body: String::new(),
        guard: false,
        touched: Vec::new(),
        written: Vec::new(),
    };

    let mnemonic = op.name.to_lowercase();
    let shape = shape(op.mnemonic);

    let (operand, label) = match op.mode {
        AddrMode::Inherent => (String::new(), "inherent".to_owned()),
        AddrMode::Immediate => (immediate(rng, op, shape), "immediate".to_owned()),
        AddrMode::Direct => {
            let addr = target(rng, shape.width);
            case.touched = accessed(addr, shape);
            case.written = written(addr, shape);
            (format!("<${:02X}", addr as u8), "direct".to_owned())
        }
        AddrMode::Extended => {
            let addr = target(rng, shape.width);
            case.touched = accessed(addr, shape);
            case.written = written(addr, shape);
            (format!(">${addr:04X}"), "extended".to_owned())
        }
        AddrMode::Indexed => {
            let form = FORMS[(index as usize) % FORMS.len()];
            let operand = indexed(rng, form, shape, &mut frame, &mut case);
            (operand, "indexed".to_owned())
        }
        AddrMode::RegisterList => {
            let operand = register_list(rng, op, &mut frame, &mut case);
            (operand, "register list".to_owned())
        }
        AddrMode::RegisterPair => {
            let operand = register_pair(rng, op, &mut frame);
            (operand, "register pair".to_owned())
        }
        AddrMode::Relative8 | AddrMode::Relative16 => unreachable!("not in scope"),
    };

    case.frame = frame;
    case.body = if operand.is_empty() {
        mnemonic
    } else {
        format!("{mnemonic}   {operand}")
    };
    case.name = if operand.is_empty() {
        format!("{} {label} #{index}", op.name)
    } else {
        format!("{} {label} #{index} ({operand})", op.name)
    };
    case
}

/// An address in [`TARGETS`], wide enough for `width`.
fn target(rng: &mut SplitMix64, width: Width) -> u16 {
    let span = u32::from(last_target(width.bytes()) - TARGETS.start() + 1);
    TARGETS.start() + rng.below(span) as u16
}

/// The addresses an access of this shape reaches, starting at `addr`.
fn accessed(addr: u16, shape: Shape) -> Vec<u16> {
    match shape.access {
        Access::None => Vec::new(),
        _ => (0..shape.width.bytes()).map(|i| addr + i).collect(),
    }
}

/// The subset of those that are written.
fn written(addr: u16, shape: Shape) -> Vec<u16> {
    match shape.access {
        Access::Write | Access::ReadWrite => (0..shape.width.bytes()).map(|i| addr + i).collect(),
        Access::None | Access::Read => Vec::new(),
    }
}

/// An immediate operand.
///
/// `ANDCC` is the one that needs watching: it can only clear bits, and
/// clearing `E` costs the run — the trampoline's `RTI` would pull three bytes
/// instead of twelve. `ORCC` only sets bits and is safe as it comes.
fn immediate(rng: &mut SplitMix64, op: Op, shape: Shape) -> String {
    match op.mnemonic {
        Mnemonic::Andcc => format!("#${:02X}", rng.next_u8() | CC_FLOOR),
        _ => match shape.width {
            Width::Byte => format!("#${:02X}", rng.next_u8()),
            Width::Word => format!("#${:04X}", rng.next_u64() as u16),
        },
    }
}

/// The indexed forms the sweep uses, cycled through so that every opcode with
/// an indexed mode meets all of them.
///
/// `PcRel8` is absent and that is a limitation rather than an oversight: the
/// program lives in `$6000-$6FFF` and the scratch window is at `$7000`, four
/// kilobytes away, well out of reach of a signed byte. `indexed_ea.rs` covers
/// the eight-bit PC-relative decoding exhaustively; what the corpus adds is
/// the effective-address arithmetic, and `PcRel16` walks the same path.
const FORMS: [Form; 20] = [
    Form::NoOffset,
    Form::Offset5,
    Form::Offset8,
    Form::Offset16,
    Form::AccA,
    Form::AccB,
    Form::AccD,
    Form::PostInc1,
    Form::PostInc2,
    Form::PreDec1,
    Form::PreDec2,
    Form::PcRel16,
    Form::IndNoOffset,
    Form::IndOffset8,
    Form::IndOffset16,
    Form::IndPostInc2,
    Form::IndPreDec2,
    Form::IndAccB,
    Form::IndPcRel16,
    Form::IndExtended,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    NoOffset,
    Offset5,
    Offset8,
    Offset16,
    AccA,
    AccB,
    AccD,
    PostInc1,
    PostInc2,
    PreDec1,
    PreDec2,
    PcRel16,
    IndNoOffset,
    IndOffset8,
    IndOffset16,
    IndPostInc2,
    IndPreDec2,
    IndAccB,
    IndPcRel16,
    IndExtended,
}

impl Form {
    /// Whether the address the postbyte computes is the effective address, or
    /// the address of a word holding it.
    const fn indirect(self) -> bool {
        matches!(
            self,
            Self::IndNoOffset
                | Self::IndOffset8
                | Self::IndOffset16
                | Self::IndPostInc2
                | Self::IndPreDec2
                | Self::IndAccB
                | Self::IndPcRel16
                | Self::IndExtended
        )
    }
}

/// Builds an indexed operand that reaches the window, and sets whichever
/// register it needs.
fn indexed(
    rng: &mut SplitMix64,
    form: Form,
    shape: Shape,
    frame: &mut Frame,
    case: &mut Case,
) -> String {
    // What the postbyte must compute, and where the access finally lands. For
    // an indirect form those differ: the postbyte reaches the pointer word and
    // the access goes wherever the pointer says.
    let (computed, effective) = if form.indirect() {
        (POINTER, POINTER_TARGET)
    } else {
        let addr = target(rng, shape.width);
        (addr, addr)
    };

    // An indirect postbyte reads its pointer whatever the instruction is --
    // including `LEAX`, which touches no memory otherwise.
    if form.indirect() {
        case.touched.push(POINTER);
        case.touched.push(POINTER + 1);
    }
    case.touched.extend(accessed(effective, shape));
    case.written.extend(written(effective, shape));

    // Read the accumulators out before the closure below borrows the frame:
    // `A`, `B` and `D` are offsets in three of these forms, and the register
    // they offset is in the same struct.
    let (a, b, d) = (
        frame.a as i8 as i16 as u16,
        frame.b as i8 as i16 as u16,
        frame.d(),
    );

    let register = ["x", "y", "u"][rng.below(3) as usize];
    let mut set = |value: u16| match register {
        "x" => frame.x = value,
        "y" => frame.y = value,
        _ => frame.u = value,
    };

    match form {
        Form::NoOffset => {
            set(computed);
            format!(",{register}")
        }
        Form::Offset5 => {
            let offset = rng.below(32) as i32 - 16;
            set((i32::from(computed) - offset) as u16);
            format!("{offset},{register}")
        }
        Form::Offset8 => {
            let offset = rng.below(256) as i32 - 128;
            set((i32::from(computed) - offset) as u16);
            format!("<{offset},{register}")
        }
        Form::Offset16 => {
            let offset = rng.next_u64() as i16;
            set(computed.wrapping_sub(offset as u16));
            format!(">{offset},{register}")
        }
        Form::AccA => {
            set(computed.wrapping_sub(a));
            format!("a,{register}")
        }
        Form::AccB | Form::IndAccB => {
            set(computed.wrapping_sub(b));
            let indirect = form == Form::IndAccB;
            bracket(indirect, format!("b,{register}"))
        }
        Form::AccD => {
            set(computed.wrapping_sub(d));
            format!("d,{register}")
        }
        Form::PostInc1 => {
            set(computed);
            format!(",{register}+")
        }
        Form::PostInc2 | Form::IndPostInc2 => {
            set(computed);
            bracket(form == Form::IndPostInc2, format!(",{register}++"))
        }
        Form::PreDec1 => {
            set(computed + 1);
            format!(",-{register}")
        }
        Form::PreDec2 | Form::IndPreDec2 => {
            set(computed + 2);
            bracket(form == Form::IndPreDec2, format!(",--{register}"))
        }
        Form::PcRel16 | Form::IndPcRel16 => {
            // `n,PCR` takes the target address, not the offset: the assembler
            // works the distance out. `>` forces the sixteen-bit form, which
            // is the only one that can span the four kilobytes from the code
            // to the window.
            bracket(form == Form::IndPcRel16, format!(">${computed:04X},pcr"))
        }
        Form::IndNoOffset => {
            set(computed);
            format!("[,{register}]")
        }
        Form::IndOffset8 => {
            let offset = rng.below(256) as i32 - 128;
            set((i32::from(computed) - offset) as u16);
            format!("[<{offset},{register}]")
        }
        Form::IndOffset16 => {
            let offset = rng.next_u64() as i16;
            set(computed.wrapping_sub(offset as u16));
            format!("[>{offset},{register}]")
        }
        Form::IndExtended => format!("[${computed:04X}]"),
    }
}

fn bracket(indirect: bool, operand: String) -> String {
    if indirect {
        format!("[{operand}]")
    } else {
        operand
    }
}

/// The registers a push or pull postbyte may name, in stacking order.
///
/// `PC` is absent from pulls and present in pushes: pulling it is a jump, and
/// the trampoline after the case depends on the instruction falling through.
const STACKABLE: [(&str, u16); 8] = [
    ("cc", 1),
    ("a", 1),
    ("b", 1),
    ("dp", 1),
    ("x", 2),
    ("y", 2),
    ("other", 2),
    ("pc", 2),
];

/// `PSHS`, `PULS`, `PSHU` and `PULU`.
fn register_list(rng: &mut SplitMix64, op: Op, frame: &mut Frame, case: &mut Case) -> String {
    let pushing = matches!(op.name, "PSHS" | "PSHU");
    let on_s = matches!(op.name, "PSHS" | "PULS");
    // The bit that names the *other* stack pointer: `U` in a `PSHS` postbyte,
    // `S` in a `PSHU` one.
    let other = if on_s { "u" } else { "s" };

    let mut names = Vec::new();
    let mut size = 0;
    for (name, width) in STACKABLE {
        if name == "pc" && !pushing {
            continue; // pulling PC is a jump
        }
        if rng.below(2) == 0 {
            continue;
        }
        names.push(if name == "other" { other } else { name });
        size += width;
    }
    if names.is_empty() {
        names.push("a");
        size = 1;
    }

    // A push writes downwards from the stack pointer; a pull reads upwards.
    let (pointer, first) = if pushing {
        (STACK_TOP, STACK_TOP - size)
    } else {
        (STACK_BOTTOM, STACK_BOTTOM)
    };
    let bytes: Vec<u16> = (0..size).map(|i| first + i).collect();
    case.touched.extend(&bytes);
    if pushing {
        case.written.extend(&bytes);
    }

    if on_s {
        // `S` cannot come from the frame -- see `Case::prologue`.
        case.prologue = Some(format!("lds   #${pointer:04X}"));
    } else {
        frame.u = pointer;
    }
    case.guard = !pushing && names.contains(&"cc");

    names.join(",")
}

/// The 6809's register-pair postbyte, as `TFR` and `EXG` spell it.
///
/// `PC` is absent: `TFR X,PC` is a jump, and the trampoline depends on the
/// instruction falling through. The pair must also be same-width or `m6809`
/// traps it, which is why the two halves never mix.
const WORD_REGS: [&str; 5] = ["d", "x", "y", "u", "s"];
const BYTE_REGS: [&str; 4] = ["a", "b", "cc", "dp"];

/// `TFR` and `EXG`.
fn register_pair(rng: &mut SplitMix64, op: Op, frame: &mut Frame) -> String {
    if rng.below(2) == 0 {
        let src = WORD_REGS[rng.below(WORD_REGS.len() as u32) as usize];
        let dst = WORD_REGS[rng.below(WORD_REGS.len() as u32) as usize];
        return format!("{src},{dst}");
    }

    let mut src = BYTE_REGS[rng.below(BYTE_REGS.len() as u32) as usize];
    let mut dst = BYTE_REGS[rng.below(BYTE_REGS.len() as u32) as usize];

    // Whatever flows into `CC` has to carry `E`, `F` and `I`, or the
    // trampoline's `RTI` pulls the wrong number of bytes and the run ends.
    // `DP` is $70, which has `E` clear, so only an accumulator will do -- and
    // only an accumulator is a value this module gets to choose.
    let exchanging = op.mnemonic == Mnemonic::Exg;
    let writes_cc = dst == "cc" || (exchanging && src == "cc");
    if writes_cc {
        let feeding = if dst == "cc" { &mut src } else { &mut dst };
        if *feeding != "cc" {
            *feeding = ["a", "b"][rng.below(2) as usize];
            match *feeding {
                "a" => frame.a |= CC_FLOOR,
                _ => frame.b |= CC_FLOOR,
            }
        }
    }

    format!("{src},{dst}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::linear_opcodes;
    use crate::layout::{OPERANDS, SCRATCH};

    fn sweep(cases_per_op: u32) -> Vec<Case> {
        let mut rng = SplitMix64::new(0x0D15_EA5E);
        let mut cases = Vec::new();
        for op in linear_opcodes() {
            for index in 1..=cases_per_op {
                cases.push(build(&mut rng, op, index));
            }
        }
        cases
    }

    /// The window is the only memory the corpus can see. An address outside it
    /// is a case that fails for no reason at best, and a change MAME made that
    /// the corpus never records at worst.
    #[test]
    fn every_address_every_case_touches_is_inside_the_window() {
        for case in sweep(32) {
            for addr in &case.touched {
                assert!(
                    SCRATCH.contains(addr),
                    "{}: ${addr:04X} is outside the window",
                    case.name
                );
            }
        }
    }

    /// The indirect pointer only works because nothing overwrites it. Every
    /// write in the whole sweep has to stay below it.
    #[test]
    fn nothing_in_the_whole_sweep_writes_to_the_indirect_pointer() {
        for case in sweep(32) {
            for addr in &case.written {
                assert!(
                    OPERANDS.contains(addr),
                    "{} writes ${addr:04X}, above the operand range",
                    case.name
                );
                assert!(*addr < POINTER, "{} writes the pointer", case.name);
            }
        }
    }

    /// Every value this module lets flow into `CC` carries `E`, `F` and `I`.
    /// The one place it cannot -- `PULS CC`, whose byte comes from the window
    /// -- must ask for the trampoline guard instead.
    #[test]
    fn nothing_can_clear_e_without_asking_for_the_guard() {
        for case in sweep(32) {
            assert_eq!(case.frame.cc & CC_FLOOR, CC_FLOOR, "{}", case.name);
            if case.op.mnemonic == Mnemonic::Andcc {
                let mask = case.body.rsplit_once("#$").unwrap().1;
                let mask = u8::from_str_radix(mask, 16).unwrap();
                assert_eq!(mask & CC_FLOOR, CC_FLOOR, "{}", case.name);
            }
            if case.body.starts_with("puls") || case.body.starts_with("pulu") {
                assert_eq!(
                    case.guard,
                    case.body.contains("cc"),
                    "{} guards wrongly",
                    case.name
                );
            }
        }
    }

    /// A `TFR` or `EXG` that writes `PC` is a jump, and the trampoline after
    /// the case would never run.
    #[test]
    fn no_register_postbyte_names_pc_where_it_would_jump() {
        for case in sweep(32) {
            match case.op.mode {
                AddrMode::RegisterPair => assert!(!case.body.contains("pc"), "{}", case.name),
                AddrMode::RegisterList if case.body.starts_with("pul") => {
                    assert!(!case.body.contains("pc"), "{}", case.name);
                }
                _ => {}
            }
        }
    }

    /// `S` is the one register a frame cannot set, so every case that needs it
    /// somewhere specific must say so with a prologue -- and no other case
    /// should carry one.
    #[test]
    fn only_the_cases_that_cannot_choose_s_have_a_prologue() {
        for case in sweep(32) {
            let needs_s = matches!(case.op.name, "PSHS" | "PULS");
            assert_eq!(case.prologue.is_some(), needs_s, "{}", case.name);
        }
    }

    #[test]
    fn the_same_seed_produces_the_same_sweep() {
        let a: Vec<String> = sweep(4).into_iter().map(|c| c.body).collect();
        let b: Vec<String> = sweep(4).into_iter().map(|c| c.body).collect();
        assert_eq!(a, b);
    }
}
