//! The corpus schema, shared by the harvester that writes it and the replay
//! test that reads it.
//!
//! The JSON is pretty-printed and committed. That is deliberate: a corpus is
//! only trustworthy if a regeneration produces a diff a human can read, and a
//! compressed or single-line file produces one nobody will look at.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::catalog::Group;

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
    /// For a branch, jump, call or return: which way it went. **Read from the
    /// trace, never from the generator** -- the generator decides where an
    /// instruction could go, the trace says where it did.
    ///
    /// Absent from every other case, and left out of the JSON then, so the
    /// files of the first sweep are what they always were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<Route>,
}

/// Which way a control-flow instruction went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Route {
    /// `PC` went somewhere other than the next instruction. Always the case for
    /// `BRA`, a jump, a call and a return.
    #[serde(rename = "taken")]
    Taken,
    /// `PC` went on to the next instruction.
    #[serde(rename = "not taken")]
    NotTaken,
}

impl Route {
    /// How the JSON spells it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Taken => "taken",
            Self::NotTaken => "not taken",
        }
    }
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
/// window; the index registers are seeded inside it, so indexed modes do too.
/// See [`crate::layout`] for the rest of the memory map.
pub const SCRATCH_BASE: u16 = *crate::layout::SCRATCH.start();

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
pub const SCRATCH_LEN: usize = crate::layout::scratch_len();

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
        let path = case.path.map_or_else(String::new, |p| {
            format!(",\n    \"path\": \"{}\"", p.as_str())
        });
        let _ = write!(
            out,
            "  {{\n    \"name\": {:?},\n    \"bytes\": [{}],\n    \"initial\": {},\n    \
             \"final\": {},\n    \"cycles\": {}{path}\n  }}{comma}\n",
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
            path: None,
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

    /// A control case carries the way it went, on a line of its own, and the
    /// writer must hand it back as it was given.
    #[test]
    fn the_path_survives_the_round_trip_and_only_control_cases_have_one() {
        let mut taken = case("BEQ relative #1");
        taken.path = Some(Route::Taken);
        let mut fell = case("BEQ relative #2");
        fell.path = Some(Route::NotTaken);
        let cases = vec![taken, fell, case("ADDA immediate #1")];
        let json = to_json(&cases);
        assert!(json.contains("\"path\": \"taken\""));
        assert!(json.contains("\"path\": \"not taken\""));
        assert_eq!(json.matches("\"path\"").count(), 2);
        let parsed: Vec<Case> = serde_json::from_str(&json).expect("valid JSON");
        assert_eq!(parsed, cases);
        assert_eq!(json.lines().count(), 2 + 8 + 8 + 7);
    }

    /// Seven lines per case, and the two states one line each. This is the
    /// whole point of not using `to_string_pretty`.
    #[test]
    fn a_case_is_seven_lines() {
        let json = to_json(&[case("one")]);
        assert_eq!(json.lines().count(), 2 + 7, "{json}");
    }

    /// `corpus/` holds `DISAGREEMENTS.md` alongside the generated tree, and
    /// an earlier version of `write_tree` cleared the whole directory — so a
    /// harvest destroyed the hand-written record of what the corpus had found.
    #[test]
    fn a_harvest_rebuilds_its_own_tree_and_leaves_everything_else_alone() {
        let dir = std::env::temp_dir().join(format!("to7-corpus-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("arithmetic")).unwrap();
        std::fs::write(dir.join("DISAGREEMENTS.md"), "the record").unwrap();
        std::fs::write(dir.join("arithmetic/stale.json"), "[]").unwrap();

        let filed = Filed {
            group: "arithmetic".to_owned(),
            mnemonic: "ADDA".to_owned(),
            case: case("ADDA immediate #1"),
        };
        write_tree(&dir, &[filed]).unwrap();

        assert_eq!(
            std::fs::read_to_string(dir.join("DISAGREEMENTS.md")).unwrap(),
            "the record",
            "the harvest destroyed a file it does not own"
        );
        assert!(
            !dir.join("arithmetic/stale.json").exists(),
            "a mnemonic that stopped being generated kept its file"
        );
        assert!(dir.join("arithmetic/adda.json").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_empty_corpus_is_still_valid_json() {
        let parsed: Vec<Case> = serde_json::from_str(&to_json(&[])).unwrap();
        assert!(parsed.is_empty());
    }
}

/// One case, and where in the corpus tree it belongs.
///
/// The group and the mnemonic are the directory and the file name, so neither
/// appears inside the JSON: a case in `corpus/arithmetic/adda.json` does not
/// need a field saying it is an `ADDA` in the arithmetic group.
#[derive(Debug, Clone)]
pub struct Filed {
    pub group: String,
    pub mnemonic: String,
    pub case: Case,
}

/// One line of `corpus/index.json`.
///
/// The index exists because the replay test walks a tree rather than naming
/// files. Without it a corpus file that went missing would simply stop being
/// replayed, and the coverage would shrink in silence — which is the failure
/// mode this whole pipeline is built to avoid. The test reads the index first
/// and fails on any file it names that is absent or the wrong size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexEntry {
    pub group: String,
    pub mnemonic: String,
    /// Relative to the corpus directory, `"arithmetic/adda.json"`.
    pub file: String,
    pub cases: usize,
}

/// Writes the corpus as `<group>/<mnemonic>.json`, plus the index.
///
/// Returns how many case files were written.
///
/// The tree is rebuilt from scratch: a mnemonic that stops being generated
/// must stop having a file, or the next run replays a corpus half of which
/// nothing produced any more.
///
/// **Only what this function owns is removed** — the group directories and
/// the index. `corpus/` also holds `DISAGREEMENTS.md`, which is written by
/// hand and is the record of what the corpus found; an earlier version
/// cleared the whole directory and destroyed it on the next harvest.
///
/// # Errors
///
/// If the directory cannot be written.
pub fn write_tree(dir: &Path, cases: &[Filed]) -> std::io::Result<usize> {
    let mut by_file: BTreeMap<(String, String), Vec<Case>> = BTreeMap::new();
    for filed in cases {
        by_file
            .entry((filed.group.clone(), filed.mnemonic.clone()))
            .or_default()
            .push(filed.case.clone());
    }

    for group in Group::ALL {
        let path = dir.join(group.dir());
        if path.exists() {
            std::fs::remove_dir_all(&path)?;
        }
    }

    let mut index = Vec::new();
    for ((group, mnemonic), mut cases) in by_file {
        cases.sort_by_key(|c| c.initial.pc);
        let file = format!("{group}/{}.json", mnemonic.to_lowercase());
        std::fs::create_dir_all(dir.join(&group))?;
        std::fs::write(dir.join(&file), to_json(&cases))?;
        index.push(IndexEntry {
            group,
            mnemonic,
            file,
            cases: cases.len(),
        });
    }

    let json = serde_json::to_string_pretty(&index).expect("the index is plain data");
    std::fs::write(dir.join("index.json"), format!("{json}\n"))?;
    Ok(index.len())
}
