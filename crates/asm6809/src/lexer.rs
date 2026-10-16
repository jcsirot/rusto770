//! The token stream, produced by `logos`.
//!
//! This is the only module that knows what the source text looks like
//! character by character. Everything above it works on tokens.

use logos::Logos;

/// Why a byte sequence could not become a token.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LexError {
    /// A character that has no meaning in this syntax.
    #[default]
    UnexpectedCharacter,
    /// A well-formed number literal that does not fit in an `i32`.
    NumberOutOfRange,
}

/// One token.
///
/// Whitespace and comments never reach the parser: `logos` drops them. A
/// newline does reach it, because the grammar is line-oriented.
#[derive(Logos, Debug, Clone, PartialEq, Eq)]
#[logos(error = LexError)]
#[logos(skip r"[ \t\r]+")]
// A comment runs to the end of its line, so it is greedy on purpose. `logos`
// refuses that unless told: the cost it warns of is a match that reads the
// rest of the input, and `[^\n]` stops at the next newline.
#[logos(skip(r";[^\n]*", allow_greedy = true))]
pub enum Tok {
    #[token("\n")]
    Newline,

    /// A label, a mnemonic, a register name or a symbol reference. Which one
    /// it is depends on where it appears, and the parser decides.
    #[regex(r"[A-Za-z_][A-Za-z0-9_]*", |lex| lex.slice().to_owned())]
    Ident(String),

    /// `$` hex, `%` binary, or bare decimal, each with an optional leading
    /// minus.
    #[regex(r"-?\$[0-9A-Fa-f]+", |lex| radix(lex.slice(), 16))]
    #[regex(r"-?%[01]+", |lex| radix(lex.slice(), 2))]
    #[regex(r"-?[0-9]+", |lex| radix(lex.slice(), 10))]
    Number(i32),

    #[token("#")]
    Hash,
    #[token("<")]
    Less,
    #[token(">")]
    Greater,
    #[token(",")]
    Comma,
    #[token("[")]
    LeftBracket,
    #[token("]")]
    RightBracket,
    #[token(":")]
    Colon,

    // The two-character forms come first in the enum only for readability;
    // `logos` picks the longest match regardless, which is what makes `,--x`
    // lex as one pre-decrement rather than two minus signs.
    #[token("++")]
    PlusPlus,
    #[token("+")]
    Plus,
    #[token("--")]
    MinusMinus,
    #[token("-")]
    Minus,
}

impl Tok {
    /// How the token should be spelled back in an error message.
    pub fn describe(&self) -> String {
        match self {
            Self::Newline => "end of line".to_owned(),
            Self::Ident(s) => format!("`{s}`"),
            Self::Number(n) => format!("`{n}`"),
            Self::Hash => "`#`".to_owned(),
            Self::Less => "`<`".to_owned(),
            Self::Greater => "`>`".to_owned(),
            Self::Comma => "`,`".to_owned(),
            Self::LeftBracket => "`[`".to_owned(),
            Self::RightBracket => "`]`".to_owned(),
            Self::Colon => "`:`".to_owned(),
            Self::PlusPlus => "`++`".to_owned(),
            Self::Plus => "`+`".to_owned(),
            Self::MinusMinus => "`--`".to_owned(),
            Self::Minus => "`-`".to_owned(),
        }
    }
}

/// Parses a literal in `radix`, minus sign and base marker included.
///
/// Goes through `i64` so that `$FFFF` and `-1` are both representable and the
/// range check below is the only thing that rejects anything.
fn radix(text: &str, radix: u32) -> Result<i32, LexError> {
    let (negative, rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let digits = rest.trim_start_matches(['$', '%']);
    let magnitude = i64::from_str_radix(digits, radix).map_err(|_| LexError::NumberOutOfRange)?;
    let value = if negative { -magnitude } else { magnitude };
    i32::try_from(value).map_err(|_| LexError::NumberOutOfRange)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex(src: &str) -> Vec<Tok> {
        Tok::lexer(src).map(Result::unwrap).collect()
    }

    #[test]
    fn the_three_number_bases() {
        assert_eq!(
            lex("$1F %1010 42"),
            [Tok::Number(0x1F), Tok::Number(0b1010), Tok::Number(42)]
        );
    }

    #[test]
    fn a_leading_minus_belongs_to_the_number() {
        assert_eq!(lex("-1 -$10"), [Tok::Number(-1), Tok::Number(-0x10)]);
    }

    #[test]
    fn a_minus_before_a_register_is_a_pre_decrement() {
        // The pitfall the longest-match rule handles for us: `--x` must not
        // lex as a negative number, and `-5` must not lex as a decrement.
        assert_eq!(
            lex(",--x"),
            [Tok::Comma, Tok::MinusMinus, Tok::Ident("x".to_owned())]
        );
        assert_eq!(
            lex(",-x"),
            [Tok::Comma, Tok::Minus, Tok::Ident("x".to_owned())]
        );
    }

    #[test]
    fn a_comment_runs_to_the_end_of_the_line_but_no_further() {
        assert_eq!(
            lex("nop ; ignored $99\nnop"),
            [
                Tok::Ident("nop".to_owned()),
                Tok::Newline,
                Tok::Ident("nop".to_owned()),
            ]
        );
    }

    #[test]
    fn a_carriage_return_is_whitespace_and_the_newline_survives() {
        assert_eq!(
            lex("nop\r\nnop"),
            [
                Tok::Ident("nop".to_owned()),
                Tok::Newline,
                Tok::Ident("nop".to_owned()),
            ]
        );
    }

    #[test]
    fn a_number_too_large_for_an_i32_is_rejected() {
        let mut lexer = Tok::lexer("$FFFFFFFFFFFF");
        assert_eq!(lexer.next(), Some(Err(LexError::NumberOutOfRange)));
    }

    #[test]
    fn an_unknown_character_is_rejected() {
        let mut lexer = Tok::lexer("@");
        assert_eq!(lexer.next(), Some(Err(LexError::UnexpectedCharacter)));
    }
}
