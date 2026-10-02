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
//! # Control flow
//!
//! A case that moves `PC` has no single place to land, so it has a *set* of
//! them: see [`Control`] and `crate::batch`. The instruction's target is a label
//! the layout decides, written `@L` in [`Case::body`] and resolved when the
//! batch is assembled; whatever the frame must set to reach it is a [`Fixup`].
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

use crate::catalog::{Access, Op, Shape, Width, is_branch, shape};
use crate::layout::{
    CALL_STACK, CARRIER, CC_FLOOR, CC_RANDOM, DP, POINTER, POINTER_TARGET, STACK_BOTTOM, STACK_TOP,
    TARGETS, last_target,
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

    fn set(&mut self, reg: Reg, value: u16) {
        match reg {
            Reg::X => self.x = value,
            Reg::Y => self.y = value,
            Reg::U => self.u = value,
        }
    }

    /// This frame with every [`Fixup`] applied, given where the landing ended
    /// up. The addition wraps: an offset is whatever puts the sum on the
    /// effective address modulo 2^16.
    #[must_use]
    pub fn resolved(mut self, fixups: &[Fixup], landing: u16) -> Self {
        for fixup in fixups {
            match *fixup {
                Fixup::Reg(reg, delta) => self.set(reg, (i32::from(landing) + delta) as u16),
                Fixup::Dp => self.dp = (landing >> 8) as u8,
            }
        }
        self
    }
}

/// The three registers a frame can point somewhere with, besides `S`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reg {
    X,
    Y,
    U,
}

impl Reg {
    /// The assembler spelling.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
            Self::U => "u",
        }
    }
}

/// The register that carries the landing address to the carrier word.
///
/// **Never the index register**: the index register is already spoken for, and
/// the postbyte reads it *after* the prologue has run, so a carrier that was
/// also the index would have to hold two values at once. `Y`, and `U` when `Y`
/// is the index.
#[must_use]
pub const fn carrier(index: Reg) -> Reg {
    match index {
        Reg::Y => Reg::U,
        Reg::X | Reg::U => Reg::Y,
    }
}

/// Something the frame has to set that depends on where a landing ended up,
/// and that therefore cannot be known until the batch has been assembled once.
///
/// Frames live in a separate `org` from the code, so changing their content
/// moves no code: assemble, read the symbols, fill the frames, assemble again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fixup {
    /// The register becomes the landing address plus a delta.
    Reg(Reg, i32),
    /// `DP` becomes the high byte of the landing address, so that a direct-mode
    /// `JMP` or `JSR` reaches it with the low byte.
    Dp,
}

/// One instruction that runs before the case, with the frame's registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prologue {
    /// `lds #addr`.
    SetS(u16),
    /// `sty <$0C` or `stu <$0C`: store the landing address at [`CARRIER`].
    StoreCarrier(Reg),
}

impl Prologue {
    /// The instruction, as the assembler will read it.
    #[must_use]
    pub fn text(self) -> String {
        match self {
            Self::SetS(addr) => format!("lds   #${addr:04X}"),
            Self::StoreCarrier(reg) => format!("st{}   <${:02X}", reg.name(), CARRIER as u8),
        }
    }

    /// How many bytes it encodes to: `lds #` and `sty` are on page two.
    #[must_use]
    pub const fn size(self) -> u16 {
        match self {
            Self::SetS(_) => 4,
            Self::StoreCarrier(Reg::Y) => 3,
            Self::StoreCarrier(_) => 2,
        }
    }

    /// The addresses it writes.
    #[must_use]
    pub fn writes(self) -> Vec<u16> {
        match self {
            Self::SetS(_) => Vec::new(),
            Self::StoreCarrier(_) => vec![CARRIER, CARRIER + 1],
        }
    }
}

/// What a case that moves `PC` needs from the layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    /// Whether the target is a subroutine (`rts`, which returns to the call's
    /// trampoline) rather than a landing (`lds`/`rti`, which goes on to the
    /// next case).
    pub call: bool,
    /// Whether falling through to the trampoline is a legal path: a conditional
    /// branch, `BRN` included. `BRA`, `LBRA` and `JMP` always go to the target.
    pub falls_through: bool,
    /// Whether the target has to be within a signed byte of the end of the
    /// instruction: a short branch, `BSR`, or `n,PCR` with an eight-bit offset.
    pub short: bool,
    /// Where `S` sits for a call, and so which two bytes `RTS` reads back.
    pub return_reads: Vec<u16>,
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
    ///
    /// Several, in order, for an indirect `JSR`: it needs `S` and it needs the
    /// carrier word.
    pub prologue: Vec<Prologue>,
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
    /// What the frame sets once the landing's address is known. Empty for every
    /// case that does not move `PC`.
    pub fixups: Vec<Fixup>,
    /// Present for a branch, jump or call.
    pub control: Option<Control>,
    /// Every address the instruction reads or writes.
    pub touched: Vec<u16>,
    /// The subset it writes. Kept apart because the pointer at `$700E` is only
    /// safe for as long as the instruction writes nothing above `$700B` and a
    /// prologue nothing above `$700D`.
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
            AddrMode::Direct
            | AddrMode::RegisterList
            | AddrMode::RegisterPair
            | AddrMode::Relative8 => 1,
            AddrMode::Extended | AddrMode::Relative16 => 2,
            AddrMode::Indexed => 1 + indexed_operand_len(&self.body),
        };
        prefix + 1 + operand
    }

    /// How many bytes the prologue encodes to.
    #[must_use]
    pub fn prologue_len(&self) -> u16 {
        self.prologue.iter().map(|p| p.size()).sum()
    }

    /// Every address a prologue writes.
    #[must_use]
    pub fn prologue_writes(&self) -> Vec<u16> {
        self.prologue.iter().flat_map(|p| p.writes()).collect()
    }
}

/// The bytes an indexed postbyte is followed by, read back off the operand
/// text this module produced.
fn indexed_operand_len(body: &str) -> u16 {
    // An eight-bit PC-relative first: it is the one form with `<` and `,pcr`
    // together. Then a sixteen-bit offset, a sixteen-bit PC-relative, or the
    // extended indirect address; then the eight-bit offset; then everything
    // that fits in the postbyte alone.
    if body.contains(",pcr") && body.contains('<') {
        1
    } else if body.contains(",pcr") || body.contains('>') || body.contains("[$") {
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
        prologue: Vec::new(),
        body: String::new(),
        guard: false,
        fixups: Vec::new(),
        control: None,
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
            let operand = indexed(rng, form, shape, &mut frame, &mut case, Goal::Window);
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
        AddrMode::Relative8 | AddrMode::Relative16 => unreachable!("see build_control"),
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

/// Builds one case for a branch, jump or call.
///
/// The frame is drawn as it is for every other case, `CC` included: whether a
/// conditional branch is taken is **recorded** from the trace, not chosen here.
/// With `N`, `Z`, `V` and `C` random most conditions go about half and half.
///
/// `RTS` has no case of its own. It is the target of every call and runs as the
/// next instruction after it, so its "before" is the call's "after": the layout
/// emits one per call and the harvest files it.
///
/// # Panics
///
/// If `op` is `RTS`, or not a control opcode at all.
#[must_use]
pub fn build_control(rng: &mut SplitMix64, op: Op, index: u32) -> Case {
    let mut frame = Frame {
        cc: CC_FLOOR | (rng.next_u8() & CC_RANDOM),
        a: rng.next_u8(),
        b: rng.next_u8(),
        dp: DP,
        x: target(rng, Width::Byte),
        y: target(rng, Width::Byte),
        u: target(rng, Width::Byte),
    };

    let call = matches!(op.name, "BSR" | "LBSR" | "JSR");
    let mut case = Case {
        op,
        name: String::new(),
        frame,
        prologue: Vec::new(),
        body: String::new(),
        guard: false,
        fixups: Vec::new(),
        control: None,
        touched: Vec::new(),
        written: Vec::new(),
    };

    // A call pushes two bytes onto `S`, and after the `RTI` `S` is out among the
    // frames: those two bytes would land where the corpus cannot see them. The
    // same prologue `PSHS` uses puts `S` in the window.
    let mut return_reads = Vec::new();
    if call {
        let span = u32::from(CALL_STACK.end() - CALL_STACK.start() + 1);
        let s = CALL_STACK.start() + rng.below(span) as u16;
        case.prologue.push(Prologue::SetS(s));
        return_reads = vec![s - 2, s - 1];
        case.touched.extend(&return_reads);
        case.written.extend(&return_reads);
    }

    let mut short = false;
    let (operand, shown, label) = match op.mode {
        AddrMode::Relative8 => {
            short = true;
            ("@L".to_owned(), String::new(), "relative")
        }
        AddrMode::Relative16 => ("@L".to_owned(), String::new(), "relative"),
        AddrMode::Direct => {
            // The one case where `DP` is not `$70`: the frame sets it to the
            // landing's high byte, and the operand is the low byte.
            case.fixups.push(Fixup::Dp);
            ("<$@LO".to_owned(), String::new(), "direct")
        }
        AddrMode::Extended => (">@L".to_owned(), String::new(), "extended"),
        AddrMode::Indexed => {
            let form = JUMP_FORMS[(index as usize) % JUMP_FORMS.len()];
            short = form == Form::PcRel8;
            let operand = indexed(
                rng,
                form,
                shape(op.mnemonic),
                &mut frame,
                &mut case,
                Goal::Jump,
            );
            let shown = format!(" ({})", operand.replace("@L", "target"));
            (operand, shown, "indexed")
        }
        _ => panic!("{} is not a control opcode with a case of its own", op.name),
    };

    case.frame = frame;
    case.body = format!("{}   {operand}", op.name.to_lowercase());
    case.name = format!("{} {label} #{index}{shown}", op.name);
    case.control = Some(Control {
        call,
        falls_through: is_branch(op.name) && !matches!(op.name, "BRA" | "LBRA"),
        short,
        return_reads,
    });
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
/// `PcRel8` is absent here and that is a limitation rather than an oversight:
/// the program lives in `$6000-$6FFF` and the scratch window is at `$7000`, four
/// kilobytes away, well out of reach of a signed byte. `indexed_ea.rs` covers
/// the eight-bit PC-relative decoding exhaustively; what the corpus adds is
/// the effective-address arithmetic, and `PcRel16` walks the same path. The
/// control sweep does cover it, for `JMP` and `JSR`: see [`JUMP_FORMS`].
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
    /// Eight-bit `n,PCR`. Only a `JMP` or `JSR` can use it, and only because the
    /// landing is in the code and the layout keeps it within reach.
    PcRel8,
    IndNoOffset,
    IndOffset8,
    IndOffset16,
    IndPostInc2,
    IndPreDec2,
    IndAccB,
    IndPcRel16,
    IndExtended,
}

/// The forms `JMP` and `JSR` cycle through: the twenty above, plus the
/// eight-bit PC-relative one the window could never reach.
///
/// `S` is not an index register in any of them, and cannot be: it is not
/// chosen by the frame, and for `JSR` it is also the stack the push goes to.
const JUMP_FORMS: [Form; 21] = [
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
    Form::PcRel8,
    Form::IndNoOffset,
    Form::IndOffset8,
    Form::IndOffset16,
    Form::IndPostInc2,
    Form::IndPreDec2,
    Form::IndAccB,
    Form::IndPcRel16,
    Form::IndExtended,
];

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

/// What an indexed operand has to reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Goal {
    /// A memory operand inside the scratch window: the first sweep.
    Window,
    /// A landing, for `JMP` and `JSR`. Where it is is not known until the batch
    /// has been assembled once, so what the frame sets becomes a [`Fixup`].
    Jump,
}

/// An address the postbyte must compute: one that is known now, or the landing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Anchor {
    Fixed(u16),
    Landing,
}

impl Anchor {
    /// How the assembler is told the address, for the forms that name it.
    fn text(self) -> String {
        match self {
            Self::Fixed(addr) => format!("${addr:04X}"),
            Self::Landing => "@L".to_owned(),
        }
    }
}

/// Builds an indexed operand that reaches its goal, and sets whichever
/// register it needs.
// One arm per form, as in the dispatcher: being able to grep for a form and land
// on the line that decides it is worth more than the length costs.
#[allow(clippy::too_many_lines)]
fn indexed(
    rng: &mut SplitMix64,
    form: Form,
    shape: Shape,
    frame: &mut Frame,
    case: &mut Case,
    goal: Goal,
) -> String {
    // What the postbyte must compute, and where the access finally lands. For
    // an indirect form those differ: the postbyte reaches the pointer word and
    // the access goes wherever the pointer says.
    let (anchor, effective, pointer) = match (goal, form.indirect()) {
        (Goal::Window, true) => (Anchor::Fixed(POINTER), Some(POINTER_TARGET), POINTER),
        (Goal::Window, false) => {
            let addr = target(rng, shape.width);
            (Anchor::Fixed(addr), Some(addr), 0)
        }
        // A jump touches nothing at its target. An indirect one reads its
        // pointer from the carrier, which a prologue fills with the landing.
        (Goal::Jump, true) => (Anchor::Fixed(CARRIER), None, CARRIER),
        (Goal::Jump, false) => (Anchor::Landing, None, 0),
    };

    // An indirect postbyte reads its pointer whatever the instruction is --
    // including `LEAX`, which touches no memory otherwise.
    if form.indirect() {
        case.touched.push(pointer);
        case.touched.push(pointer + 1);
    }
    if let Some(effective) = effective {
        case.touched.extend(accessed(effective, shape));
        case.written.extend(written(effective, shape));
    }

    // Read the accumulators out before the closure below borrows the frame:
    // `A`, `B` and `D` are offsets in three of these forms, and the register
    // they offset is in the same struct.
    let (a, b, d) = (
        i32::from(frame.a as i8),
        i32::from(frame.b as i8),
        i32::from(frame.d()),
    );

    let register = [Reg::X, Reg::Y, Reg::U][rng.below(3) as usize];
    let name = register.name();
    let mut fixups = Vec::new();
    // Every form is "the register is the address plus a delta": the delta is
    // what the form subtracts or adds on the way to the effective address.
    let mut set = |delta: i32| match anchor {
        Anchor::Fixed(addr) => frame.set(register, (i32::from(addr) + delta) as u16),
        Anchor::Landing => fixups.push(Fixup::Reg(register, delta)),
    };

    let operand = match form {
        Form::NoOffset => {
            set(0);
            format!(",{name}")
        }
        Form::Offset5 => {
            let offset = rng.below(32) as i32 - 16;
            set(-offset);
            format!("{offset},{name}")
        }
        Form::Offset8 => {
            let offset = rng.below(256) as i32 - 128;
            set(-offset);
            format!("<{offset},{name}")
        }
        Form::Offset16 => {
            let offset = rng.next_u64() as i16;
            set(-i32::from(offset));
            format!(">{offset},{name}")
        }
        Form::AccA => {
            set(-a);
            format!("a,{name}")
        }
        Form::AccB | Form::IndAccB => {
            set(-b);
            let indirect = form == Form::IndAccB;
            bracket(indirect, format!("b,{name}"))
        }
        Form::AccD => {
            set(-d);
            format!("d,{name}")
        }
        Form::PostInc1 => {
            set(0);
            format!(",{name}+")
        }
        Form::PostInc2 | Form::IndPostInc2 => {
            set(0);
            bracket(form == Form::IndPostInc2, format!(",{name}++"))
        }
        Form::PreDec1 => {
            set(1);
            format!(",-{name}")
        }
        Form::PreDec2 | Form::IndPreDec2 => {
            set(2);
            bracket(form == Form::IndPreDec2, format!(",--{name}"))
        }
        Form::PcRel16 | Form::IndPcRel16 => {
            // `n,PCR` takes the target address, not the offset: the assembler
            // works the distance out. `>` forces the sixteen-bit form, which
            // is the only one that can span the four kilobytes from the code
            // to the window.
            bracket(form == Form::IndPcRel16, format!(">{},pcr", anchor.text()))
        }
        Form::PcRel8 => {
            // The one form the window cannot reach, and the landing can: it is
            // in the code, and the layout keeps it within a signed byte.
            assert_eq!(goal, Goal::Jump, "the window is out of an eight-bit reach");
            format!("<{},pcr", anchor.text())
        }
        Form::IndNoOffset => {
            set(0);
            format!("[,{name}]")
        }
        Form::IndOffset8 => {
            let offset = rng.below(256) as i32 - 128;
            set(-offset);
            format!("[<{offset},{name}]")
        }
        Form::IndOffset16 => {
            let offset = rng.next_u64() as i16;
            set(-i32::from(offset));
            format!("[>{offset},{name}]")
        }
        Form::IndExtended => format!("[{}]", anchor.text()),
    };

    // An indirect jump's pointer is the carrier word, and filling it takes a
    // register that holds the landing address and a prologue that stores it.
    if goal == Goal::Jump && form.indirect() {
        let carrying = carrier(register);
        fixups.push(Fixup::Reg(carrying, 0));
        case.prologue.push(Prologue::StoreCarrier(carrying));
    }
    case.fixups.extend(fixups);
    operand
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
        case.prologue = vec![Prologue::SetS(pointer)];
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
    use crate::catalog::{control_opcodes, linear_opcodes};
    use crate::layout::{OPERANDS, SCRATCH};

    fn linear(cases_per_op: u32) -> Vec<Case> {
        let mut rng = SplitMix64::new(0x0D15_EA5E);
        let mut cases = Vec::new();
        for op in linear_opcodes() {
            for index in 1..=cases_per_op {
                cases.push(build(&mut rng, op, index));
            }
        }
        cases
    }

    /// `RTS` has no case of its own: the layout emits one per call.
    fn control(cases_per_op: u32) -> Vec<Case> {
        let mut rng = SplitMix64::new(0x0D15_EA5E);
        let mut cases = Vec::new();
        for op in control_opcodes().into_iter().filter(|op| op.name != "RTS") {
            for index in 1..=cases_per_op {
                cases.push(build_control(&mut rng, op, index));
            }
        }
        cases
    }

    /// Both sweeps: every invariant below has to hold for both.
    fn sweep(cases_per_op: u32) -> Vec<Case> {
        let mut cases = linear(cases_per_op);
        cases.extend(control(cases_per_op));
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
    /// write in the whole sweep has to stay below it -- the prologues' too.
    #[test]
    fn nothing_in_the_whole_sweep_writes_to_the_indirect_pointer() {
        for case in sweep(32) {
            for addr in case.written.iter().chain(&case.prologue_writes()) {
                assert!(*addr < POINTER, "{} writes the pointer", case.name);
            }
        }
    }

    /// *The instruction under test* never writes above `$700B`.
    #[test]
    fn the_instruction_under_test_never_writes_above_the_operand_range() {
        for case in sweep(32) {
            for addr in &case.written {
                assert!(
                    OPERANDS.contains(addr),
                    "{} writes ${addr:04X}, above the operand range",
                    case.name
                );
            }
        }
    }

    /// *A prologue* may write the carrier word and nothing else.
    #[test]
    fn a_prologue_writes_only_the_carrier_word() {
        let mut stores = 0;
        for case in sweep(32) {
            for addr in case.prologue_writes() {
                assert!(
                    (CARRIER..CARRIER + 2).contains(&addr),
                    "{}: a prologue writes ${addr:04X}",
                    case.name
                );
                stores += 1;
            }
        }
        assert!(
            stores > 0,
            "no prologue writes anything, so this proves nothing"
        );
    }

    /// The carrier is never the index register, whichever one that is.
    #[test]
    fn the_carrier_is_never_the_index_register() {
        for index in [Reg::X, Reg::Y, Reg::U] {
            assert_ne!(carrier(index), index);
        }
        assert_eq!(carrier(Reg::Y), Reg::U);
        assert_eq!(carrier(Reg::X), Reg::Y);
    }

    /// In every indirect jump the prologue stores a register that is not the
    /// one the postbyte indexes with, and the frame loads it with the landing.
    #[test]
    fn every_indirect_jump_stores_its_landing_from_a_register_it_is_not_indexing_with() {
        let mut seen = 0;
        for case in control(32).iter().filter(|c| c.body.contains('[')) {
            let [.., Prologue::StoreCarrier(carrying)] = case.prologue[..] else {
                panic!("{}: an indirect jump with no carrier prologue", case.name);
            };
            assert!(
                !case.body.contains(&format!(",{}", carrying.name()))
                    && !case.body.contains(&format!("{}]", carrying.name())),
                "{} indexes with its own carrier",
                case.name
            );
            assert!(
                case.fixups.contains(&Fixup::Reg(carrying, 0)),
                "{}",
                case.name
            );
            seen += 1;
        }
        assert!(seen > 0);
    }

    /// `S` is never an index register in a jump or a call, and every call puts
    /// `S` where its push stays in the operand range.
    #[test]
    fn a_call_pushes_inside_the_window_and_s_never_indexes() {
        for case in control(32) {
            assert!(!case.body.contains(",s"), "{}", case.name);
            let control = case.control.as_ref().unwrap();
            if control.call {
                assert!(matches!(case.prologue[0], Prologue::SetS(s) if CALL_STACK.contains(&s)));
                assert_eq!(control.return_reads.len(), 2);
                assert_eq!(control.return_reads, case.written[..2]);
            } else {
                assert!(control.return_reads.is_empty());
            }
        }
    }

    /// Only a direct jump moves `DP`, and only to the landing's page.
    #[test]
    fn only_a_direct_jump_chooses_dp() {
        for case in control(32) {
            assert_eq!(
                case.fixups.contains(&Fixup::Dp),
                case.op.mode == AddrMode::Direct,
                "{}",
                case.name
            );
        }
    }

    /// A short reach is asked of exactly the instructions that have only a
    /// signed byte to get there with.
    #[test]
    fn a_short_reach_is_asked_of_short_branches_bsr_and_eight_bit_pc_relative() {
        for case in control(32) {
            let want = case.op.mode == AddrMode::Relative8 || case.body.contains("<@L,pcr");
            assert_eq!(case.control.as_ref().unwrap().short, want, "{}", case.name);
        }
    }

    /// Every one of the 21 jump forms comes up.
    #[test]
    fn every_jump_form_is_generated_for_jmp_and_jsr() {
        for name in ["JMP", "JSR"] {
            let bodies: Vec<String> = control(32)
                .into_iter()
                .filter(|c| c.op.name == name && c.op.mode == AddrMode::Indexed)
                .map(|c| c.body)
                .collect();
            assert!(
                bodies.iter().any(|b| b.contains("<@L,pcr")),
                "{name}: no 8-bit PCR"
            );
            assert!(
                bodies.iter().any(|b| b.contains("[$")),
                "{name}: no extended indirect"
            );
            assert!(
                bodies.iter().any(|b| b.contains(",--")),
                "{name}: no auto-decrement"
            );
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
        for case in linear(32) {
            let needs_s = matches!(case.op.name, "PSHS" | "PULS");
            if case.control.is_none() {
                assert_eq!(!case.prologue.is_empty(), needs_s, "{}", case.name);
            }
        }
    }

    #[test]
    fn the_same_seed_produces_the_same_sweep() {
        let a: Vec<String> = sweep(4).into_iter().map(|c| c.body).collect();
        let b: Vec<String> = sweep(4).into_iter().map(|c| c.body).collect();
        assert_eq!(a, b);
    }
}
