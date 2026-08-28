//! Reading MAME's trace lines.
//!
//! Two things in this crate consume MAME traces, and they must read them the
//! same way. The corpus pipeline pairs each line with the next to recover one
//! instruction's before-and-after state; the boot comparator walks a whole
//! trace against one of ours. One parser serves both, because two would drift.
//!
//! # What a trace line is
//!
//! The trace action runs **before** the instruction the line disassembles, so
//! a line carries the state the machine was in *going into* that instruction:
//!
//! ```text
//! 6 A=00 B=60 X=0000 Y=0000 U=0000 S=0000 DP=00 CC=50 S0=FFFF ... SE=FFFF | F98F: TFR    B,DP
//! ```
//!
//! # The scratch words are per-trace, and required when they are expected
//!
//! The corpus logs eight words of a scratch window because a case that writes
//! to memory has to be checked somewhere. The boot trace logs none: comparing
//! a boot is about registers, and a memory error reaches a register quickly
//! enough. So the count is an argument — and a *required* one, not a
//! best-effort read. A corpus trace whose `S4` went missing must stop the run,
//! not quietly produce cases with a shorter window.

use std::fmt;

/// A trace line that does not say what it should.
#[derive(Debug)]
pub struct TraceError {
    pub line_number: usize,
    pub line: String,
    pub reason: String,
}

impl fmt::Display for TraceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "trace line {}: {}\n  {}",
            self.line_number, self.reason, self.line
        )
    }
}

impl std::error::Error for TraceError {}

/// One parsed trace line: the machine as it was before the instruction the
/// line disassembles.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TraceLine {
    /// MAME's cumulative cycle counter.
    pub cycles: u64,
    /// The address of the instruction on this line.
    pub pc: u16,
    pub a: u8,
    pub b: u8,
    pub x: u16,
    pub y: u16,
    pub u: u16,
    pub s: u16,
    pub dp: u8,
    pub cc: u8,
    /// The scratch window, as the eight logged words flattened big-endian.
    pub scratch: Vec<u8>,
    /// MAME's own disassembly, kept only so an error message can quote it.
    ///
    /// Nothing is parsed out of it — the comparison is on numbers. A line
    /// produced by a machine of ours leaves it empty.
    pub disassembly: String,
    /// The last address this line's instruction read, if any.
    ///
    /// Only a machine of ours fills this in. "The last read" is a heuristic
    /// and a good one: an instruction fetches its opcode and its operand
    /// first and reads its datum last, so for everything that loads or
    /// compares, this is where the value that differs came from.
    pub read: Option<u16>,
    /// A peripheral address this line's instruction touched, if any.
    ///
    /// Only a machine of ours fills this in, from [`crate::run::Watched`]: a
    /// MAME trace line records registers and says nothing about the bus. It
    /// buys the divergence report one line — *the monitor read `$E7C3`* — and
    /// nothing compares it.
    pub peripheral: Option<u16>,
}

/// Parses one trace line, or `None` if it is not one.
///
/// # Errors
///
/// If the line looks like a trace line — it carries the ` | ` the action
/// prints — and then does not parse. Skipping those quietly is how a corpus
/// silently loses half its cases.
pub fn parse_line(
    line_number: usize,
    line: &str,
    scratch_words: usize,
) -> Result<Option<TraceLine>, TraceError> {
    let Some((fields, tail)) = line.split_once(" | ") else {
        return Ok(None);
    };

    let fail = |reason: &str| TraceError {
        line_number,
        line: line.to_owned(),
        reason: reason.to_owned(),
    };

    let mut words = fields.split_whitespace();
    let cycles: u64 = words
        .next()
        .ok_or_else(|| fail("no totalcycles"))?
        .parse()
        .map_err(|_| fail("totalcycles is not a number"))?;

    let mut named = std::collections::HashMap::new();
    for word in words {
        let (key, value) = word
            .split_once('=')
            .ok_or_else(|| fail(&format!("`{word}` is not `KEY=VALUE`")))?;
        let value = u32::from_str_radix(value, 16)
            .map_err(|_| fail(&format!("`{word}` has a non-hex value")))?;
        named.insert(key.to_owned(), value);
    }

    let get = |key: &str| {
        named
            .get(key)
            .copied()
            .ok_or_else(|| fail(&format!("no `{key}` field")))
    };

    let mut scratch = Vec::with_capacity(scratch_words * 2);
    for offset in (0..scratch_words * 2).step_by(2) {
        let word = get(&format!("S{offset:X}"))? as u16;
        scratch.extend_from_slice(&word.to_be_bytes());
    }

    let (pc, disassembly) = tail
        .split_once(':')
        .ok_or_else(|| fail("no `PC:` after the separator"))?;
    let pc = u16::from_str_radix(pc.trim(), 16).map_err(|_| fail("PC is not hex"))?;

    Ok(Some(TraceLine {
        cycles,
        pc,
        a: get("A")? as u8,
        b: get("B")? as u8,
        x: get("X")? as u16,
        y: get("Y")? as u16,
        u: get("U")? as u16,
        s: get("S")? as u16,
        dp: get("DP")? as u8,
        cc: get("CC")? as u8,
        scratch,
        disassembly: disassembly.trim().to_owned(),
        read: None,
        peripheral: None,
    }))
}

/// Parses a whole trace.
///
/// # Errors
///
/// If any line that looks like a trace line does not parse.
pub fn parse(trace: &str, scratch_words: usize) -> Result<Vec<TraceLine>, TraceError> {
    let mut lines = Vec::new();
    for (n, line) in trace.lines().enumerate() {
        if let Some(parsed) = parse_line(n + 1, line, scratch_words)? {
            lines.push(parsed);
        }
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A corpus trace line: eight scratch words between the registers and the
    /// separator.
    const LINE: &str = "6 A=00 B=60 X=0000 Y=0000 U=0000 S=0000 DP=00 CC=50 \
                        S0=FFFF S2=FFFF S4=FFFF S6=FFFF S8=FFFF SA=FFFF SC=FFFF SE=FFFF \
                        | F98F: TFR    B,DP";

    /// A boot trace line: the same fields with the scratch window dropped.
    const BOOT_LINE: &str = "6 A=00 B=60 X=0000 Y=0000 U=0000 S=0000 DP=00 CC=50 \
                             | F98F: TFR    B,DP";

    #[test]
    fn a_real_trace_line_parses_field_by_field() {
        let line = parse_line(1, LINE, 8).unwrap().unwrap();
        assert_eq!(line.cycles, 6);
        assert_eq!(line.pc, 0xF98F);
        assert_eq!(line.a, 0x00);
        assert_eq!(line.b, 0x60);
        assert_eq!(line.cc, 0x50);
        assert_eq!(line.scratch, vec![0xFF; 16]);
        assert_eq!(line.disassembly, "TFR    B,DP");
    }

    #[test]
    fn a_line_without_the_separator_is_not_a_trace_line() {
        assert!(parse_line(1, "some MAME banner", 8).unwrap().is_none());
    }

    /// A line that looks like a trace line and does not parse must stop the
    /// run, not vanish from it.
    #[test]
    fn a_mangled_trace_line_is_an_error_not_a_skip() {
        let mangled = LINE.replace("CC=50", "CC=zz");
        assert!(parse_line(1, &mangled, 8).is_err());
    }

    #[test]
    fn the_scratch_window_is_read_big_endian() {
        let line = LINE
            .replace("S0=FFFF", "S0=1234")
            .replace("S2=FFFF", "S2=5678");
        let parsed = parse_line(1, &line, 8).unwrap().unwrap();
        assert_eq!(&parsed.scratch[0..4], &[0x12, 0x34, 0x56, 0x78]);
    }

    /// The boot trace's own shape: the same eight registers, no scratch.
    #[test]
    fn a_trace_line_without_a_scratch_window_parses_when_none_is_expected() {
        let line = parse_line(1, BOOT_LINE, 0).unwrap().unwrap();
        assert_eq!(line.pc, 0xF98F);
        assert_eq!(line.b, 0x60);
        assert!(line.scratch.is_empty());
    }

    /// The other direction is what matters: a corpus trace that lost its
    /// scratch window must stop the run rather than produce cases whose memory
    /// nobody checked.
    #[test]
    fn a_missing_scratch_word_is_an_error_when_one_is_expected() {
        let error = parse_line(1, BOOT_LINE, 8).unwrap_err();
        assert!(error.reason.contains("S0"), "{}", error.reason);
    }
}
