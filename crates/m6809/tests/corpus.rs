//! Replaying the corpus harvested from MAME.
//!
//! `corpus/` holds, for each case, the machine state before an instruction,
//! the state after it, and what MAME charged in cycles. Nothing in it was
//! computed: both states were transcribed from a trace of a real `to770`
//! driver, so this is an implementation other than ours saying what a 6809
//! does. See `crates/to7-dev-tools/README.md` for how it is regenerated.
//!
//! # What agreement here does and does not prove
//!
//! The corpus is an independent oracle **except** where `m6809` already took
//! its behaviour from MAME. The `NMI` latch is the one place that happened,
//! and nothing in the corpus touches it: `NMI` is not an instruction.
//!
//! Two disagreements are ours to keep wherever they come up: `SEX` leaves `V`
//! alone, and `H` survives `SUB`, `CMP` and `NEG`. Both come from hoglet67's
//! logic-analyzer captures, which outrank MAME in `CLAUDE.md`'s source
//! hierarchy.
//!
//! # What is not covered
//!
//! The six interrupt instructions, and only those: `RTI`, `SWI`, `SWI2`,
//! `SWI3`, `CWAI` and `SYNC`. All six belong to the interrupt machinery, and
//! this corpus tests nothing about interrupts: the harness guarantees that no
//! `IRQ` or `FIRQ` is ever raised during a run, and the check that discards a
//! case that landed somewhere unplanned depends on it. `SWI` vectors into the
//! monitor ROM, `CWAI` and `SYNC` wait for a line nothing will ever assert, and
//! `RTI` could only be forced in with a prologue that builds a frame -- while
//! `stack.rs` already checks its mechanics byte by byte and `interrupts.rs`
//! covers all six. It is a decision, not an oversight.
//!
//! Everything else is here, branches and calls included. A control-flow case
//! carries a `path`, `taken` or `not taken`, read from the trace by the
//! harvester; this reader ignores it except to say it in a failure report, so
//! that it stays independent of the writer.
//!
//! # On failure
//!
//! Every case is replayed before anything is reported. The report groups the
//! failures by behaviour first — which instruction, which field — and only
//! then shows individual cases. `assertion failed: left != right` is useless
//! at forty cases and worse at seven thousand.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use m6809::{Bus, Ccr, Cpu, FlatBus};
use serde_json::Value;

/// Where the scratch window sits in the replayed machine.
///
/// The same address the generator used. It is the only memory the corpus
/// records, so it is the only memory this test restores.
const SCRATCH_BASE: u16 = 0x7000;

/// How many individual cases the failure report spells out. The grouped
/// summary above them covers the rest.
const DETAILED: usize = 24;

/// The machine at one instant, as the corpus records it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    a: u8,
    b: u8,
    x: u16,
    y: u16,
    u: u16,
    s: u16,
    dp: u8,
    cc: u8,
    pc: u16,
    scratch: Vec<u8>,
}

/// One harvested instruction.
#[derive(Debug, Clone)]
struct Case {
    name: String,
    bytes: Vec<u8>,
    initial: State,
    final_state: State,
    cycles: u64,
    /// `taken` or `not taken`, for a branch, jump, call or return.
    path: Option<String>,
}

/// A case that came out differently, and how.
struct Failure {
    mnemonic: String,
    /// The fields that differ, as short names a summary can count: `"N"`,
    /// `"cycles"`, `"scratch"`.
    fields: Vec<String>,
    detail: String,
}

/// A behaviour where `m6809` knowingly differs from MAME.
///
/// One entry per behaviour, not per case: the granularity of
/// `corpus/DISAGREEMENTS.md`, and the granularity at which a decision was
/// actually taken.
///
/// # Why not `#[ignore]`
///
/// An exemption has to be narrow enough that a regression still fails. Listing
/// the twenty affected cases by name would pass even if `DAA` broke
/// completely; declaring "`DAA` may differ" would do the same. So an entry
/// names **which cases it covers**, **the single flag that may differ**, and
/// **what our value must be** — and for a case it covers, that flag is checked
/// against the entry's rule while every other field is still checked against
/// MAME.
///
/// A known divergence that changes shape becomes a failure again. That is the
/// whole point, and
/// [`an_exemption_does_not_excuse_anything_but_its_own_flag`] proves the
/// assertion is really that strong.
///
/// The table is about condition-code bits because that is what the one entry
/// needs; a divergence about a register or about memory would have to widen
/// it.
struct KnownDivergence {
    /// The mnemonic whose cases this entry covers.
    mnemonic: &'static str,
    /// The condition-code bit that may differ.
    flag: u8,
    /// Its letter, for messages.
    name: &'static str,
    /// What our value must be, computed from MAME's own recorded final state.
    ///
    /// This is not a copy of the implementation. It states the rule we claim
    /// to follow, out of data MAME and we agree on — the same approach `alu`'s
    /// own tests take, where the expectation is an independent definition
    /// rather than a second copy of the formula.
    ours: fn(&State) -> bool,
}

/// The one behaviour we keep against MAME.
const KNOWN_DIVERGENCES: &[KnownDivergence] = &[
    // `DAA` and V, 20 of 32 cases.
    //
    // The datasheet says V is cleared and MAME follows it. hoglet67's
    // logic-analyzer captures say the silicon computes `C_new XOR
    // bit7(A_new)`, and `CLAUDE.md`'s source hierarchy puts those captures
    // above MAME — this is precisely the case that hierarchy exists for.
    //
    // MAME is not consistent with itself here: it follows the measured silicon
    // for `SEX` leaving V alone and for H surviving `SUB`/`CMP`/`NEG`, both of
    // which this corpus agrees with us on, and the datasheet only for `DAA`.
    //
    // If a real program ever misbehaves in a way that traces back to this,
    // reconsider it first. See `alu::daa` and `corpus/DISAGREEMENTS.md`.
    KnownDivergence {
        mnemonic: "DAA",
        flag: Ccr::V,
        name: "V",
        ours: |after| (after.cc & Ccr::C != 0) != (after.a & 0x80 != 0),
    },
];

/// The entry covering `mnemonic`, if there is one.
fn divergence(mnemonic: &str) -> Option<&'static KnownDivergence> {
    KNOWN_DIVERGENCES.iter().find(|d| d.mnemonic == mnemonic)
}

#[test]
fn the_corpus_replays() {
    let dir = corpus_dir();
    let index = load_index(&dir);
    assert!(!index.is_empty(), "corpus/index.json lists nothing");

    let mut total = 0;
    let mut failures = Vec::new();
    let mut exercised = vec![0usize; KNOWN_DIVERGENCES.len()];
    for (mnemonic, file, expected) in index {
        let path = dir.join(&file);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("the index lists {file} and it cannot be read: {e}"));
        let cases = load(&text);
        assert_eq!(
            cases.len(),
            expected,
            "{file} holds {} cases, the index says {expected}",
            cases.len()
        );
        total += cases.len();
        let exempt = divergence(&mnemonic);
        for case in &cases {
            let outcome = replay(&mnemonic, case, exempt);
            if let Some(failure) = outcome.failure {
                failures.push(failure);
            }
            if outcome.diverged {
                let i = KNOWN_DIVERGENCES
                    .iter()
                    .position(|d| d.mnemonic == mnemonic)
                    .expect("only a covered case can diverge");
                exercised[i] += 1;
            }
        }
    }

    assert!(failures.is_empty(), "{}", report(&failures, total));

    // An exemption nobody uses is an exemption that has outlived its reason:
    // either the corpus stopped covering the behaviour, or `m6809` came round
    // to MAME's answer and the entry should go. Both are worth being told.
    for (entry, count) in KNOWN_DIVERGENCES.iter().zip(&exercised) {
        assert!(
            *count > 0,
            "the exemption for {} {} is never used -- no case differs from MAME any more, \
             so it should be removed rather than left standing",
            entry.mnemonic,
            entry.name
        );
    }
    println!(
        "{total} cases replayed, {} exempted",
        exercised.iter().sum::<usize>()
    );
}

/// Groups the failures by behaviour, then shows a sample of them.
fn report(failures: &[Failure], total: usize) -> String {
    let mut by_behaviour: BTreeMap<(String, String), usize> = BTreeMap::new();
    for failure in failures {
        for field in &failure.fields {
            *by_behaviour
                .entry((failure.mnemonic.clone(), field.clone()))
                .or_default() += 1;
        }
    }

    let mut out = format!(
        "{} of {total} corpus cases disagree with MAME\n\nby behaviour:\n",
        failures.len()
    );
    for ((mnemonic, field), count) in &by_behaviour {
        let _ = writeln!(out, "  {mnemonic:<6} {field:<10} {count:>6}");
    }

    let _ = writeln!(out, "\nfirst {DETAILED}:");
    for failure in failures.iter().take(DETAILED) {
        let _ = writeln!(out, "{}", failure.detail);
    }
    if failures.len() > DETAILED {
        let _ = writeln!(out, "  ... and {} more", failures.len() - DETAILED);
    }
    out
}

/// What one replayed case came to.
struct Outcome {
    failure: Option<Failure>,
    /// Whether an exempted flag genuinely came out differently from MAME.
    diverged: bool,
}

/// Runs one case and reports what differs.
///
/// `exempt`, when present, redirects **one** flag to the entry's own rule.
/// Every other field is still compared against MAME.
fn replay(mnemonic: &str, case: &Case, exempt: Option<&KnownDivergence>) -> Outcome {
    let mut bus = FlatBus::new();
    bus.load(SCRATCH_BASE, &case.initial.scratch);
    bus.load(case.initial.pc, &case.bytes);

    let mut cpu = Cpu::new();
    cpu.a = case.initial.a;
    cpu.b = case.initial.b;
    cpu.x = case.initial.x;
    cpu.y = case.initial.y;
    cpu.u = case.initial.u;
    cpu.s = case.initial.s;
    cpu.dp = case.initial.dp;
    cpu.cc = Ccr(case.initial.cc);
    cpu.pc = case.initial.pc;

    let cycles = match cpu.step(&mut bus) {
        Ok(step) => u64::from(step.cycles),
        Err(trap) => {
            return Outcome {
                failure: Some(Failure {
                    mnemonic: mnemonic.to_owned(),
                    fields: vec!["trap".to_owned()],
                    detail: format!("{}: trapped with {trap:?}", header(case)),
                }),
                diverged: false,
            };
        }
    };

    let expected = &case.final_state;
    let mut fields = Vec::new();
    let mut diff = String::new();
    let mut differ = |field: &str, name: &str, want: String, got: String| {
        if want != got {
            fields.push(field.to_owned());
            let _ = writeln!(diff, "  {name:<8} MAME {want:<14} ours {got}");
        }
    };

    differ("a", "a", byte(expected.a), byte(cpu.a));
    differ("b", "b", byte(expected.b), byte(cpu.b));
    differ("x", "x", word(expected.x), word(cpu.x));
    differ("y", "y", word(expected.y), word(cpu.y));
    differ("u", "u", word(expected.u), word(cpu.u));
    differ("s", "s", word(expected.s), word(cpu.s));
    differ("dp", "dp", byte(expected.dp), byte(cpu.dp));
    differ("pc", "pc", word(expected.pc), word(cpu.pc));
    differ(
        "cycles",
        "cycles",
        case.cycles.to_string(),
        cycles.to_string(),
    );

    let diverged = compare_flags(expected, cpu.cc.bits(), exempt, &mut differ);
    if expected.cc != cpu.cc.bits() {
        let _ = writeln!(
            diff,
            "  {:<8} MAME {:<14} ours {}",
            "cc",
            flags(expected.cc),
            flags(cpu.cc.bits())
        );
    }

    for (i, want) in expected.scratch.iter().enumerate() {
        let addr = SCRATCH_BASE + i as u16;
        let got = bus.read(addr);
        if *want != got {
            fields.push("scratch".to_owned());
            let _ = writeln!(
                diff,
                "  ${addr:04X}    MAME {:<14} ours {}",
                byte(*want),
                byte(got)
            );
        }
    }

    if fields.is_empty() {
        return Outcome {
            failure: None,
            diverged,
        };
    }
    fields.dedup();
    Outcome {
        failure: Some(Failure {
            mnemonic: mnemonic.to_owned(),
            fields,
            detail: format!("{}\n{diff}", header(case)),
        }),
        diverged,
    }
}

/// Compares `CC` bit by bit, and returns whether an exempted flag really came
/// out differently from MAME.
///
/// Bit by bit rather than as a byte, so the summary can say `SEX V` rather than
/// `SEX cc` — the difference between a report and a pile. A wrong flag is the
/// single most likely thing to be looking at here.
fn compare_flags(
    expected: &State,
    ours_cc: u8,
    exempt: Option<&KnownDivergence>,
    differ: &mut impl FnMut(&str, &str, String, String),
) -> bool {
    let mut diverged = false;
    for (mask, name) in FLAGS {
        let ours = ours_cc & mask != 0;
        let mame = expected.cc & mask != 0;
        match exempt {
            // The one flag the entry covers: checked against the rule we claim
            // to follow, not against MAME. Everything else still answers to
            // MAME.
            Some(entry) if entry.flag == mask => {
                diverged = ours != mame;
                let want = (entry.ours)(expected);
                differ(
                    name,
                    name,
                    format!("{} (exempt; MAME says {})", u8::from(want), u8::from(mame)),
                    format!("{} (exempt; MAME says {})", u8::from(ours), u8::from(mame)),
                );
            }
            _ => differ(name, name, byte(expected.cc & mask), byte(ours_cc & mask)),
        }
    }
    diverged
}

const FLAGS: [(u8, &str); 8] = [
    (Ccr::E, "E"),
    (Ccr::F, "F"),
    (Ccr::H, "H"),
    (Ccr::I, "I"),
    (Ccr::N, "N"),
    (Ccr::Z, "Z"),
    (Ccr::V, "V"),
    (Ccr::C, "C"),
];

/// `ADDA direct #3 (<$07)  [9B 07]  at $6039`
fn header(case: &Case) -> String {
    let bytes: Vec<String> = case.bytes.iter().map(|b| format!("{b:02X}")).collect();
    let path = case
        .path
        .as_ref()
        .map_or(String::new(), |p| format!("  ({p})"));
    format!(
        "{}  [{}]  at ${:04X}{path}",
        case.name,
        bytes.join(" "),
        case.initial.pc
    )
}

fn byte(value: u8) -> String {
    format!("${value:02X}")
}

fn word(value: u16) -> String {
    format!("${value:04X}")
}

/// `$D1 EF---Z-C`, because a hex CC says nothing at a glance.
fn flags(cc: u8) -> String {
    let spelled: String = FLAGS
        .iter()
        .map(|(mask, name)| {
            if cc & mask != 0 {
                name.chars().next().unwrap()
            } else {
                '-'
            }
        })
        .collect();
    format!("${cc:02X} {spelled}")
}

fn corpus_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus")
}

/// Reads `index.json`, which is what makes a corpus file that went missing
/// loud rather than invisible.
fn load_index(dir: &Path) -> Vec<(String, String, usize)> {
    let path = dir.join("index.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let Value::Array(entries) = serde_json::from_str(&text).expect("index.json is valid JSON")
    else {
        panic!("index.json is not an array");
    };
    entries
        .iter()
        .map(|e| {
            (
                e["mnemonic"].as_str().expect("mnemonic").to_owned(),
                e["file"].as_str().expect("file").to_owned(),
                e["cases"].as_u64().expect("cases") as usize,
            )
        })
        .collect()
}

/// Reads one corpus file.
///
/// Deliberately not `serde`'s derive: the schema is written out here, in the
/// crate that consumes it, rather than shared with the crate that produces it.
/// A writer and a reader that agree because they are the same code agree about
/// nothing.
fn load(json: &str) -> Vec<Case> {
    let Value::Array(cases) = serde_json::from_str(json).expect("a corpus file is valid JSON")
    else {
        panic!("a corpus file is not an array of cases");
    };
    cases.iter().map(case).collect()
}

fn case(value: &Value) -> Case {
    Case {
        name: value["name"].as_str().expect("name").to_owned(),
        bytes: bytes(&value["bytes"]),
        initial: state(&value["initial"]),
        final_state: state(&value["final"]),
        cycles: value["cycles"].as_u64().expect("cycles"),
        path: value["path"].as_str().map(str::to_owned),
    }
}

fn state(value: &Value) -> State {
    let number = |key: &str| value[key].as_u64().unwrap_or_else(|| panic!("no `{key}`"));
    State {
        a: number("a") as u8,
        b: number("b") as u8,
        x: number("x") as u16,
        y: number("y") as u16,
        u: number("u") as u16,
        s: number("s") as u16,
        dp: number("dp") as u8,
        cc: number("cc") as u8,
        pc: number("pc") as u16,
        scratch: bytes(&value["scratch"]),
    }
}

fn bytes(value: &Value) -> Vec<u8> {
    value
        .as_array()
        .expect("an array of bytes")
        .iter()
        .map(|b| b.as_u64().expect("a byte") as u8)
        .collect()
}

/// An exemption must not become a blanket pass.
///
/// This is the test that earns `KNOWN_DIVERGENCES` its place over `#[ignore]`,
/// so it checks the assertion is really as strong as the table claims: take a
/// case the `DAA` entry covers, break one thing at a time, and require each
/// break to be caught.
#[test]
fn an_exemption_does_not_excuse_anything_but_its_own_flag() {
    let entry = divergence("DAA").expect("the DAA entry");
    let cases =
        load(&std::fs::read_to_string(corpus_dir().join("transfers/daa.json")).expect("daa.json"));
    // A case where our V really does differ from MAME's, so the exemption is
    // actually in play rather than dormant.
    let case = cases
        .iter()
        .find(|c| replay("DAA", c, Some(entry)).diverged)
        .expect("some DAA case must exercise the exemption")
        .clone();

    assert!(
        replay("DAA", &case, Some(entry)).failure.is_none(),
        "the unmutated case must pass, or this test proves nothing"
    );

    let broken = |mutate: fn(&mut Case)| {
        let mut case = case.clone();
        mutate(&mut case);
        replay("DAA", &case, Some(entry)).failure.is_some()
    };

    assert!(
        broken(|c| c.final_state.a ^= 0x01),
        "a wrong A slipped through"
    );
    assert!(
        broken(|c| c.cycles += 1),
        "a wrong cycle count slipped through"
    );
    assert!(
        broken(|c| c.final_state.cc ^= Ccr::C),
        "a wrong C slipped through"
    );
    assert!(
        broken(|c| c.final_state.cc ^= Ccr::Z),
        "a wrong Z slipped through"
    );
    assert!(
        broken(|c| c.final_state.pc ^= 0x0002),
        "a wrong PC slipped through"
    );
    assert!(
        broken(|c| c.final_state.scratch[0] ^= 0xFF),
        "a wrong byte slipped through"
    );

    // And the exempted flag itself is asserted, not skipped: an entry whose
    // rule is wrong must fail, or the exemption would be a hole rather than a
    // redirection.
    let wrong = KnownDivergence {
        mnemonic: "DAA",
        flag: Ccr::V,
        name: "V",
        ours: |_| true,
    };
    let always_set = cases
        .iter()
        .filter(|c| replay("DAA", c, Some(&wrong)).failure.is_some())
        .count();
    assert!(
        always_set > 0,
        "a rule claiming V is always set must fail somewhere, or the exempted \
         flag is not being checked at all"
    );
}
