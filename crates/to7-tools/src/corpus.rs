//! The corpus schema, shared by the harvester that writes it and the replay
//! test that reads it.
//!
//! The JSON is pretty-printed and committed. That is deliberate: a corpus is
//! only trustworthy if a regeneration produces a diff a human can read, and a
//! compressed or single-line file produces one nobody will look at.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

/// One harvested instruction: the state before, the state after, the bytes,
/// and what it cost.
///
/// Nothing here is computed. `initial` and `final_state` are both transcribed
/// from MAME's trace; `bytes` come from the generator's manifest, which is the
/// one thing the trace does not carry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Case {
    /// A human-readable name, `"ADDA immediate #1"`.
    pub name: String,
    /// The instruction's bytes, opcode first.
    pub bytes: Vec<u8>,
    /// The machine before the instruction ran.
    pub initial: State,
    /// The machine after it ran.
    #[serde(rename = "final")]
    pub final_state: State,
    /// How many cycles MAME charged for it.
    pub cycles: u64,
}

/// The registers and the scratch window, at one instant.
///
/// Field order is the JSON key order, and it is stable on purpose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub a: u8,
    pub b: u8,
    pub x: u16,
    pub y: u16,
    pub u: u16,
    pub s: u16,
    pub dp: u8,
    pub cc: u8,
    pub pc: u16,
    /// The scratch window, [`SCRATCH_LEN`] bytes at [`SCRATCH_BASE`].
    pub scratch: Vec<u8>,
}

/// Where the scratch window lives.
///
/// `DP` is the high byte of this address, so direct-mode operands land in the
/// window; `X`, `Y` and `U` are seeded inside it, so indexed modes do too.
pub const SCRATCH_BASE: u16 = 0x7000;

/// How much of the scratch window the trace can carry.
///
/// The MAME debugger's `tracelog` takes seventeen arguments and seventeen is
/// the whole budget: `totalcycles` and the eight registers `a b x y u s dp cc`
/// spend nine of them, which leaves eight `w@` words. Eight words is sixteen
/// bytes, so the window is `$7000-$700F` and nothing can be added to it
/// without dropping something else.
///
/// This is the **only** memory whose before and after the corpus can see, so
/// every address a case touches has to be inside it. An address read outside
/// holds a value the replay's `FlatBus` does not have and the case fails for
/// no reason; an address written outside is a change MAME made that the corpus
/// cannot record, so a real difference goes undetected. The second is the
/// worse of the two, because it fails silently.
pub const SCRATCH_LEN: usize = 16;

/// The range operand addresses are drawn from: the eight bytes in the middle
/// of the window.
///
/// The four bytes of headroom at each end are what absorb a 16-bit access at
/// the top of the range and a `,--X` at the bottom, and they are *inside* the
/// logged window rather than outside it.
pub const OPERAND_RANGE: core::ops::RangeInclusive<u16> = 0x7004..=0x700B;

/// Writes the corpus as JSON, one line per state.
///
/// `serde_json`'s pretty printer puts every array element on its own line,
/// which turns forty cases into 2652 lines and the full corpus into something
/// over half a million. That is not a diff anyone reads.
///
/// So the layout is spelled out here instead: a case is seven lines, and its
/// `initial` and `final` are one line each. Regenerating a corpus then shows
/// exactly which states changed, one line per state.
///
/// Writing the layout by hand means the writer could drift from the struct —
/// a field added to [`State`] would silently stop being written. The
/// round-trip test below is what stops that: the output is parsed back through
/// `serde` and compared, so a forgotten field fails as a missing one.
#[must_use]
pub fn to_json(cases: &[Case]) -> String {
    let mut out = String::from("[\n");
    for (i, case) in cases.iter().enumerate() {
        let comma = if i + 1 == cases.len() { "" } else { "," };
        let _ = write!(
            out,
            "  {{\n    \"name\": {:?},\n    \"bytes\": [{}],\n    \"initial\": {},\n    \
             \"final\": {},\n    \"cycles\": {}\n  }}{comma}\n",
            case.name,
            numbers(&case.bytes),
            state_to_json(&case.initial),
            state_to_json(&case.final_state),
            case.cycles,
        );
    }
    out.push_str("]\n");
    out
}

/// One state, on one line.
fn state_to_json(state: &State) -> String {
    format!(
        "{{\"a\": {}, \"b\": {}, \"x\": {}, \"y\": {}, \"u\": {}, \"s\": {}, \
         \"dp\": {}, \"cc\": {}, \"pc\": {}, \"scratch\": [{}]}}",
        state.a,
        state.b,
        state.x,
        state.y,
        state.u,
        state.s,
        state.dp,
        state.cc,
        state.pc,
        numbers(&state.scratch),
    )
}

fn numbers(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(name: &str) -> Case {
        let state = |a: u8| State {
            a,
            b: 0x9C,
            x: 0x7004,
            y: 0x700B,
            u: 0x7008,
            s: 0x8054,
            dp: 0x70,
            cc: 0xD9,
            pc: 0x6005,
            scratch: (0..SCRATCH_LEN as u8).collect(),
        };
        Case {
            name: name.to_owned(),
            bytes: vec![0x8B, 0xC9],
            initial: state(0x64),
            final_state: state(0x2D),
            cycles: 2,
        }
    }

    /// The hand-written layout must stay a faithful serialisation. A field
    /// added to `State` and forgotten in the writer fails here as a missing
    /// field rather than as a corpus that quietly stops carrying it.
    #[test]
    fn what_the_writer_produces_parses_back_to_what_it_was_given() {
        let cases = vec![case("ADDA immediate #1"), case("ADDB extended #5")];
        let json = to_json(&cases);
        let parsed: Vec<Case> = serde_json::from_str(&json).expect("valid JSON");
        assert_eq!(parsed, cases);
    }

    /// Seven lines per case, and the two states one line each. This is the
    /// whole point of not using `to_string_pretty`.
    #[test]
    fn a_case_is_seven_lines() {
        let json = to_json(&[case("one")]);
        assert_eq!(json.lines().count(), 2 + 7, "{json}");
    }

    #[test]
    fn an_empty_corpus_is_still_valid_json() {
        let parsed: Vec<Case> = serde_json::from_str(&to_json(&[])).unwrap();
        assert!(parsed.is_empty());
    }
}
