//! BASIC 1.0 programs as they are stored: tokenised, and back to text.
//!
//! A program saved to tape with `SAVE"NAME"` is the program exactly as
//! BASIC holds it in memory, behind a three-byte header. This module goes
//! both ways: [`listing`] gives back the text `LIST` would print, by the
//! rules of BASIC 1.0's line decoder at `$2941`; [`tokenise`] stores a
//! program's text the way typing it would, by the rules of the input loop at
//! `$0403` and the tokeniser at `$29A7`. `docs/cassette.md` describes both.
//!
//! # What a stored line is
//!
//! ```text
//! <link: 2 bytes> <line number: 2 bytes> <text, tokenised> $00
//! ```
//!
//! and a program ends where a link would be `$0000`. The link is the
//! absolute address of the next line in memory. It is not followed here: the
//! lines of a saved program are consecutive, so they are read one after
//! another, and a listing does not depend on where the program was loaded.
//!
//! # What the text is
//!
//! * A byte below `$80` is the character itself.
//! * A byte from `$80` to `$FE` is a statement or an operator, from
//!   [`STATEMENTS`]; `$FF` and a second byte is a function, from
//!   [`FUNCTIONS`]. A token past the end of its table prints as `!`, as
//!   BASIC does.
//! * `ELSE` and `'` are stored with a colon in front of them, and the colon
//!   is not shown.
//!
//! Keywords come out exactly as the tables spell them, with no space added:
//! the spaces in a listing are the ones that were typed.
//!
//! # What is refused
//!
//! Only a tokenised BASIC program is read. A protected program — header
//! `$FE`, written by `SAVE"NAME",P` — is scrambled and refused, and so is a
//! program saved as ASCII text, whose layout is not established. Both are
//! [`BasicError`]s with the reason in them.
//!
//! # Storing a program from its text
//!
//! [`tokenise`] treats each line of the text as if it were typed at the
//! prompt: the line number, one space after it dropped, the rest tokenised.
//! Lines go in line-number order whatever order they come in, a number that
//! comes back replaces its line, and a number alone deletes it. The links
//! are laid out for [`PROGRAM_START`], where `LOAD` puts a program.
//!
//! The tokeniser follows `$29A7` step by step, which includes one rule other
//! BASICs do not have: **a letter that does not start a keyword starts a
//! name**, and the letters and digits of a name are not searched for
//! keywords. `AFOR` is a variable; `FORMAT` is `FOR` and `MAT`.
//!
//! # Where BASIC's own `LIST` differs
//!
//! `LIST` decodes a line into a 255-character buffer and cuts what does not
//! fit. The listing here keeps the whole line: a file is for keeping the
//! program, not the screen's view of it.

use core::fmt;

use crate::k7::File;

/// Where BASIC 1.0 keeps its program, and where `LOAD` puts one: the start
/// pointer at `$611C` reads this on a machine that has just started BASIC.
pub const PROGRAM_START: u16 = 0x65F5;

/// The file type a start block gives a BASIC program.
pub const BASIC_FILE: u8 = 0x00;

/// The mode a start block gives a program saved tokenised, by
/// `SAVE"NAME"`.
pub const TOKENISED: u8 = 0x00;

/// The header byte in front of a tokenised program.
pub const HEADER: u8 = 0xFF;

/// The header byte in front of a protected program, `SAVE"NAME",P`.
pub const PROTECTED_HEADER: u8 = 0xFE;

/// The byte that makes a token two bytes long: a function follows.
pub const FUNCTION_PREFIX: u8 = 0xFF;

/// `ELSE`, which is stored behind a colon.
const ELSE: u8 = 0x8F;

/// `'`, the short form of `REM`, also stored behind a colon.
const APOSTROPHE: u8 = 0x8D;

/// What an unknown token prints as.
const UNKNOWN: char = '!';

/// `REM`, after which the rest of a line is stored as it is.
const REM: u8 = 0x8C;

/// `DATA`, after which characters are stored as they are up to a colon.
const DATA: u8 = 0x83;

/// `PRINT`, which `?` stands for.
const PRINT: u8 = 0xAB;

/// The largest line number BASIC accepts: its line number reader refuses a
/// digit that would take the number past it.
pub const MAX_LINE_NUMBER: u16 = 63_999;

/// Statements and operators, in the order of BASIC 1.0's first keyword
/// table: the token of each is `$80` plus its index.
///
/// Transcribed from the table at offset `$0092` of the cartridge — 86
/// entries, as its descriptor at `$38A9` says — and checked against it by a
/// test whenever `roms/basic.m7` is present.
pub const STATEMENTS: [&str; 86] = [
    "END", "FOR", "NEXT", "DATA", "DIM", "READ", "LET", "GO", "RUN", "IF", "RESTORE", "RETURN",
    "REM", "'", "STOP", "ELSE", "TRON", "TROFF", "DEFSTR", "DEFINT", "DEFSNG", "DEFDBL", "ON",
    "WAIT", "ERROR", "RESUME", "AUTO", "DELETE", "LOCATE", "CLS", "CONSOLE", "PSET", "MOTOR",
    "SKIPF", "EXEC", "BEEP", "COLOR", "LINE", "BOX", "UNMASK", "ATTRB", "DEF", "POKE", "PRINT",
    "CONT", "LIST", "CLEAR", "WHILE", "WEND", "NEW", "SAVE", "LOAD", "MERGE", "OPEN", "CLOSE",
    "INPEN", "PEN", "PLAY", "TAB(", "TO", "SUB", "FN", "SPC(", "USING", "USR", "ERL", "ERR", "OFF",
    "THEN", "NOT", "STEP", "+", "-", "*", "/", "^", "AND", "OR", "XOR", "EQV", "IMP", "MOD", "@",
    ">", "=", "<",
];

/// Functions, in the order of BASIC 1.0's second keyword table: the token of
/// each is `$FF` followed by `$80` plus its index.
///
/// Transcribed from the table at offset `$01CF` of the cartridge — 39
/// entries — and checked the same way.
pub const FUNCTIONS: [&str; 39] = [
    "SGN", "INT", "ABS", "FRE", "SQR", "LOG", "EXP", "COS", "SIN", "TAN", "PEEK", "LEN", "STR$",
    "VAL", "ASC", "CHR$", "EOF", "CINT", "CSNG", "CDBL", "FIX", "HEX$", "OCT$", "STICK", "STRIG",
    "GR$", "LEFT$", "RIGHT$", "MID$", "INSTR", "VARPTR", "RND", "INKEY$", "INPUT", "CSRLIN",
    "POINT", "SCREEN", "POS", "PTRIG",
];

/// Why a file could not be listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BasicError {
    /// The start block does not describe a BASIC program.
    NotBasic { file_type: u8 },
    /// A BASIC program, but not saved tokenised — `SAVE"NAME",A` writes
    /// text, whose layout is not established here.
    NotTokenised { mode: u8 },
    /// `SAVE"NAME",P`: scrambled, and not unscrambled here.
    Protected,
    /// A header byte that is neither [`HEADER`] nor [`PROTECTED_HEADER`].
    UnknownHeader { found: u8 },
    /// The file is shorter than its three-byte header.
    NoHeader,
    /// The program stops in the middle of a line, or before the zero link
    /// that ends it. `line` is the last line number read, if any.
    Truncated { line: Option<u16> },
}

impl fmt::Display for BasicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotBasic { file_type } => {
                write!(f, "file type ${file_type:02X} is not a BASIC program")
            }
            Self::NotTokenised { mode } => write!(
                f,
                "mode ${mode:02X}: not a tokenised program (saved as text?), which is not supported"
            ),
            Self::Protected => write!(
                f,
                "a protected program (SAVE\"NAME\",P), which is not supported"
            ),
            Self::UnknownHeader { found } => write!(
                f,
                "header byte ${found:02X}, expected ${HEADER:02X} (or ${PROTECTED_HEADER:02X}, protected)"
            ),
            Self::NoHeader => write!(f, "shorter than the three-byte header"),
            Self::Truncated { line: None } => write!(f, "the program stops before its first line"),
            Self::Truncated { line: Some(n) } => {
                write!(f, "the program stops in or after line {n}")
            }
        }
    }
}

impl std::error::Error for BasicError {}

/// The tokenised program a file carries, and the length its header gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stored<'a> {
    /// Everything after the header: `LOAD` reads to the end of the file.
    pub program: &'a [u8],
    /// The length the header gives. `LOAD` uses it only to check that the
    /// program fits in memory, and files are known where it is wrong; a
    /// difference from `program.len()` is worth a warning, not a refusal.
    pub declared_length: usize,
}

impl Stored<'_> {
    /// Whether the header's length is the length of the program.
    #[must_use]
    pub fn length_agrees(&self) -> bool {
        self.declared_length == self.program.len()
    }
}

/// The tokenised program a file carries: the file checked to be a BASIC
/// program saved tokenised, its header checked, and the header removed.
///
/// # Errors
///
/// [`BasicError`]: not a BASIC program, not tokenised, protected, or no
/// header.
pub fn program(file: &File) -> Result<Stored<'_>, BasicError> {
    if file.program.file_type != BASIC_FILE {
        return Err(BasicError::NotBasic {
            file_type: file.program.file_type,
        });
    }
    if file.program.mode != TOKENISED {
        return Err(BasicError::NotTokenised {
            mode: file.program.mode,
        });
    }
    let [header, high, low, rest @ ..] = file.data.as_slice() else {
        return Err(BasicError::NoHeader);
    };
    match *header {
        HEADER => {}
        PROTECTED_HEADER => return Err(BasicError::Protected),
        found => return Err(BasicError::UnknownHeader { found }),
    }
    Ok(Stored {
        program: rest,
        declared_length: usize::from(u16::from_be_bytes([*high, *low])),
    })
}

/// The text of a tokenised program: one line per stored line, its number, a
/// space and its text, each ending in a newline.
///
/// # Errors
///
/// [`BasicError::Truncated`] if the program stops in the middle of a line or
/// before the zero link that ends it.
pub fn detokenise(program: &[u8]) -> Result<String, BasicError> {
    let mut listing = String::new();
    let mut at = 0;
    let mut last = None;
    loop {
        let truncated = BasicError::Truncated { line: last };
        let link = program.get(at..at + 2).ok_or(truncated.clone())?;
        if link == [0, 0] {
            return Ok(listing);
        }
        let number = program.get(at + 2..at + 4).ok_or(truncated.clone())?;
        let number = u16::from_be_bytes([number[0], number[1]]);
        last = Some(number);
        let end = program[at + 4..]
            .iter()
            .position(|&b| b == 0)
            .map(|i| at + 4 + i)
            .ok_or(BasicError::Truncated { line: last })?;

        listing.push_str(&number.to_string());
        listing.push(' ');
        text(&program[at + 4..end], &mut listing)
            .map_err(|()| BasicError::Truncated { line: last })?;
        listing.push('\n');
        at = end + 1;
    }
}

/// Decodes one line's text, the bytes between its number and its `$00`.
///
/// `Err` if a function prefix is the last byte, with no function after it.
fn text(line: &[u8], out: &mut String) -> Result<(), ()> {
    let mut i = 0;
    while i < line.len() {
        let byte = line[i];
        i += 1;
        match byte {
            // The colon BASIC puts in front of ELSE and ' is not part of
            // what was typed.
            b':' if matches!(line.get(i), Some(&ELSE | &APOSTROPHE)) => {}
            FUNCTION_PREFIX => {
                let &token = line.get(i).ok_or(())?;
                i += 1;
                keyword(&FUNCTIONS, token, out);
            }
            0x80.. => keyword(&STATEMENTS, byte, out),
            _ => out.push(char::from(byte)),
        }
    }
    Ok(())
}

/// The keyword `token` stands for in `table`, or `!` past its end.
fn keyword(table: &[&str], token: u8, out: &mut String) {
    match table.get(usize::from(token & 0x7F)) {
        Some(word) => out.push_str(word),
        None => out.push(UNKNOWN),
    }
}

/// The `.k7` that `SAVE"NAME"` writes for a tokenised program: a start
/// block naming it, its data blocks, and an end block, each behind
/// [`SAVE_FILLER`](crate::k7::SAVE_FILLER) bytes of `$FF`.
///
/// `name` goes into the start block's eight-character field, cut to it if
/// it is longer; the extension is `BAS`. `program` is a stored program, as
/// [`tokenise`] makes one.
///
/// # Panics
///
/// If the program is 64 KB or more, which its header cannot describe;
/// [`tokenise`] never makes one.
#[must_use]
pub fn save(name: &str, program: &[u8]) -> Vec<u8> {
    use crate::k7::{self, Kind};

    let mut blocks = vec![(
        Kind::Start,
        k7::start_block_data(name, "BAS", BASIC_FILE, TOKENISED),
    )];
    blocks.extend(
        k7::basic_program_blocks(program)
            .into_iter()
            .map(|data| (Kind::Data, data)),
    );
    blocks.push((Kind::End, Vec::new()));

    let mut image = Vec::new();
    for (kind, data) in blocks {
        image.extend([k7::FILLER; k7::SAVE_FILLER]);
        image.extend(k7::block_bytes(kind, &data));
    }
    image
}

/// The text of the BASIC program a file carries.
///
/// # Errors
///
/// Whatever [`program`] or [`detokenise`] finds wrong with it.
pub fn listing(file: &File) -> Result<String, BasicError> {
    detokenise(program(file)?.program)
}

/// Why a program's text could not be stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceError {
    /// The line of the text, counting from 1.
    pub line: usize,
    pub kind: SourceErrorKind,
}

/// What was wrong with a line of a program's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceErrorKind {
    /// A line that is not blank and does not start with a line number. At
    /// the prompt it would be a command, and a program has none.
    NoLineNumber,
    /// A line number above [`MAX_LINE_NUMBER`].
    LineNumberTooLarge,
    /// A character the machine's keyboard cannot produce: anything outside
    /// printable ASCII and the tab.
    UnsupportedCharacter(char),
    /// The stored program would not fit the 16-bit length its header has.
    ProgramTooLong { bytes: usize },
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: ", self.line)?;
        match &self.kind {
            SourceErrorKind::NoLineNumber => write!(f, "no line number"),
            SourceErrorKind::LineNumberTooLarge => {
                write!(f, "line number above {MAX_LINE_NUMBER}")
            }
            SourceErrorKind::UnsupportedCharacter(c) => {
                write!(f, "{c:?} cannot be typed on the machine")
            }
            SourceErrorKind::ProgramTooLong { bytes } => {
                write!(f, "the program is {bytes} bytes, more than 65 535")
            }
        }
    }
}

impl std::error::Error for SourceError {}

/// A program's text, stored the way typing it at BASIC's prompt would store
/// it, laid out at [`PROGRAM_START`].
///
/// Blank lines are ignored. See the module documentation for what happens to
/// the others.
///
/// # Errors
///
/// [`SourceError`], naming the line: no line number, a number too large, a
/// character the keyboard cannot type, or a program too long to save.
pub fn tokenise(source: &str) -> Result<Vec<u8>, SourceError> {
    let mut lines = std::collections::BTreeMap::new();
    for (index, raw) in source.lines().enumerate() {
        let line = index + 1;
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if raw.trim().is_empty() {
            continue;
        }
        if let Some(c) = raw
            .chars()
            .find(|&c| c != '\t' && !(' '..='~').contains(&c))
        {
            return Err(SourceError {
                line,
                kind: SourceErrorKind::UnsupportedCharacter(c),
            });
        }
        let (number, text) =
            split_line_number(raw.as_bytes()).map_err(|kind| SourceError { line, kind })?;
        let stored = tokenise_line(text);
        if stored.is_empty() {
            lines.remove(&number);
        } else {
            lines.insert(number, stored);
        }
    }

    let mut program = Vec::new();
    for (number, text) in &lines {
        let next = usize::from(PROGRAM_START) + program.len() + 2 + 2 + text.len() + 1;
        program.extend((next as u16).to_be_bytes());
        program.extend(number.to_be_bytes());
        program.extend(text);
        program.push(0);
    }
    program.extend([0, 0]);
    if u16::try_from(program.len()).is_err() {
        return Err(SourceError {
            line: source.lines().count(),
            kind: SourceErrorKind::ProgramTooLong {
                bytes: program.len(),
            },
        });
    }
    Ok(program)
}

/// A line's number, and the text that follows it once one space has been
/// dropped.
///
/// The number is read the way BASIC reads it: spaces before it are skipped,
/// and so are spaces between its digits, because the character fetcher that
/// feeds the number reader skips spaces. Then exactly one space after the
/// last digit is dropped, if there is one (`$0444`).
fn split_line_number(line: &[u8]) -> Result<(u16, &[u8]), SourceErrorKind> {
    let mut i = 0;
    while line.get(i) == Some(&b' ') {
        i += 1;
    }
    if !line.get(i).is_some_and(u8::is_ascii_digit) {
        return Err(SourceErrorKind::NoLineNumber);
    }
    let mut number: u32 = 0;
    let mut last_digit = i;
    while let Some(&c) = line.get(i) {
        if c.is_ascii_digit() {
            number = number * 10 + u32::from(c - b'0');
            if number > u32::from(MAX_LINE_NUMBER) {
                return Err(SourceErrorKind::LineNumberTooLarge);
            }
            last_digit = i;
        } else if c != b' ' {
            break;
        }
        i += 1;
    }
    let mut rest = &line[last_digit + 1..];
    if rest.first() == Some(&b' ') {
        rest = &rest[1..];
    }
    Ok((number as u16, rest))
}

/// One line's text, tokenised: the routine at `$29A7`, transcribed.
///
/// The text is what follows the line number and its dropped space; the
/// result is what BASIC stores between the line number and the line's `$00`.
#[must_use]
pub fn tokenise_line(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut in_name = false;
    let mut in_data = false;
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        i += 1;

        // The letters and digits of a name are stored without looking for
        // keywords; anything else ends the name.
        if in_name {
            let upper = c.to_ascii_uppercase();
            if upper.is_ascii_uppercase() {
                out.push(upper);
                continue;
            }
            if c.is_ascii_digit() {
                out.push(c);
                continue;
            }
            in_name = false;
        }
        if c == b' ' {
            out.push(c);
            continue;
        }
        if c == b'"' {
            out.push(c);
            while i < text.len() {
                let d = text[i];
                i += 1;
                out.push(d);
                if d == b'"' {
                    break;
                }
            }
            continue;
        }
        if in_data || (b'0'..b'<').contains(&c) {
            out.push(c);
            if c == b':' {
                in_data = false;
            }
            continue;
        }
        if c == b'?' {
            out.push(PRINT);
            continue;
        }
        if c == b'\'' {
            out.extend([b':', APOSTROPHE]);
            out.extend_from_slice(&text[i..]);
            break;
        }

        if let Some((index, length)) = first_keyword(&STATEMENTS, &text[i - 1..]) {
            let token = 0x80 + index as u8;
            if token == ELSE {
                out.push(b':');
            }
            out.push(token);
            i += length - 1;
            if token == REM {
                out.extend_from_slice(&text[i..]);
                break;
            }
            if token == DATA {
                in_data = true;
            }
            continue;
        }
        if let Some((index, length)) = first_keyword(&FUNCTIONS, &text[i - 1..]) {
            out.extend([FUNCTION_PREFIX, 0x80 + index as u8]);
            i += length - 1;
            continue;
        }

        // No keyword: the character itself, and a letter starts a name.
        let upper = c.to_ascii_uppercase();
        if upper.is_ascii_uppercase() {
            out.push(upper);
            in_name = true;
        } else {
            out.push(c);
        }
    }
    out
}

/// The first keyword in `table`, in table order, that `text` starts with —
/// letters compared in upper case — as its index and its length.
fn first_keyword(table: &[&str], text: &[u8]) -> Option<(usize, usize)> {
    table.iter().enumerate().find_map(|(index, word)| {
        let word = word.as_bytes();
        let matches = text.len() >= word.len()
            && text
                .iter()
                .zip(word)
                .all(|(&t, &w)| t.to_ascii_uppercase() == w);
        matches.then_some((index, word.len()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::k7::Program;

    /// The token a statement keyword is stored as.
    fn statement(word: &str) -> u8 {
        0x80 + STATEMENTS
            .iter()
            .position(|w| *w == word)
            .expect("a statement") as u8
    }

    /// The second byte of a function keyword's token.
    fn function(word: &str) -> u8 {
        0x80 + FUNCTIONS
            .iter()
            .position(|w| *w == word)
            .expect("a function") as u8
    }

    /// A stored program out of lines of already-tokenised text. The links
    /// are real — laid out at [`PROGRAM_START`] — though nothing here reads
    /// them.
    fn stored(lines: &[(u16, &[u8])]) -> Vec<u8> {
        let mut program = Vec::new();
        for (number, text) in lines {
            let next = PROGRAM_START as usize + program.len() + 4 + text.len() + 1;
            program.extend((next as u16).to_be_bytes());
            program.extend(number.to_be_bytes());
            program.extend(*text);
            program.push(0);
        }
        program.extend([0, 0]);
        program
    }

    /// Every code the two recordings of `SAVE` carry is where the tables put
    /// it. Twenty-four of them, and the rest follow from the order.
    #[test]
    fn the_codes_seen_on_tape_are_where_the_tables_put_them() {
        let seen: [(&str, u8); 20] = [
            ("END", 0x80),
            ("FOR", 0x81),
            ("DATA", 0x83),
            ("READ", 0x85),
            ("GO", 0x87),
            ("IF", 0x89),
            ("RETURN", 0x8B),
            ("REM", 0x8C),
            ("ELSE", 0x8F),
            ("CLS", 0x9D),
            ("PRINT", 0xAB),
            ("TO", 0xBB),
            ("SUB", 0xBC),
            ("THEN", 0xC4),
            ("STEP", 0xC6),
            ("+", 0xC7),
            ("*", 0xC9),
            ("/", 0xCA),
            (">", 0xD3),
            ("=", 0xD4),
        ];
        for (word, code) in seen {
            assert_eq!(statement(word), code, "{word}");
        }
        for (word, code) in [
            ("INT", 0x81),
            ("LEN", 0x8B),
            ("CHR$", 0x8F),
            ("LEFT$", 0x9A),
        ] {
            assert_eq!(function(word), code, "{word}");
        }
    }

    #[test]
    fn characters_below_0x80_are_themselves() {
        let program = stored(&[(10, b"A=1:B$=\"HI\"")]);
        assert_eq!(detokenise(&program).unwrap(), "10 A=1:B$=\"HI\"\n");
    }

    /// Keywords are spelled as the table spells them, and no space is added:
    /// `PRINT"X"` stays glued, `PRINT "X"` keeps its space.
    #[test]
    fn a_keyword_comes_out_as_spelled_with_no_space_added() {
        let glued = [statement("PRINT"), b'"', b'X', b'"'];
        let spaced = [statement("PRINT"), b' ', b'"', b'X', b'"'];
        let program = stored(&[(10, &glued), (20, &spaced)]);
        assert_eq!(
            detokenise(&program).unwrap(),
            "10 PRINT\"X\"\n20 PRINT \"X\"\n"
        );
    }

    #[test]
    fn a_function_is_the_prefix_and_a_second_byte() {
        let line = [
            b'X',
            statement("="),
            FUNCTION_PREFIX,
            function("LEFT$"),
            b'(',
            b'A',
            b'$',
            b',',
            b'2',
            b')',
        ];
        let program = stored(&[(10, &line)]);
        assert_eq!(detokenise(&program).unwrap(), "10 X=LEFT$(A$,2)\n");
    }

    /// `GOTO` and `GOSUB` are two tokens each, and read back as one word
    /// because nothing is put between them.
    #[test]
    fn goto_and_gosub_are_two_tokens_that_read_as_one_word() {
        let goto = [statement("GO"), statement("TO"), b' ', b'1', b'0'];
        let gosub = [statement("GO"), statement("SUB"), b' ', b'1', b'0'];
        let program = stored(&[(10, &goto), (20, &gosub)]);
        assert_eq!(detokenise(&program).unwrap(), "10 GOTO 10\n20 GOSUB 10\n");
    }

    /// The colon in front of `ELSE` and `'` is BASIC's, not the typist's.
    /// Any other colon is shown.
    #[test]
    fn the_colon_before_else_and_apostrophe_is_hidden_and_no_other() {
        let else_line = [
            statement("IF"),
            b'A',
            statement("THEN"),
            b'1',
            b':',
            ELSE,
            b'2',
        ];
        let comment = [b'X', b':', APOSTROPHE, b'H', b'I'];
        let plain = [b'X', b':', b'Y'];
        let program = stored(&[(10, &else_line), (20, &comment), (30, &plain)]);
        assert_eq!(
            detokenise(&program).unwrap(),
            "10 IFATHEN1ELSE2\n20 X'HI\n30 X:Y\n"
        );
    }

    /// A token past the end of its table prints as `!`, which is what
    /// BASIC's own decoder does when the table it would move on to is empty.
    #[test]
    fn a_token_past_the_end_of_its_table_is_an_exclamation_mark() {
        let line = [
            0x80 + STATEMENTS.len() as u8,
            FUNCTION_PREFIX,
            0x80 + FUNCTIONS.len() as u8,
        ];
        let program = stored(&[(10, &line)]);
        assert_eq!(detokenise(&program).unwrap(), "10 !!\n");
    }

    /// Line numbers are two bytes, most significant first.
    #[test]
    fn a_line_number_above_255_reads_in_full() {
        let program = stored(&[(1000, &[statement("END")]), (63999, &[statement("END")])]);
        assert_eq!(detokenise(&program).unwrap(), "1000 END\n63999 END\n");
    }

    #[test]
    fn an_empty_program_lists_as_nothing() {
        assert_eq!(detokenise(&[0, 0]).unwrap(), "");
    }

    #[test]
    fn a_program_that_stops_short_is_refused() {
        let program = stored(&[(10, b"A=1"), (20, b"B=2")]);
        // Without the zero link.
        assert_eq!(
            detokenise(&program[..program.len() - 2]),
            Err(BasicError::Truncated { line: Some(20) })
        );
        // In the middle of line 20.
        assert_eq!(
            detokenise(&program[..program.len() - 4]),
            Err(BasicError::Truncated { line: Some(20) })
        );
        // A function prefix with nothing after it.
        let broken = stored(&[(10, &[FUNCTION_PREFIX])]);
        assert_eq!(
            detokenise(&broken),
            Err(BasicError::Truncated { line: Some(10) })
        );
        assert_eq!(detokenise(&[]), Err(BasicError::Truncated { line: None }));
    }

    fn file(file_type: u8, mode: u8, data: Vec<u8>) -> File {
        File {
            program: Program {
                name: "TEST".into(),
                extension: "BAS".into(),
                file_type,
                mode,
            },
            data,
            damaged: Vec::new(),
            ended: true,
        }
    }

    /// The header comes off; its length is kept, and a length that does not
    /// agree with what follows is not an error — `LOAD` reads to the end of
    /// the file, and uses the length only to check memory.
    #[test]
    fn the_header_comes_off_and_its_length_is_only_checked() {
        let program = stored(&[(10, &[statement("END")])]);
        let mut data = vec![HEADER];
        data.extend((program.len() as u16).to_be_bytes());
        data.extend(&program);
        let whole = file(0, 0, data.clone());
        let stored_program = super::program(&whole).unwrap();
        assert_eq!(stored_program.program, program.as_slice());
        assert!(stored_program.length_agrees());

        // A header that claims more than there is: the program is read all
        // the same, and lists.
        data[1] = 0x02;
        let claiming = file(0, 0, data);
        let stored_program = super::program(&claiming).unwrap();
        assert!(!stored_program.length_agrees());
        assert_eq!(stored_program.declared_length, 0x0200 + program.len());
        assert_eq!(detokenise(stored_program.program).unwrap(), "10 END\n");
    }

    /// What is not a tokenised BASIC program is refused, each for its own
    /// reason.
    #[test]
    fn what_is_not_a_tokenised_program_is_refused_by_name() {
        let body = vec![HEADER, 0x00, 0x02, 0x00, 0x00];
        assert_eq!(
            program(&file(0x02, 0x00, body.clone())),
            Err(BasicError::NotBasic { file_type: 0x02 })
        );
        assert_eq!(
            program(&file(0x00, 0xFF, body)),
            Err(BasicError::NotTokenised { mode: 0xFF })
        );
        assert_eq!(
            program(&file(
                0x00,
                0x00,
                vec![PROTECTED_HEADER, 0x00, 0x02, 0x12, 0x34]
            )),
            Err(BasicError::Protected)
        );
        assert_eq!(
            program(&file(0x00, 0x00, vec![0x42, 0x00, 0x00])),
            Err(BasicError::UnknownHeader { found: 0x42 })
        );
        assert_eq!(
            program(&file(0x00, 0x00, vec![HEADER])),
            Err(BasicError::NoHeader)
        );
    }

    // ========================================== tokenising

    /// One line's stored text, from the text as typed after the number.
    fn stored_text(typed: &str) -> Vec<u8> {
        tokenise_line(typed.as_bytes())
    }

    #[test]
    fn a_keyword_is_its_token_and_the_rest_is_itself() {
        assert_eq!(
            stored_text("PRINT \"HELLO, WORLD\""),
            b"\xAB \"HELLO, WORLD\"".to_vec()
        );
        assert_eq!(stored_text("A=1"), [b'A', statement("="), b'1']);
    }

    /// Letters are compared in upper case, so a keyword can be typed in
    /// lower case, and a name is stored in upper case.
    #[test]
    fn lower_case_keywords_are_keywords_and_names_are_upper_cased() {
        assert_eq!(stored_text("print x"), [statement("PRINT"), b' ', b'X']);
    }

    /// The case of a string, a `REM` and a `DATA` item is kept.
    #[test]
    fn strings_rem_and_data_keep_their_case_and_their_keywords() {
        assert_eq!(stored_text("PRINT \"print\""), b"\xAB \"print\"".to_vec());
        assert_eq!(stored_text("REM for a print"), b"\x8C for a print".to_vec());
        assert_eq!(stored_text("DATA print,to"), b"\x83 print,to".to_vec());
    }

    /// `DATA` ends at a colon, and tokenising starts again after it — but a
    /// colon inside quotes does not end it.
    #[test]
    fn data_runs_to_the_next_colon_outside_quotes() {
        assert_eq!(
            stored_text("DATA \"A:B\",C:PRINT"),
            [
                &[statement("DATA")][..],
                b" \"A:B\",C:",
                &[statement("PRINT")]
            ]
            .concat()
        );
    }

    #[test]
    fn a_question_mark_is_print() {
        assert_eq!(stored_text("?X"), [statement("PRINT"), b'X']);
    }

    /// `'` becomes a colon and its token, and the rest of the line is
    /// stored as it is.
    #[test]
    fn an_apostrophe_is_a_colon_and_its_token_then_the_rest_as_it_is() {
        assert_eq!(
            stored_text("X=1'print this"),
            [
                &[b'X', statement("="), b'1', b':', APOSTROPHE][..],
                b"print this"
            ]
            .concat()
        );
    }

    #[test]
    fn else_is_stored_behind_a_colon() {
        assert_eq!(
            stored_text("IF A THEN 1 ELSE 2"),
            [
                statement("IF"),
                b' ',
                b'A',
                b' ',
                statement("THEN"),
                b' ',
                b'1',
                b' ',
                b':',
                ELSE,
                b' ',
                b'2'
            ]
        );
    }

    #[test]
    fn goto_and_gosub_are_stored_as_two_tokens() {
        assert_eq!(
            stored_text("GOTO 10"),
            [statement("GO"), statement("TO"), b' ', b'1', b'0']
        );
        assert_eq!(
            stored_text("GOSUB 10"),
            [statement("GO"), statement("SUB"), b' ', b'1', b'0']
        );
    }

    #[test]
    fn a_function_is_stored_behind_its_prefix() {
        assert_eq!(
            stored_text("X=LEN(A$)"),
            [
                b'X',
                statement("="),
                FUNCTION_PREFIX,
                function("LEN"),
                b'(',
                b'A',
                b'$',
                b')'
            ]
        );
    }

    /// The statements are searched before the functions: `INPUT` is only in
    /// the second table, and that is where it is found.
    #[test]
    fn a_word_only_in_the_function_table_is_found_there() {
        assert_eq!(
            stored_text("INPUT A"),
            [FUNCTION_PREFIX, function("INPUT"), b' ', b'A']
        );
    }

    /// The first keyword in table order wins, not the longest: `DEFSTR`
    /// comes before `DEF`, and `ERROR` before `ERR` — which still matches
    /// `ERR` on its own because `ERROR` does not.
    #[test]
    fn the_first_keyword_in_table_order_wins() {
        assert_eq!(stored_text("DEFSTR A"), [statement("DEFSTR"), b' ', b'A']);
        assert_eq!(
            stored_text("DEF FN"),
            [statement("DEF"), b' ', statement("FN")]
        );
        assert_eq!(stored_text("ERR"), [statement("ERR")]);
        assert_eq!(stored_text("ERROR"), [statement("ERROR")]);
    }

    /// A letter that does not start a keyword starts a name, and a name is
    /// not searched for keywords; a keyword followed by letters is the
    /// keyword and then a name.
    #[test]
    fn a_name_is_not_searched_for_keywords() {
        assert_eq!(
            stored_text("AFOR=1"),
            [b'A', b'F', b'O', b'R', statement("="), b'1']
        );
        assert_eq!(stored_text("FORMAT"), [statement("FOR"), b'M', b'A', b'T']);
        assert_eq!(stored_text("TOTAL"), [statement("TO"), b'T', b'A', b'L']);
        // A name ends at anything but a letter or a digit.
        assert_eq!(
            stored_text("A1B$=X"),
            [b'A', b'1', b'B', b'$', statement("="), b'X']
        );
    }

    /// Digits, `:` and `;` are stored as they are, without a keyword search.
    #[test]
    fn digits_colons_and_semicolons_are_themselves() {
        assert_eq!(stored_text("1E5;2:3"), b"1E5;2:3".to_vec());
    }

    // ========================================== whole programs

    /// The first program of the fixtures, stored by hand.
    const HELLO: [u8; 23] = [
        0x66, 0x0A, 0x00, 0x0A, 0xAB, 0x20, 0x22, 0x48, 0x45, 0x4C, 0x4C, 0x4F, 0x2C, 0x20, 0x57,
        0x4F, 0x52, 0x4C, 0x44, 0x22, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn a_program_is_laid_out_at_the_program_start_with_its_links() {
        assert_eq!(tokenise("10 PRINT \"HELLO, WORLD\"\n").unwrap(), HELLO);
    }

    /// Exactly one space after the number is dropped; a second is kept.
    #[test]
    fn one_space_after_the_line_number_is_dropped_and_no_more() {
        let one = tokenise("10 END").unwrap();
        let none = tokenise("10END").unwrap();
        let two = tokenise("10  END").unwrap();
        assert_eq!(one, none);
        assert_eq!(&two[4..6], [b' ', statement("END")]);
    }

    /// Spaces before the number, and between its digits, are skipped — the
    /// number reader is fed by a character fetcher that skips spaces.
    #[test]
    fn spaces_around_and_inside_the_line_number_are_skipped() {
        assert_eq!(tokenise("  1 0 END").unwrap(), tokenise("10 END").unwrap());
    }

    /// Lines go in number order, a number that comes back replaces its
    /// line, and a number alone deletes it — as typing them would.
    #[test]
    fn lines_are_ordered_replaced_and_deleted_as_typing_would() {
        let typed = "30 STOP\n10 END\n20 X=1\n20 CLS\n30\n\n";
        assert_eq!(
            detokenise(&tokenise(typed).unwrap()).unwrap(),
            "10 END\n20 CLS\n"
        );
    }

    #[test]
    fn crlf_line_endings_are_line_endings() {
        assert_eq!(tokenise("10 PRINT \"HELLO, WORLD\"\r\n").unwrap(), HELLO);
    }

    #[test]
    fn a_line_without_a_number_is_refused_by_line() {
        assert_eq!(
            tokenise("10 END\nPRINT\n"),
            Err(SourceError {
                line: 2,
                kind: SourceErrorKind::NoLineNumber
            })
        );
    }

    #[test]
    fn a_line_number_above_63999_is_refused() {
        assert!(tokenise("63999 END").is_ok());
        assert_eq!(
            tokenise("64000 END").map_err(|e| e.kind),
            Err(SourceErrorKind::LineNumberTooLarge)
        );
    }

    #[test]
    fn a_character_the_keyboard_cannot_type_is_refused() {
        assert_eq!(
            tokenise("10 PRINT \"\u{e9}\"").map_err(|e| e.kind),
            Err(SourceErrorKind::UnsupportedCharacter('\u{e9}'))
        );
    }

    /// Listing what was stored gives back the text, for text written the
    /// way `LIST` writes it.
    #[test]
    fn listing_a_stored_program_gives_back_its_text() {
        let text =
            "10 FOR I=1 TO 10:PRINT I;SQR(I):NEXT\n20 IF I>3 THEN 10 ELSE END\n30 X=1'DONE\n";
        assert_eq!(detokenise(&tokenise(text).unwrap()).unwrap(), text);
    }
}
