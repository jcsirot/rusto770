//! Recursive descent over the token stream.
//!
//! The grammar is line-oriented and flat — no recursion, no operator
//! precedence, one level of brackets — so this is a hand-written parser on
//! purpose. A combinator library would add a layer of indirection between the
//! syntax and the error messages, and the error messages are half of what this
//! crate is for.
//!
//! # The grammar
//!
//! ```text
//! line        := [ label ':' ] [ mnemonic [ operand ] ] [ ';' comment ]
//! operand     := '#' value
//!              | '<' value | '>' value | value          ; direct / extended
//!              | indexed
//!              | reglist
//!              | regname ',' regname                    ; TFR / EXG
//! indexed     := '[' indexed_body ']' | indexed_body
//! indexed_body:= ',' [ '-' | '--' ] reg [ '+' | '++' ]
//!              | ( 'A' | 'B' | 'D' ) ',' reg
//!              | [ '<' | '>' ] value ',' ( reg | 'PCR' )
//!              | value                                  ; brackets only
//! reglist     := regname { ',' regname }
//! value       := number | symbol
//! ```

use logos::Logos;
use m6809::{AddrMode, IndexReg, Mnemonic, RegisterSet, StackedReg, TransferReg};

use crate::error::Error;
use crate::lexer::{LexError, Tok};
use crate::syntax::{
    AddrForce, Body, IndexedForm, IndexedOperand, Label, OffsetSize, Operand, Statement, Value,
};
use crate::table::{Table, mode_name};

/// Parses a whole source file.
pub fn parse(source: &str) -> Result<Vec<Statement>, Error> {
    let map = LineMap::new(source);
    let mut tokens = Vec::new();
    let mut lexer = Tok::lexer(source);
    while let Some(result) = lexer.next() {
        let span = lexer.span();
        match result {
            Ok(tok) => tokens.push((tok, span.start)),
            Err(LexError::UnexpectedCharacter) => {
                let text = &source[span.clone()];
                return Err(map.error(span.start, format!("unexpected character `{text}`")));
            }
            Err(LexError::NumberOutOfRange) => {
                let text = &source[span.clone()];
                return Err(map.error(span.start, format!("`{text}` does not fit in 32 bits")));
            }
        }
    }

    Parser {
        map: &map,
        tokens,
        pos: 0,
        end: source.len(),
    }
    .program()
}

/// Byte offset to line and column.
struct LineMap {
    /// Byte offset of the start of each line.
    starts: Vec<usize>,
    text: String,
}

impl LineMap {
    fn new(source: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(source.match_indices('\n').map(|(i, _)| i + 1));
        Self {
            starts,
            text: source.to_owned(),
        }
    }

    /// The 1-based line and column of a byte offset. Columns count characters,
    /// not bytes, so a comment in French does not shift them.
    fn position(&self, offset: usize) -> (usize, usize) {
        let line = self.starts.partition_point(|&s| s <= offset).max(1);
        let start = self.starts[line - 1];
        let column = self.text[start..offset.min(self.text.len())]
            .chars()
            .count()
            + 1;
        (line, column)
    }

    fn error(&self, offset: usize, message: impl Into<String>) -> Error {
        let (line, column) = self.position(offset);
        Error::new(line, column, message)
    }
}

struct Parser<'a> {
    map: &'a LineMap,
    tokens: Vec<(Tok, usize)>,
    pos: usize,
    /// Byte offset of the end of the source, for errors at EOF.
    end: usize,
}

impl Parser<'_> {
    // -- token stream ------------------------------------------------------

    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos).map(|(t, _)| t)
    }

    fn peek_at(&self, ahead: usize) -> Option<&Tok> {
        self.tokens.get(self.pos + ahead).map(|(t, _)| t)
    }

    /// Byte offset of the current token, or of the end of the source.
    fn offset(&self) -> usize {
        self.tokens.get(self.pos).map_or(self.end, |(_, o)| *o)
    }

    fn bump(&mut self) -> Tok {
        let tok = self.tokens[self.pos].0.clone();
        self.pos += 1;
        tok
    }

    fn eat(&mut self, want: &Tok) -> bool {
        if self.peek() == Some(want) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn at_line_end(&self) -> bool {
        matches!(self.peek(), None | Some(Tok::Newline))
    }

    fn err(&self, message: impl Into<String>) -> Error {
        self.map.error(self.offset(), message)
    }

    fn err_at(&self, offset: usize, message: impl Into<String>) -> Error {
        self.map.error(offset, message)
    }

    // -- lines -------------------------------------------------------------

    fn program(&mut self) -> Result<Vec<Statement>, Error> {
        let mut statements = Vec::new();
        while self.pos < self.tokens.len() {
            if self.eat(&Tok::Newline) {
                continue;
            }
            let statement = self.line()?;
            if !self.at_line_end() {
                let tok = self.peek().unwrap().describe();
                return Err(self.err(format!(
                    "expected end of line, found {tok} — this assembler has no expressions"
                )));
            }
            statements.push(statement);
        }
        Ok(statements)
    }

    fn line(&mut self) -> Result<Statement, Error> {
        let label = self.label();
        let offset = self.offset();
        let (line, column) = self.map.position(offset);

        if self.at_line_end() {
            return Ok(Statement {
                label,
                body: Body::Empty,
                line,
                column,
                operand_column: column,
            });
        }

        let Some(Tok::Ident(word)) = self.peek() else {
            let tok = self.peek().unwrap().describe();
            return Err(self.err(format!("expected a mnemonic, found {tok}")));
        };
        let word = word.to_uppercase();
        self.pos += 1;

        let operand_offset = self.offset();
        let operand_column = self.map.position(operand_offset).1;

        let body = match word.as_str() {
            "ORG" => Body::Org(self.absolute_operand("ORG")?),
            "RMB" => Body::Rmb(self.absolute_operand("RMB")?),
            "FCB" => Body::Fcb(self.value_list()?),
            "FDB" => Body::Fdb(self.value_list()?),
            _ => {
                let table = Table::get();
                let Some(mnemonic) = table.mnemonic(&word) else {
                    return Err(self.err_at(offset, format!("unknown mnemonic `{word}`")));
                };
                let operand = self.operand(mnemonic)?;
                Body::Instruction { mnemonic, operand }
            }
        };

        Ok(Statement {
            label,
            body,
            line,
            column,
            operand_column,
        })
    }

    /// A label must end with a colon. Classic 6809 assemblers use column 1
    /// instead, but this source lives inside indented Rust string literals
    /// where column 1 means nothing.
    fn label(&mut self) -> Option<Label> {
        let (Some(Tok::Ident(name)), Some(Tok::Colon)) = (self.peek(), self.peek_at(1)) else {
            return None;
        };
        let name = name.clone();
        let (line, column) = self.map.position(self.offset());
        self.pos += 2;
        Some(Label { name, line, column })
    }

    // -- pseudo-op operands ------------------------------------------------

    /// The single unsigned 16-bit literal `ORG` and `RMB` take. A symbol is
    /// refused: pass 1 has to know the address counter, and a forward
    /// reference here would make assembly depend on itself.
    fn absolute_operand(&mut self, what: &str) -> Result<u16, Error> {
        if self.at_line_end() {
            return Err(self.err(format!("{what} needs a value")));
        }
        let offset = self.offset();
        let Tok::Number(n) = self.bump() else {
            return Err(self.err_at(
                offset,
                format!("{what} needs a literal number, not a symbol"),
            ));
        };
        u16::try_from(n).map_err(|_| {
            self.err_at(
                offset,
                format!("{what} value {n} is not in the range 0..65535"),
            )
        })
    }

    fn value_list(&mut self) -> Result<Vec<Value>, Error> {
        if self.at_line_end() {
            return Err(self.err("expected at least one value"));
        }
        let mut values = vec![self.value()?];
        while self.eat(&Tok::Comma) {
            values.push(self.value()?);
        }
        Ok(values)
    }

    fn value(&mut self) -> Result<Value, Error> {
        match self.peek() {
            Some(Tok::Number(n)) => {
                let n = *n;
                self.pos += 1;
                Ok(Value::Number(n))
            }
            Some(Tok::Ident(name)) => {
                let name = name.clone();
                self.pos += 1;
                Ok(Value::Symbol(name))
            }
            Some(tok) => {
                let tok = tok.describe();
                Err(self.err(format!("expected a number or a symbol, found {tok}")))
            }
            None => Err(self.err("expected a number or a symbol, found end of file")),
        }
    }

    // -- instruction operands ----------------------------------------------

    fn operand(&mut self, mnemonic: Mnemonic) -> Result<Operand, Error> {
        let table = Table::get();

        // A register list is decided by the instruction, not by the operand's
        // shape: `pshs b,x` and `lda b,x` are spelled identically.
        if table.encoding(mnemonic, AddrMode::RegisterList).is_some() {
            let name = mnemonic.name().unwrap_or("?");
            if self.at_line_end() {
                return Err(self.err(format!("{name} needs a register list")));
            }
            return Ok(Operand::Registers(self.register_list(mnemonic)?));
        }

        // A register pair is decided the same way, and for the same reason:
        // `tfr a,b` and `lda a,b` are spelled identically.
        if table.encoding(mnemonic, AddrMode::RegisterPair).is_some() {
            let name = mnemonic.name().unwrap_or("?");
            if self.at_line_end() {
                return Err(self.err(format!("{name} needs two registers, as in `{name} a,b`")));
            }
            let (source, destination) = self.register_pair(name)?;
            return Ok(Operand::RegisterPair {
                source,
                destination,
            });
        }

        if self.at_line_end() {
            return Ok(Operand::Inherent);
        }

        if self.eat(&Tok::Hash) {
            return Ok(Operand::Immediate(self.value()?));
        }

        if self.peek() == Some(&Tok::LeftBracket) {
            self.pos += 1;
            let form = self.indexed_body(true)?;
            let offset = self.offset();
            if !self.eat(&Tok::RightBracket) {
                return Err(self.err_at(offset, "expected `]`"));
            }
            return Ok(Operand::Indexed(IndexedOperand {
                form,
                indirect: true,
            }));
        }

        // A comma anywhere in what is left of the line means indexed: there
        // are no expressions, so a comma cannot come from anywhere else.
        if self.rest_of_line_has_comma() {
            let form = self.indexed_body(false)?;
            return Ok(Operand::Indexed(IndexedOperand {
                form,
                indirect: false,
            }));
        }

        let force = if self.eat(&Tok::Less) {
            AddrForce::Direct
        } else if self.eat(&Tok::Greater) {
            AddrForce::Extended
        } else {
            AddrForce::None
        };
        Ok(Operand::Address {
            value: self.value()?,
            force,
        })
    }

    fn rest_of_line_has_comma(&self) -> bool {
        self.tokens[self.pos..]
            .iter()
            .take_while(|(t, _)| *t != Tok::Newline)
            .any(|(t, _)| *t == Tok::Comma)
    }

    fn indexed_body(&mut self, indirect: bool) -> Result<IndexedForm, Error> {
        // `,R` and its auto-increment relatives.
        if self.eat(&Tok::Comma) {
            return self.auto_increment(indirect);
        }

        // `A,R`, `B,R`, `D,R`. Inside an indexed operand these three names are
        // accumulators, never labels.
        if let Some(Tok::Ident(name)) = self.peek() {
            let acc = name.to_uppercase();
            if matches!(acc.as_str(), "A" | "B" | "D") && self.peek_at(1) == Some(&Tok::Comma) {
                self.pos += 2;
                let reg = self.index_register()?;
                return Ok(match acc.as_str() {
                    "A" => IndexedForm::AccA(reg),
                    "B" => IndexedForm::AccB(reg),
                    _ => IndexedForm::AccD(reg),
                });
            }
        }

        let size = if self.eat(&Tok::Less) {
            OffsetSize::Bits8
        } else if self.eat(&Tok::Greater) {
            OffsetSize::Bits16
        } else {
            OffsetSize::Auto
        };
        let offset = self.offset();
        let value = self.value()?;

        // `[$3000]` — the one indexed form with no comma in it.
        if indirect && self.peek() == Some(&Tok::RightBracket) {
            if size != OffsetSize::Auto {
                return Err(self.err_at(offset, "an extended indirect address is always 16 bits"));
            }
            return Ok(IndexedForm::ExtendedIndirect(value));
        }

        let offset = self.offset();
        if !self.eat(&Tok::Comma) {
            return Err(self.err_at(offset, "expected `,` and a base register"));
        }
        let offset = self.offset();
        let Some(Tok::Ident(name)) = self.peek() else {
            return Err(self.err_at(offset, "expected a base register"));
        };
        let name = name.to_uppercase();
        self.pos += 1;
        match name.as_str() {
            "PCR" | "PC" => Ok(IndexedForm::PcRel { value, size }),
            _ => Ok(IndexedForm::Offset {
                reg: named_index_register(&name)
                    .ok_or_else(|| self.err_at(offset, unknown_register(&name)))?,
                value,
                size,
            }),
        }
    }

    /// Everything after the comma in `,R`, `,R+`, `,R++`, `,-R`, `,--R`.
    fn auto_increment(&mut self, indirect: bool) -> Result<IndexedForm, Error> {
        let start = self.offset();
        let pre = if self.eat(&Tok::MinusMinus) {
            2
        } else {
            u8::from(self.eat(&Tok::Minus))
        };
        let reg = self.index_register()?;
        let post = if self.eat(&Tok::PlusPlus) {
            2
        } else {
            u8::from(self.eat(&Tok::Plus))
        };

        if pre != 0 && post != 0 {
            return Err(self.err_at(
                start,
                "an indexed operand cannot both decrement and increment its register",
            ));
        }
        // The single-step forms have no indirect encoding. The silicon does
        // something when asked; it is not specified, so we refuse to ask.
        if indirect && (pre == 1 || post == 1) {
            let written = if pre == 1 { "[,-R]" } else { "[,R+]" };
            return Err(self.err_at(
                start,
                format!(
                    "{written} does not exist — only the double forms have an indirect encoding"
                ),
            ));
        }

        Ok(match (pre, post) {
            (0, 0) => IndexedForm::NoOffset(reg),
            (0, 1) => IndexedForm::PostInc1(reg),
            (0, 2) => IndexedForm::PostInc2(reg),
            (1, 0) => IndexedForm::PreDec1(reg),
            _ => IndexedForm::PreDec2(reg),
        })
    }

    fn index_register(&mut self) -> Result<IndexReg, Error> {
        let offset = self.offset();
        let Some(Tok::Ident(name)) = self.peek() else {
            return Err(self.err_at(offset, "expected an index register"));
        };
        let name = name.to_uppercase();
        self.pos += 1;
        named_index_register(&name).ok_or_else(|| self.err_at(offset, unknown_register(&name)))
    }

    // -- register pairs ----------------------------------------------------

    /// The two registers of a `TFR` or `EXG`, source first.
    ///
    /// **Mixed widths are refused here**, rather than assembled into a
    /// postbyte the emulator would trap on. `TFR A,X` does *something* on real
    /// silicon — the 6809Decoder notes describe it — but it is undocumented,
    /// and this project refuses undocumented behaviour rather than
    /// approximating it. The undefined register codes need no check of their
    /// own: they have no spelling, so they cannot be written.
    fn register_pair(&mut self, instruction: &str) -> Result<(TransferReg, TransferReg), Error> {
        let source = self.transfer_register()?;
        let offset = self.offset();
        if !self.eat(&Tok::Comma) {
            return Err(self.err_at(
                offset,
                format!("{instruction} takes two registers separated by a comma"),
            ));
        }
        let offset = self.offset();
        let destination = self.transfer_register()?;

        if source.is_wide() != destination.is_wide() {
            let (narrow, wide) = if source.is_wide() {
                (destination, source)
            } else {
                (source, destination)
            };
            return Err(self.err_at(
                offset,
                format!(
                    "{instruction} {source},{destination} mixes widths: \
                     {narrow} is 8 bits and {wide} is 16. The datasheet leaves that \
                     undefined, so this assembler refuses it and the emulator traps on it"
                ),
            ));
        }

        Ok((source, destination))
    }

    fn transfer_register(&mut self) -> Result<TransferReg, Error> {
        let offset = self.offset();
        let Some(Tok::Ident(name)) = self.peek() else {
            return Err(self.err_at(offset, "expected a register name"));
        };
        let name = name.to_uppercase();
        self.pos += 1;
        TransferReg::from_name(&name).ok_or_else(|| self.err_at(offset, unknown_register(&name)))
    }

    // -- register lists ----------------------------------------------------

    fn register_list(&mut self, mnemonic: Mnemonic) -> Result<RegisterSet, Error> {
        let mut mask = 0u8;
        loop {
            let offset = self.offset();
            let Some(Tok::Ident(name)) = self.peek() else {
                return Err(self.err_at(offset, "expected a register name"));
            };
            let name = name.to_uppercase();
            self.pos += 1;
            let bits = self.stacked_register(mnemonic, &name, offset)?;
            if mask & bits != 0 {
                return Err(self.err_at(offset, format!("{name} appears twice in the list")));
            }
            mask |= bits;
            if !self.eat(&Tok::Comma) {
                return Ok(RegisterSet(mask));
            }
        }
    }

    /// The postbyte bits one name in a push/pull list stands for.
    ///
    /// Bit 6 is the asymmetric one: it names U for `PSHS`/`PULS` and S for
    /// `PSHU`/`PULU`. A stack instruction can never stack its own pointer, so
    /// naming it is an error rather than a no-op.
    fn stacked_register(&self, mnemonic: Mnemonic, name: &str, offset: usize) -> Result<u8, Error> {
        let on_system_stack = matches!(mnemonic, Mnemonic::Pshs | Mnemonic::Puls);
        let instruction = mnemonic.name().unwrap_or("?");
        let own = if on_system_stack { "S" } else { "U" };
        let other = if on_system_stack { "U" } else { "S" };

        Ok(match name {
            "CC" => StackedReg::Cc.mask(),
            "A" => StackedReg::A.mask(),
            "B" => StackedReg::B.mask(),
            "D" => StackedReg::A.mask() | StackedReg::B.mask(),
            "DP" => StackedReg::Dp.mask(),
            "X" => StackedReg::X.mask(),
            "Y" => StackedReg::Y.mask(),
            "PC" => StackedReg::Pc.mask(),
            _ if name == other => StackedReg::OtherStack.mask(),
            _ if name == own => {
                return Err(self.err_at(
                    offset,
                    format!(
                        "{instruction} cannot stack {own}: an instruction never stacks the pointer it uses"
                    ),
                ));
            }
            _ => return Err(self.err_at(offset, unknown_register(name))),
        })
    }
}

fn named_index_register(name: &str) -> Option<IndexReg> {
    match name {
        "X" => Some(IndexReg::X),
        "Y" => Some(IndexReg::Y),
        "U" => Some(IndexReg::U),
        "S" => Some(IndexReg::S),
        _ => None,
    }
}

fn unknown_register(name: &str) -> String {
    format!("unknown register `{name}`")
}

/// Names the modes a mnemonic does have, for the error raised when it is used
/// with one it does not.
pub fn available_modes(mnemonic: Mnemonic) -> String {
    let modes = Table::get().modes(mnemonic);
    let names: Vec<&str> = modes.iter().map(|m| mode_name(*m)).collect();
    names.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::Body;

    fn one(source: &str) -> Statement {
        let mut statements = parse(source).unwrap_or_else(|e| panic!("{source:?}: {e}"));
        assert_eq!(statements.len(), 1, "{source:?}");
        statements.pop().unwrap()
    }

    fn operand_of(source: &str) -> Operand {
        match one(source).body {
            Body::Instruction { operand, .. } => operand,
            other => panic!("{source:?} parsed as {other:?}"),
        }
    }

    #[test]
    fn a_label_needs_its_colon() {
        let with = one("loop:   nop");
        assert_eq!(with.label.map(|l| l.name), Some("loop".to_owned()));
        // Without the colon the word is read as the mnemonic, and there is no
        // instruction called `loop`.
        assert!(parse("loop   nop").is_err());
    }

    #[test]
    fn a_label_can_stand_on_its_own_line() {
        let statement = one("done:");
        assert_eq!(statement.body, Body::Empty);
        assert_eq!(statement.label.unwrap().name, "done");
    }

    #[test]
    fn a_mnemonic_is_case_insensitive_but_a_label_is_not() {
        let Body::Instruction { mnemonic, .. } = one("LdA #$00").body else {
            panic!()
        };
        assert_eq!(mnemonic, Mnemonic::Lda);
        assert_eq!(
            one("Loop:   nop").label.unwrap().name,
            "Loop",
            "kept as written"
        );
    }

    #[test]
    fn the_operand_shapes() {
        assert_eq!(operand_of("nop"), Operand::Inherent);
        assert_eq!(
            operand_of("lda #$42"),
            Operand::Immediate(Value::Number(0x42))
        );
        assert_eq!(
            operand_of("lda <$34"),
            Operand::Address {
                value: Value::Number(0x34),
                force: AddrForce::Direct
            }
        );
        assert_eq!(
            operand_of("lda >$34"),
            Operand::Address {
                value: Value::Number(0x34),
                force: AddrForce::Extended
            }
        );
        assert_eq!(
            operand_of("jsr sub"),
            Operand::Address {
                value: Value::Symbol("sub".to_owned()),
                force: AddrForce::None
            }
        );
        assert_eq!(
            operand_of("pshs a,b"),
            Operand::Registers(RegisterSet(0b0000_0110))
        );
    }

    #[test]
    fn an_indexed_operand_keeps_the_size_that_was_written() {
        let Operand::Indexed(indexed) = operand_of("lda <sym,x") else {
            panic!()
        };
        assert!(!indexed.indirect);
        assert_eq!(
            indexed.form,
            IndexedForm::Offset {
                reg: IndexReg::X,
                value: Value::Symbol("sym".to_owned()),
                size: OffsetSize::Bits8,
            }
        );

        let Operand::Indexed(indexed) = operand_of("lda [sym,x]") else {
            panic!()
        };
        assert!(indexed.indirect);
        assert_eq!(
            indexed.form,
            IndexedForm::Offset {
                reg: IndexReg::X,
                value: Value::Symbol("sym".to_owned()),
                size: OffsetSize::Auto,
            }
        );
    }

    #[test]
    fn inside_an_indexed_operand_a_b_and_d_are_accumulators() {
        // Not labels, whatever the source might have called things.
        assert_eq!(
            operand_of("lda a,x"),
            Operand::Indexed(IndexedOperand {
                form: IndexedForm::AccA(IndexReg::X),
                indirect: false
            })
        );
        assert_eq!(
            operand_of("lda d,y"),
            Operand::Indexed(IndexedOperand {
                form: IndexedForm::AccD(IndexReg::Y),
                indirect: false
            })
        );
    }

    #[test]
    fn a_register_list_is_read_from_the_instruction_not_the_shape() {
        // `b,x` is an indexed operand after LDA and a register list after
        // PSHS. Nothing about the text says which.
        assert_eq!(
            operand_of("pshs b,x"),
            Operand::Registers(RegisterSet(0b0001_0100))
        );
        assert!(matches!(operand_of("lda b,x"), Operand::Indexed(_)));
    }

    #[test]
    fn the_pseudo_ops_parse_to_their_own_bodies() {
        assert_eq!(one("org $1000").body, Body::Org(0x1000));
        assert_eq!(one("rmb 16").body, Body::Rmb(16));
        assert_eq!(
            one("fcb $01,$02").body,
            Body::Fcb(vec![Value::Number(1), Value::Number(2)])
        );
        assert_eq!(
            one("fdb start").body,
            Body::Fdb(vec![Value::Symbol("start".to_owned())])
        );
    }

    #[test]
    fn a_column_counts_characters_and_not_bytes() {
        // An accented comment must not shift the column of the next line.
        let statements = parse("        nop  ; d\u{e9}calage\n        xyzz\n");
        let error = statements.unwrap_err();
        assert_eq!((error.line, error.column), (2, 9));
    }
}
