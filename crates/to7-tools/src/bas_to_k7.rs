//! Writing a BASIC program's text to a `.k7`, as `SAVE"NAME"` would.
//!
//! The work is `to7_files::basic`'s — [`tokenise`](to7_files::basic::tokenise)
//! stores the text as typing it would, [`save`](to7_files::basic::save)
//! writes the blocks — and this decides only the name the program goes under
//! on the tape.
//!
//! # The name on the tape
//!
//! A start block has eight characters for a name. Given with `--name`, the
//! name is used as it is, and refused if it does not fit or holds a character
//! the machine could not type. Otherwise it comes from the file's name: in
//! upper case, with anything but letters and digits made `_`, cut to eight.
//!
//! Design notes are in `docs/to7-tools.md`.

use std::path::Path;

/// How many characters a name on the tape can have.
pub const NAME_LEN: usize = 8;

/// The name a program goes under when none is given: the file's stem, upper
/// case, letters and digits kept and anything else `_`, cut to
/// [`NAME_LEN`]. `PROGRAM` for a stem that leaves nothing.
#[must_use]
pub fn default_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let name: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .take(NAME_LEN)
        .collect();
    if name.is_empty() {
        "PROGRAM".into()
    } else {
        name
    }
}

/// A name given on the command line, checked: one to [`NAME_LEN`]
/// characters, all printable ASCII.
///
/// # Errors
///
/// A message saying what is wrong with it.
pub fn checked_name(name: &str) -> Result<String, String> {
    if name.is_empty() || name.len() > NAME_LEN {
        return Err(format!(
            "{name:?}: a name on tape is 1 to {NAME_LEN} characters"
        ));
    }
    if let Some(c) = name.chars().find(|c| !(' '..='~').contains(c)) {
        return Err(format!("{name:?}: {c:?} cannot be typed on the machine"));
    }
    Ok(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_name_is_the_stem_in_upper_case_cut_to_eight() {
        assert_eq!(default_name(Path::new("dir/hello.bas")), "HELLO");
        assert_eq!(default_name(Path::new("my program.bas")), "MY_PROGR");
        assert_eq!(default_name(Path::new("jeu-2.bas")), "JEU_2");
        assert_eq!(default_name(Path::new(".bas")), "_BAS");
        assert_eq!(default_name(Path::new("\u{e9}t\u{e9}.bas")), "_T_");
    }

    #[test]
    fn a_given_name_is_kept_as_it_is_or_refused() {
        assert_eq!(checked_name("Hello"), Ok("Hello".to_string()));
        assert!(checked_name("").is_err());
        assert!(checked_name("TOOLONGNAME").is_err());
        assert!(checked_name("\u{e9}t\u{e9}").is_err());
    }
}
