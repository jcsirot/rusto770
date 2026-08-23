//! The two passes: place everything, then emit it.
//!
//! # Why there are exactly two
//!
//! Pass 1 has to know the size of every statement before any symbol is known.
//! It can, because **the assembler never guesses a size from a symbol**: an
//! address operand takes the widest form the mnemonic offers, an indexed
//! offset built from a symbol is 16 bits, and `<` is the only thing that makes
//! either smaller. So there is no convergence loop and no way for a test to
//! depend on the assembler's mood.
//!
//! Pass 2 resolves symbols, emits bytes, and range-checks everything that
//! could not be checked earlier.

use std::collections::BTreeMap;

use m6809::{AddrMode, IndexReg, Mnemonic, transfer};

use crate::error::Error;
use crate::parser::available_modes;
use crate::syntax::{
    AddrForce, Body, IndexedForm, IndexedOperand, OffsetSize, Operand, Statement, Value,
};
use crate::table::{Encoding, Table, mode_name};

/// A run of contiguous bytes and where it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub addr: u16,
    pub bytes: Vec<u8>,
}

/// Everything pass 2 produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub origin: u16,
    pub segments: Vec<Segment>,
    pub symbols: BTreeMap<String, u16>,
}

/// Mnemonics whose immediate operand is a word rather than a byte.
///
/// [`AddrMode::Immediate`] does not say how wide the operand is, and `m6809`
/// implements no 16-bit immediate instruction yet — so today this list is
/// unreachable, and it is here to be the one place that needs a line when
/// `LDX`, `LDD`, `ADDD` and the 16-bit compares land in the dispatcher. It is
/// keyed by spelling because those `Mnemonic` variants do not exist to be
/// named.
const WORD_IMMEDIATE: &[&str] = &[
    "LDD", "LDX", "LDY", "LDS", "LDU", "CMPD", "CMPX", "CMPY", "CMPS", "CMPU", "ADDD", "SUBD",
];

/// What pass 1 decided about one statement.
#[derive(Debug)]
struct Placed<'a> {
    statement: &'a Statement,
    addr: u16,
    plan: Plan,
}

#[derive(Debug)]
enum Plan {
    /// Emits nothing: a bare label, a blank line, `ORG`, or `RMB`.
    Nothing,
    Instruction(InstrPlan),
    Fcb,
    Fdb,
}

#[derive(Debug)]
struct InstrPlan {
    encoding: Encoding,
    mode: AddrMode,
    /// The whole instruction, prefix and operands included.
    len: u16,
    /// Set only for [`AddrMode::Indexed`].
    index: Option<IndexPlan>,
}

#[derive(Debug)]
struct IndexPlan {
    postbyte: u8,
    operand: IndexOperand,
}

/// What follows an indexed postbyte, and how it is computed.
#[derive(Debug)]
enum IndexOperand {
    /// Nothing follows — including the 5-bit case, where the offset is already
    /// in the postbyte.
    None,
    Offset8(Value),
    Offset16(Value),
    /// The value written is the target; the offset is the difference.
    PcRel8(Value),
    PcRel16(Value),
    /// `[n]` — an address, not an offset.
    Address16(Value),
}

impl IndexOperand {
    const fn len(&self) -> u16 {
        match self {
            Self::None => 0,
            Self::Offset8(_) | Self::PcRel8(_) => 1,
            Self::Offset16(_) | Self::PcRel16(_) | Self::Address16(_) => 2,
        }
    }
}

/// Assembles already-parsed statements.
pub fn encode(statements: &[Statement]) -> Result<Program, Error> {
    let placed = place(statements)?;
    emit(&placed)
}

// -- pass 1 ----------------------------------------------------------------

/// What pass 1 hands to pass 2.
#[derive(Debug)]
struct Placement<'a> {
    items: Vec<Placed<'a>>,
    symbols: BTreeMap<String, u16>,
    origin: u16,
}

fn place(statements: &[Statement]) -> Result<Placement<'_>, Error> {
    let table = Table::get();
    let mut symbols: BTreeMap<String, u16> = BTreeMap::new();
    let mut items = Vec::with_capacity(statements.len());
    let mut addr: u16 = 0;
    let mut origin: Option<u16> = None;

    for statement in statements {
        if let Body::Org(target) = statement.body {
            addr = target;
            origin.get_or_insert(target);
        }

        if let Some(label) = &statement.label {
            if symbols.insert(label.name.clone(), addr).is_some() {
                return Err(Error::new(
                    label.line,
                    label.column,
                    format!("label `{}` is already defined", label.name),
                ));
            }
        }

        // Where this statement goes, before it moves the counter on.
        let at = addr;
        let plan = match &statement.body {
            Body::Empty | Body::Org(_) => Plan::Nothing,
            Body::Rmb(count) => {
                addr = addr.wrapping_add(*count);
                Plan::Nothing
            }
            Body::Fcb(values) => {
                addr = addr.wrapping_add(values.len() as u16);
                Plan::Fcb
            }
            Body::Fdb(values) => {
                addr = addr.wrapping_add(2 * values.len() as u16);
                Plan::Fdb
            }
            Body::Instruction { mnemonic, operand } => {
                let plan = plan_instruction(table, *mnemonic, operand, statement)?;
                addr = addr.wrapping_add(plan.len);
                Plan::Instruction(plan)
            }
        };

        items.push(Placed {
            statement,
            addr: at,
            plan,
        });
    }

    Ok(Placement {
        items,
        symbols,
        origin: origin.unwrap_or(0),
    })
}

fn plan_instruction(
    table: &Table,
    mnemonic: Mnemonic,
    operand: &Operand,
    statement: &Statement,
) -> Result<InstrPlan, Error> {
    // From the operand's shape, the modes worth trying, in order. The first
    // one the mnemonic actually has wins — which is how `bne loop` resolves:
    // BNE has no extended form, so the bare address falls through to
    // 8-bit relative.
    let candidates: &[AddrMode] = match operand {
        Operand::Inherent => &[AddrMode::Inherent],
        Operand::Immediate(_) => &[AddrMode::Immediate],
        Operand::Address {
            force: AddrForce::Direct,
            ..
        } => &[AddrMode::Direct],
        Operand::Address { .. } => &[
            AddrMode::Extended,
            AddrMode::Relative8,
            AddrMode::Relative16,
        ],
        Operand::Indexed(_) => &[AddrMode::Indexed],
        Operand::Registers(_) => &[AddrMode::RegisterList],
        Operand::RegisterPair { .. } => &[AddrMode::RegisterPair],
    };

    let Some((mode, encoding)) = candidates
        .iter()
        .find_map(|mode| table.encoding(mnemonic, *mode).map(|e| (*mode, e)))
    else {
        let name = mnemonic.name().unwrap_or("?");
        let wanted = mode_name(candidates[0]);
        return Err(Error::new(
            statement.line,
            statement.column,
            format!(
                "{name} has no {wanted} form (it has: {})",
                available_modes(mnemonic)
            ),
        ));
    };

    let index = match operand {
        Operand::Indexed(indexed) => Some(plan_indexed(indexed)),
        _ => None,
    };

    let operand_len = match mode {
        AddrMode::Inherent => 0,
        AddrMode::Immediate => immediate_len(mnemonic),
        AddrMode::Direct
        | AddrMode::Relative8
        | AddrMode::RegisterList
        | AddrMode::RegisterPair => 1,
        AddrMode::Extended | AddrMode::Relative16 => 2,
        // One postbyte, plus whatever the postbyte says follows it.
        AddrMode::Indexed => 1 + index.as_ref().map_or(0, |p| p.operand.len()),
    };

    Ok(InstrPlan {
        encoding,
        mode,
        len: encoding.len() + operand_len,
        index,
    })
}

fn immediate_len(mnemonic: Mnemonic) -> u16 {
    let name = mnemonic.name().unwrap_or("");
    if WORD_IMMEDIATE.contains(&name) { 2 } else { 1 }
}

/// Chooses the postbyte and the offset size. This is the inverse of
/// [`m6809::indexed::decode`].
fn plan_indexed(indexed: &IndexedOperand) -> IndexPlan {
    let indirect = u8::from(indexed.indirect) << 4;
    let simple = |reg: IndexReg, mode: u8| IndexPlan {
        postbyte: 0x80 | register_bits(reg) | indirect | mode,
        operand: IndexOperand::None,
    };

    match &indexed.form {
        IndexedForm::PostInc1(reg) => simple(*reg, 0x0),
        IndexedForm::PostInc2(reg) => simple(*reg, 0x1),
        IndexedForm::PreDec1(reg) => simple(*reg, 0x2),
        IndexedForm::PreDec2(reg) => simple(*reg, 0x3),
        IndexedForm::NoOffset(reg) => simple(*reg, 0x4),
        IndexedForm::AccB(reg) => simple(*reg, 0x5),
        IndexedForm::AccA(reg) => simple(*reg, 0x6),
        IndexedForm::AccD(reg) => simple(*reg, 0xB),
        IndexedForm::ExtendedIndirect(value) => IndexPlan {
            postbyte: 0x9F,
            operand: IndexOperand::Address16(value.clone()),
        },
        IndexedForm::Offset { reg, value, size } => {
            let bits = register_bits(*reg);
            match offset_width(value, *size, indexed.indirect) {
                // A 5-bit offset carries no operand byte: it is in the
                // postbyte, and it has no indirect encoding at all.
                Width::Bits5 => {
                    let Value::Number(n) = value else {
                        unreachable!("a 5-bit offset is only ever chosen for a literal")
                    };
                    IndexPlan {
                        postbyte: bits | (*n as u8 & 0x1F),
                        operand: IndexOperand::None,
                    }
                }
                Width::Bits8 => IndexPlan {
                    postbyte: 0x88 | bits | indirect,
                    operand: IndexOperand::Offset8(value.clone()),
                },
                Width::Bits16 => IndexPlan {
                    postbyte: 0x89 | bits | indirect,
                    operand: IndexOperand::Offset16(value.clone()),
                },
            }
        }
        IndexedForm::PcRel { value, size } => {
            // PC-relative is 16 bits unless `<` says otherwise, literal or
            // not. It cannot be sized from the value: the offset depends on
            // the address of the *next* instruction, which depends on the
            // size. Fixing the size breaks the circle.
            match size {
                OffsetSize::Bits8 => IndexPlan {
                    postbyte: 0x8C | indirect,
                    operand: IndexOperand::PcRel8(value.clone()),
                },
                OffsetSize::Auto | OffsetSize::Bits16 => IndexPlan {
                    postbyte: 0x8D | indirect,
                    operand: IndexOperand::PcRel16(value.clone()),
                },
            }
        }
    }
}

enum Width {
    Bits5,
    Bits8,
    Bits16,
}

/// The sizing rules, in one place.
///
/// A symbol is always 16 bits unless forced smaller — never guessed at. A
/// literal takes the smallest form it fits in, except that the 5-bit form is
/// skipped when the operand is indirect, because that combination does not
/// exist.
fn offset_width(value: &Value, size: OffsetSize, indirect: bool) -> Width {
    match size {
        OffsetSize::Bits8 => Width::Bits8,
        OffsetSize::Bits16 => Width::Bits16,
        OffsetSize::Auto => match value {
            Value::Symbol(_) => Width::Bits16,
            Value::Number(n) => {
                if (-16..=15).contains(n) && !indirect {
                    Width::Bits5
                } else if i8::try_from(*n).is_ok() {
                    Width::Bits8
                } else {
                    Width::Bits16
                }
            }
        },
    }
}

const fn register_bits(reg: IndexReg) -> u8 {
    match reg {
        IndexReg::X => 0b0000_0000,
        IndexReg::Y => 0b0010_0000,
        IndexReg::U => 0b0100_0000,
        IndexReg::S => 0b0110_0000,
    }
}

// -- pass 2 ----------------------------------------------------------------

fn emit(placement: &Placement<'_>) -> Result<Program, Error> {
    let symbols = &placement.symbols;
    let mut segments: Vec<Segment> = Vec::new();

    for item in &placement.items {
        let bytes = match &item.plan {
            Plan::Nothing => continue,
            Plan::Fcb => {
                let Body::Fcb(values) = &item.statement.body else {
                    unreachable!()
                };
                let mut bytes = Vec::with_capacity(values.len());
                for value in values {
                    bytes.push(byte(resolve(value, symbols, item.statement)?, value, item)?);
                }
                bytes
            }
            Plan::Fdb => {
                let Body::Fdb(values) = &item.statement.body else {
                    unreachable!()
                };
                let mut bytes = Vec::with_capacity(2 * values.len());
                for value in values {
                    let word = word(resolve(value, symbols, item.statement)?, value, item)?;
                    bytes.extend_from_slice(&word.to_be_bytes());
                }
                bytes
            }
            Plan::Instruction(plan) => emit_instruction(plan, item, symbols)?,
        };

        push(&mut segments, item.addr, bytes);
    }

    Ok(Program {
        origin: placement.origin,
        segments,
        symbols: symbols.clone(),
    })
}

/// Appends to the last segment when it is contiguous, and starts a new one
/// otherwise. `ORG` and `RMB` are exactly what makes it not contiguous.
fn push(segments: &mut Vec<Segment>, addr: u16, bytes: Vec<u8>) {
    if bytes.is_empty() {
        return;
    }
    if let Some(last) = segments.last_mut() {
        if last.addr.wrapping_add(last.bytes.len() as u16) == addr {
            last.bytes.extend_from_slice(&bytes);
            return;
        }
    }
    segments.push(Segment { addr, bytes });
}

fn emit_instruction(
    plan: &InstrPlan,
    item: &Placed<'_>,
    symbols: &BTreeMap<String, u16>,
) -> Result<Vec<u8>, Error> {
    let Body::Instruction { operand, .. } = &item.statement.body else {
        unreachable!()
    };
    let mut bytes = plan.encoding.opcode_bytes();
    let next = item.addr.wrapping_add(plan.len);

    match plan.mode {
        AddrMode::Inherent => {}
        AddrMode::Immediate => {
            let Operand::Immediate(value) = operand else {
                unreachable!()
            };
            let n = resolve(value, symbols, item.statement)?;
            if immediate_len_of(plan) == 1 {
                bytes.push(byte(n, value, item)?);
            } else {
                bytes.extend_from_slice(&word(n, value, item)?.to_be_bytes());
            }
        }
        AddrMode::Direct => {
            let Operand::Address { value, .. } = operand else {
                unreachable!()
            };
            let n = resolve(value, symbols, item.statement)?;
            let byte = u8::try_from(n).map_err(|_| {
                fail(
                    item,
                    format!(
                        "{} is not in the direct page (0..255) — write it without `<` for extended",
                        show(value, n)
                    ),
                )
            })?;
            bytes.push(byte);
        }
        AddrMode::Extended => {
            let Operand::Address { value, .. } = operand else {
                unreachable!()
            };
            let n = resolve(value, symbols, item.statement)?;
            bytes.extend_from_slice(&word(n, value, item)?.to_be_bytes());
        }
        AddrMode::Relative8 | AddrMode::Relative16 => {
            let Operand::Address { value, .. } = operand else {
                unreachable!()
            };
            let target = word(resolve(value, symbols, item.statement)?, value, item)?;
            let offset = displacement(target, next);
            if plan.mode == AddrMode::Relative8 {
                let offset = i8::try_from(offset).map_err(|_| {
                    fail(
                        item,
                        format!(
                            "branch to {} is {offset} bytes away, out of reach of an 8-bit branch (-128..127) — use the long form",
                            show_name(value, target)
                        ),
                    )
                })?;
                bytes.push(offset as u8);
            } else {
                // A 16-bit displacement can always reach anywhere in a 16-bit
                // address space, so there is nothing left to check here.
                bytes.extend_from_slice(&offset.to_be_bytes());
            }
        }
        AddrMode::RegisterList => {
            let Operand::Registers(set) = operand else {
                unreachable!()
            };
            bytes.push(set.0);
        }
        // The pair was checked for mixed widths at parse time, so there is
        // nothing left to refuse here — only the postbyte to build, and
        // `m6809` owns that table.
        AddrMode::RegisterPair => {
            let Operand::RegisterPair {
                source,
                destination,
            } = operand
            else {
                unreachable!()
            };
            bytes.push(transfer::encode(*source, *destination));
        }
        AddrMode::Indexed => {
            let index = plan.index.as_ref().expect("indexed mode needs a postbyte");
            bytes.push(index.postbyte);
            emit_index_operand(&index.operand, next, item, symbols, &mut bytes)?;
        }
    }

    debug_assert_eq!(
        bytes.len() as u16,
        plan.len,
        "pass 1 and pass 2 disagree on the size of line {}",
        item.statement.line
    );
    Ok(bytes)
}

/// The zero, one or two bytes that follow an indexed postbyte.
fn emit_index_operand(
    operand: &IndexOperand,
    next: u16,
    item: &Placed<'_>,
    symbols: &BTreeMap<String, u16>,
    bytes: &mut Vec<u8>,
) -> Result<(), Error> {
    match operand {
        IndexOperand::None => {}
        IndexOperand::Offset8(value) => {
            let n = resolve(value, symbols, item.statement)?;
            bytes.push(signed_byte(n, value, item, "offset")?);
        }
        IndexOperand::Offset16(value) => {
            let n = resolve(value, symbols, item.statement)?;
            let n = i16::try_from(n).map_err(|_| {
                fail(
                    item,
                    format!("offset {} does not fit in 16 bits", show(value, n)),
                )
            })?;
            bytes.extend_from_slice(&n.to_be_bytes());
        }
        IndexOperand::PcRel8(value) => {
            let target = word(resolve(value, symbols, item.statement)?, value, item)?;
            let offset = displacement(target, next);
            let offset = i8::try_from(offset).map_err(|_| {
                fail(
                    item,
                    format!(
                        "{} is {offset} bytes from here, out of reach of an 8-bit PC-relative offset (-128..127)",
                        show_name(value, target)
                    ),
                )
            })?;
            bytes.push(offset as u8);
        }
        IndexOperand::PcRel16(value) => {
            let target = word(resolve(value, symbols, item.statement)?, value, item)?;
            bytes.extend_from_slice(&displacement(target, next).to_be_bytes());
        }
        IndexOperand::Address16(value) => {
            let n = resolve(value, symbols, item.statement)?;
            bytes.extend_from_slice(&word(n, value, item)?.to_be_bytes());
        }
    }
    Ok(())
}

fn immediate_len_of(plan: &InstrPlan) -> u16 {
    plan.len - plan.encoding.len()
}

// -- resolution and range checks -------------------------------------------

fn resolve(
    value: &Value,
    symbols: &BTreeMap<String, u16>,
    statement: &Statement,
) -> Result<i32, Error> {
    match value {
        Value::Number(n) => Ok(*n),
        Value::Symbol(name) => symbols.get(name).map(|a| i32::from(*a)).ok_or_else(|| {
            Error::new(
                statement.line,
                statement.operand_column,
                format!("undefined symbol `{name}`"),
            )
        }),
    }
}

fn fail(item: &Placed<'_>, message: String) -> Error {
    Error::new(item.statement.line, item.statement.operand_column, message)
}

/// The signed distance from `next` to `target`.
///
/// The subtraction wraps, because the CPU's does: a branch from `$0004` back
/// to `$FFF0` is twenty bytes backwards, not sixty-five thousand forwards.
/// That is also what makes the range check below mean what it says.
const fn displacement(target: u16, next: u16) -> i16 {
    target.wrapping_sub(next) as i16
}

/// A byte operand: unsigned or signed, since `#$FF` and `#-1` are the same
/// byte and both are things people write.
fn byte(n: i32, value: &Value, item: &Placed<'_>) -> Result<u8, Error> {
    if (-128..=255).contains(&n) {
        Ok(n as u8)
    } else {
        Err(fail(
            item,
            format!("{} does not fit in a byte (-128..255)", show(value, n)),
        ))
    }
}

fn signed_byte(n: i32, value: &Value, item: &Placed<'_>, what: &str) -> Result<u8, Error> {
    i8::try_from(n).map(|n| n as u8).map_err(|_| {
        fail(
            item,
            format!(
                "{what} {} does not fit in a signed byte (-128..127)",
                show(value, n)
            ),
        )
    })
}

fn word(n: i32, value: &Value, item: &Placed<'_>) -> Result<u16, Error> {
    if (-32768..=65535).contains(&n) {
        Ok(n as u16)
    } else {
        Err(fail(
            item,
            format!("{} does not fit in a word (-32768..65535)", show(value, n)),
        ))
    }
}

/// How a value reads in an error message: a symbol by name, a number as
/// written.
fn show(value: &Value, n: i32) -> String {
    match value {
        Value::Symbol(name) => format!("`{name}` (${:04X})", n as u16),
        Value::Number(_) => format!("{n}"),
    }
}

fn show_name(value: &Value, target: u16) -> String {
    match value {
        Value::Symbol(name) => format!("`{name}` (${target:04X})"),
        Value::Number(_) => format!("${target:04X}"),
    }
}
