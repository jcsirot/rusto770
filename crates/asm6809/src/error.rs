//! Assembly errors: one message, one place.

use std::fmt;

/// Something the assembler refused, and where.
///
/// Line and column are both 1-based, counted in characters. There is only ever
/// one error: assembly stops at the first thing it cannot make sense of. This
/// is a test tool, and a test that fails to assemble is going to be looked at
/// by a human immediately.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl Error {
    pub(crate) fn new(line: usize, column: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            column,
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "line {}, column {}: {}",
            self.line, self.column, self.message
        )
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_displays_its_position_first() {
        let e = Error::new(7, 12, "unknown mnemonic `xyzzy`");
        assert_eq!(e.to_string(), "line 7, column 12: unknown mnemonic `xyzzy`");
    }
}
