//! Listing the BASIC programs on a tape into `.bas` files.
//!
//! The decoding is `to7_files::basic`'s; this decides only what goes where.
//! It writes nothing itself: [`plan`] says which file each program would
//! become and with what text, and the caller writes them — which keeps the
//! decisions testable without a filesystem.
//!
//! # Where each program goes
//!
//! A tape with one program gives one file: the path asked for, or the
//! tape's own name with `.bas`. A tape with several gives one file per
//! program, named after the program as the tape names it, in the directory
//! asked for or beside the tape; two programs with the same name get `-2`,
//! `-3` and so on, in tape order, rather than one overwriting the other.
//!
//! A program that cannot be listed — protected, saved as text, not BASIC —
//! is reported with its reason and written nowhere. The others are listed
//! all the same.
//!
//! A program that can be listed but comes from a damaged dump is listed with
//! warnings: blocks whose checksum does not match, which BASIC would refuse
//! to load and whose data may be wrong, and a header whose length disagrees
//! with the program.

use std::path::{Path, PathBuf};

use to7_files::basic::{self, BasicError};
use to7_files::k7::{File, K7};

/// What becomes of one program on the tape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The program as its start block names it: `NAME.EXT`.
    pub name: String,
    /// The file to write and its text, or why there is none.
    pub result: Result<(PathBuf, String), BasicError>,
    /// What is doubtful about a program that was listed all the same.
    pub warnings: Vec<String>,
}

/// What each program on `k7` becomes.
///
/// `input` is the tape's own path, for the default names; `output` is what
/// was asked for: a file when the tape holds one program, a directory when
/// it holds several.
#[must_use]
pub fn plan(k7: &K7, input: &Path, output: Option<&Path>) -> Vec<Outcome> {
    let files = k7.files();
    let single = files.len() == 1;
    let directory = output.filter(|_| !single).map_or_else(
        || input.parent().unwrap_or(Path::new("")).to_path_buf(),
        Path::to_path_buf,
    );

    let mut taken: Vec<String> = Vec::new();
    files
        .iter()
        .map(|file| {
            let name = format!("{}.{}", file.program.name, file.program.extension);
            let warnings = warnings(file);
            let result = basic::listing(file).map(|text| {
                let path = if single {
                    output.map_or_else(|| input.with_extension("bas"), Path::to_path_buf)
                } else {
                    directory.join(unique(&file_name(file), &mut taken))
                };
                (path, text)
            });
            Outcome {
                name,
                result,
                warnings,
            }
        })
        .collect()
}

/// What is doubtful about a file: damaged blocks, and a header length that
/// disagrees with the program.
fn warnings(file: &File) -> Vec<String> {
    let mut warnings = Vec::new();
    if !file.damaged.is_empty() {
        let at: Vec<String> = file.damaged.iter().map(|o| format!("${o:04X}")).collect();
        warnings.push(format!(
            "{} block(s) with a checksum that does not match, at {}: BASIC would refuse \
             to load this program, and the listing may hold errors",
            file.damaged.len(),
            at.join(", ")
        ));
    }
    if !file.ended {
        warnings.push(
            "the tape stops before the program's end block: the dump is cut short".to_string(),
        );
    }
    if let Ok(stored) = basic::program(file) {
        if !stored.length_agrees() {
            warnings.push(format!(
                "the header gives {} bytes of program and {} follow",
                stored.declared_length,
                stored.program.len()
            ));
        }
    }
    warnings
}

/// A file name for a program, out of the name on the tape: letters, digits,
/// `-` and `_` as they are, anything else as `_`, and `PROGRAM` for a name
/// that is blank.
fn file_name(file: &File) -> String {
    let name: String = file
        .program
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() {
        "PROGRAM".into()
    } else {
        name
    }
}

/// `stem.bas`, or `stem-2.bas` and so on if an earlier program took it.
fn unique(stem: &str, taken: &mut Vec<String>) -> String {
    let mut candidate = format!("{stem}.bas");
    let mut n = 2;
    while taken.contains(&candidate) {
        candidate = format!("{stem}-{n}.bas");
        n += 1;
    }
    taken.push(candidate.clone());
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;
    use to7_files::k7::{self, Kind};

    /// A tape of tokenised programs, each `10 END`, under the given names;
    /// `protected` names get the `$FE` header instead.
    fn tape(programs: &[(&str, bool)]) -> K7 {
        let mut image = Vec::new();
        for &(name, protected) in programs {
            let program = [0x65, 0xFB, 0x00, 0x0A, 0x80, 0x00, 0x00, 0x00];
            let mut blocks = vec![(Kind::Start, k7::start_block_data(name, "BAS", 0, 0))];
            let mut data = k7::basic_program_blocks(&program);
            if protected {
                data[0][0] = basic::PROTECTED_HEADER;
            }
            blocks.extend(data.into_iter().map(|d| (Kind::Data, d)));
            blocks.push((Kind::End, Vec::new()));
            for (kind, data) in blocks {
                image.extend([k7::FILLER; 10]);
                image.extend(k7::block_bytes(kind, &data));
            }
        }
        k7::parse(&image).expect("a legal image")
    }

    #[test]
    fn one_program_goes_where_asked_or_beside_the_tape() {
        let k7 = tape(&[("HELLO", false)]);
        let outcome = &plan(&k7, Path::new("tapes/hello.k7"), None)[0];
        assert_eq!(outcome.name, "HELLO.BAS");
        let (path, text) = outcome.result.clone().expect("listed");
        assert_eq!(path, Path::new("tapes/hello.bas"));
        assert_eq!(text, "10 END\n");

        let outcome = &plan(
            &k7,
            Path::new("tapes/hello.k7"),
            Some(Path::new("out/x.bas")),
        )[0];
        assert_eq!(outcome.result.as_ref().unwrap().0, Path::new("out/x.bas"));
    }

    /// Several programs: one file each, named after the program, and a name
    /// that comes back twice does not overwrite the first.
    #[test]
    fn several_programs_are_one_file_each_named_after_the_program() {
        let k7 = tape(&[("FIRST", false), ("SECOND", false), ("FIRST", false)]);
        let paths: Vec<PathBuf> = plan(&k7, Path::new("t/tape.k7"), None)
            .into_iter()
            .map(|o| o.result.expect("listed").0)
            .collect();
        assert_eq!(
            paths,
            [
                Path::new("t/FIRST.bas"),
                Path::new("t/SECOND.bas"),
                Path::new("t/FIRST-2.bas")
            ]
        );

        let out = plan(&k7, Path::new("t/tape.k7"), Some(Path::new("listings")));
        assert_eq!(
            out[1].result.as_ref().unwrap().0,
            Path::new("listings/SECOND.bas")
        );
    }

    /// A program that cannot be listed says why and takes no file; the one
    /// beside it is listed all the same.
    #[test]
    fn a_protected_program_is_reported_and_the_others_still_listed() {
        let k7 = tape(&[("SECRET", true), ("OPEN", false)]);
        let outcomes = plan(&k7, Path::new("tape.k7"), None);
        assert_eq!(outcomes[0].result, Err(BasicError::Protected));
        assert_eq!(
            outcomes[1].result.as_ref().unwrap().0,
            Path::new("OPEN.bas")
        );
    }

    /// A damaged block does not stop a listing, and says so.
    #[test]
    fn a_program_with_a_damaged_block_is_listed_with_a_warning() {
        let k7 = tape(&[("HELLO", false)]);
        let mut image = Vec::new();
        for block in &k7.blocks {
            image.extend([k7::FILLER; 10]);
            let mut bytes = block.bytes();
            if block.kind == Kind::Data {
                *bytes.last_mut().unwrap() ^= 0x01;
            }
            image.extend(bytes);
        }
        let damaged = k7::parse(&image).expect("a damaged block is not an error");

        let outcome = &plan(&damaged, Path::new("tape.k7"), None)[0];
        assert!(outcome.result.is_ok());
        assert_eq!(outcome.warnings.len(), 1);
        assert!(outcome.warnings[0].contains("checksum"));
    }

    #[test]
    fn a_name_that_is_not_a_file_name_is_made_into_one() {
        let k7 = tape(&[("A/B C", false), ("", false)]);
        let names: Vec<PathBuf> = plan(&k7, Path::new("tape.k7"), None)
            .into_iter()
            .map(|o| o.result.expect("listed").0)
            .collect();
        assert_eq!(names, [Path::new("A_B_C.bas"), Path::new("PROGRAM.bas")]);
    }
}
