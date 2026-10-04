//! The converters' command line: the tools for people who use the emulator
//! rather than build it.
//!
//! ```sh
//! cargo run -p to7-tools -- wav-to-k7 recording.wav
//! cargo run -p to7-tools -- k7-to-bas tape.k7
//! cargo run -p to7-tools -- bas-to-k7 program.bas
//! cargo run -p to7-tools -- img-to-k7 picture.png
//! ```
//!
//! What the project's own tests are built on — the MAME corpus, the boot
//! comparison, the probes — is `to7-dev-tools`'.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use to7_files::k7;
use to7_tools::{bas_to_k7, img_to_k7, k7_to_bas, wav};

#[derive(Debug, Parser)]
#[command(
    version,
    about = "Converters between the Thomson TO7/70's files and today's"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Writes a BASIC program's text to a `.k7`, as `SAVE"NAME"` would.
    ///
    /// Each line is stored the way typing it at BASIC's prompt would store
    /// it — in line-number order, a repeated number replacing its line, a
    /// number alone deleting it — and the blocks are written as `SAVE`
    /// writes them.
    BasToK7 {
        /// The program's text.
        bas: PathBuf,
        /// Where the `.k7` goes. Defaults to the text's name with `.k7`.
        #[arg(long, short)]
        output: Option<PathBuf>,
        /// The name on the tape, up to eight characters. Defaults to the
        /// file's name in upper case.
        #[arg(long)]
        name: Option<String>,
    },
    /// Writes a picture to a `.k7` that draws it on the screen.
    ///
    /// The picture is cropped from the middle to the screen's shape, scaled
    /// to 320 x 200 and brought down to what the machine can show: two
    /// colours for every eight pixels across. `LOADM"NAME",,R` draws it.
    ImgToK7 {
        /// The picture: PNG, JPEG or WebP.
        image: PathBuf,
        /// Where the `.k7` goes. Defaults to the picture's name with `.k7`.
        #[arg(long, short)]
        output: Option<PathBuf>,
        /// The name on the tape, up to eight characters. Defaults to the
        /// file's name in upper case.
        #[arg(long)]
        name: Option<String>,
    },
    /// Lists the BASIC programs on a `.k7` into `.bas` files.
    ///
    /// One program: the file `--output` names, or the tape's name with
    /// `.bas`. Several: one file per program, named after it, in the
    /// directory `--output` names or beside the tape. A program that cannot
    /// be listed — protected, saved as text — is reported and skipped.
    K7ToBas {
        /// The tape.
        k7: PathBuf,
        /// The `.bas` to write, or with several programs the directory.
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Decodes a recorded cassette, a `.wav`, into a `.k7`.
    ///
    /// The recording is demodulated the way the machine's own reader
    /// demodulates a tape, framed into bytes, and cut to start at the first
    /// block. The blocks are then listed — names, sizes, checksums and the
    /// data itself — so that what the writer put on tape can be read.
    WavToK7 {
        /// The recording.
        wav: PathBuf,
        /// Where the `.k7` goes. Defaults to the recording's name with `.k7`.
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    match Cli::parse().command {
        Command::BasToK7 { bas, output, name } => {
            bas_to_k7_file(&bas, output.as_deref(), name.as_deref())
        }
        Command::ImgToK7 {
            image,
            output,
            name,
        } => img_to_k7_file(&image, output.as_deref(), name.as_deref()),
        Command::K7ToBas { k7, output } => k7_to_bas_files(&k7, output.as_deref()),
        Command::WavToK7 { wav, output } => wav_to_k7(&wav, output.as_deref()),
    }
}

/// Tokenises a program's text and writes it to a `.k7`.
fn bas_to_k7_file(
    input: &Path,
    output: Option<&Path>,
    name: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let output = &output.map_or_else(|| input.with_extension("k7"), Path::to_path_buf);
    let name = match name {
        Some(name) => bas_to_k7::checked_name(name)?,
        None => bas_to_k7::default_name(input),
    };
    let source = std::fs::read_to_string(input).map_err(|e| format!("{}: {e}", input.display()))?;
    let program =
        to7_files::basic::tokenise(&source).map_err(|e| format!("{}: {e}", input.display()))?;
    let image = to7_files::basic::save(&name, &program);
    std::fs::write(output, &image).map_err(|e| format!("{}: {e}", output.display()))?;

    let lines = to7_files::basic::detokenise(&program)
        .map(|text| text.lines().count())
        .unwrap_or_default();
    println!(
        "{name}.BAS: {lines} line(s), {} bytes of program, {} data block(s) -> {}",
        program.len(),
        to7_files::k7::basic_program_blocks(&program).len(),
        output.display()
    );
    Ok(())
}

/// Brings a picture down to what the screen can show, and writes the tape
/// that draws it.
fn img_to_k7_file(
    input: &Path,
    output: Option<&Path>,
    name: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let output = &output.map_or_else(|| input.with_extension("k7"), Path::to_path_buf);
    // The name goes under the same rule as a BASIC program's, because it is
    // the same field on the tape and the same thing to type at the prompt.
    let name = match name {
        Some(name) => bas_to_k7::checked_name(name)?,
        None => bas_to_k7::default_name(input),
    };
    let picture = image::open(input)
        .map_err(|e| format!("{}: {e}", input.display()))?
        .to_rgb8();
    let (width, height) = picture.dimensions();

    let pages = img_to_k7::encode_picture(&img_to_k7::fitted(&picture));
    let tape = img_to_k7::tape(&name, &pages);
    std::fs::write(output, &tape).map_err(|e| format!("{}: {e}", output.display()))?;

    println!(
        "{name}.BIN: {width}x{height} -> {}x{}, {} bytes of tape -> {}",
        to7_core::video::WIDTH,
        to7_core::video::HEIGHT,
        tape.len(),
        output.display()
    );
    // A tape has no directory, so the name is the only way to ask for it, and
    // the two commas are what a reader of this line will get wrong first.
    println!("draw it with: LOADM\"{name}\",,R");
    Ok(())
}

/// Lists the programs on a tape into `.bas` files, and says what became of
/// each.
///
/// Fails if nothing could be written; a tape with one program that cannot
/// be listed and another that can is a success, with the first reported.
fn k7_to_bas_files(input: &Path, output: Option<&Path>) -> Result<(), Box<dyn std::error::Error>> {
    let k7 = to7_files::k7::load(input)?;
    if k7.leading > 0 {
        println!(
            "{}: {} byte(s) before the leader, skipped",
            input.display(),
            k7.leading
        );
    }
    if k7.irregular_filler > 0 {
        println!(
            "{}: {} filler byte(s) other than $FF, taken for filler",
            input.display(),
            k7.irregular_filler
        );
    }
    if !k7.raw.is_empty() {
        println!(
            "{}: {} byte(s) that are not blocks, which no BASIC program is in",
            input.display(),
            k7.raw_bytes()
        );
    }
    let outcomes = k7_to_bas::plan(&k7, input, output);
    if outcomes.is_empty() {
        return Err(format!("{}: no program on the tape", input.display()).into());
    }
    if outcomes.len() > 1 {
        if let Some(directory) = output {
            std::fs::create_dir_all(directory)
                .map_err(|e| format!("{}: {e}", directory.display()))?;
        }
    }
    let mut written = 0;
    for outcome in &outcomes {
        match &outcome.result {
            Ok((path, text)) => {
                std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
                println!(
                    "{}: {} line(s) -> {}",
                    outcome.name,
                    text.lines().count(),
                    path.display()
                );
                written += 1;
            }
            Err(e) => println!("{}: skipped, {e}", outcome.name),
        }
        for warning in &outcome.warnings {
            println!("  warning: {warning}");
        }
    }
    if written == 0 {
        return Err(format!("{}: no program could be listed", input.display()).into());
    }
    Ok(())
}

/// Decodes a recording into a `.k7`, writes it, and lists what is in it.
///
/// The file is written before it is checked, on purpose: a recording that
/// decodes into something the parser refuses is exactly the case where the
/// bytes are worth looking at.
fn wav_to_k7(input: &Path, output: Option<&Path>) -> Result<(), Box<dyn std::error::Error>> {
    let output = &output.map_or_else(|| input.with_extension("k7"), Path::to_path_buf);
    let (samples, rate) = wav::read(input)?;
    let decoded = wav::decode(&samples, rate);
    println!(
        "{}: {} samples at {rate} Hz, {} transitions",
        input.display(),
        samples.len(),
        decoded.crossings
    );
    println!(
        "  {} bytes decoded, {} false start(s)",
        decoded.bytes.len(),
        decoded.framing_errors
    );

    let file = k7::trimmed_to_first_block(&decoded.bytes).ok_or_else(|| {
        format!(
            "{}: no block in the recording — no `$01 $3C` behind five `$FF`",
            input.display()
        )
    })?;
    std::fs::write(output, file).map_err(|e| format!("{}: {e}", output.display()))?;
    println!(
        "  wrote {} ({} bytes, {} before the first block dropped)",
        output.display(),
        file.len(),
        decoded.bytes.len() - file.len()
    );

    let k7 = to7_files::k7::parse(file).map_err(|e| format!("{}: {e}", output.display()))?;
    for block in &k7.blocks {
        println!(
            "  ${:04X}  {:?}  {} byte(s), checksum ${:02X}, {} filler",
            block.offset,
            block.kind,
            block.data.len(),
            block.checksum,
            block.filler
        );
        for (row, chunk) in block.data.chunks(16).enumerate() {
            let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02X}")).collect();
            let text: String = chunk
                .iter()
                .map(|&b| {
                    if (0x20..0x7F).contains(&b) {
                        b as char
                    } else {
                        '.'
                    }
                })
                .collect();
            println!("      {:04X}  {:<48}  {text}", row * 16, hex.join(" "));
        }
    }
    for program in k7.programs() {
        println!(
            "  program {}.{}: type ${:02X}, mode ${:02X}",
            program.name, program.extension, program.file_type, program.mode
        );
    }
    for run in &k7.raw {
        println!(
            "  ${:04X}  {} byte(s) that are not a block, kept as they are",
            run.offset,
            run.bytes.len()
        );
    }
    Ok(())
}
