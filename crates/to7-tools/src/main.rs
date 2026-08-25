//! The corpus pipeline's command line.
//!
//! ```sh
//! cargo run -p to7-tools -- generate --out-dir work
//! mame to770 -window -debug -debugscript work/batch-00.dbg
//! cargo run -p to7-tools -- harvest \
//!     --trace work/batch-00.trace \
//!     --manifest work/batch-00.manifest.json \
//!     --out corpus/smoke.json
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use to7_tools::{batch, harvest};

#[derive(Debug, Parser)]
#[command(about = "Generate and harvest the MAME-derived 6809 test corpus")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Writes the debugger script, the manifest and the assembly source.
    Generate {
        /// Where the three files go. MAME writes its trace here too.
        #[arg(long, default_value = "work")]
        out_dir: PathBuf,
        /// The PRNG seed. Changing it changes the corpus.
        #[arg(long, default_value_t = 0x0D15_EA5E)]
        seed: u64,
    },
    /// Turns a trace and its manifest into corpus JSON.
    Harvest {
        #[arg(long)]
        trace: PathBuf,
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        out: PathBuf,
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
        Command::Generate { out_dir, seed } => generate(&out_dir, seed),
        Command::Harvest {
            trace,
            manifest,
            out,
        } => run_harvest(&trace, &manifest, &out),
    }
}

fn generate(out_dir: &Path, seed: u64) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out_dir)?;
    // MAME resolves the trace path against its own working directory, which is
    // not ours: an absolute path is what makes the run reproducible from
    // anywhere.
    let trace_path = std::path::absolute(out_dir.join("batch-00.trace"))?;
    let trace_path = trace_path.to_str().ok_or("the output path is not UTF-8")?;

    let batch = batch::smoke(seed, trace_path)?;

    write(&out_dir.join("batch-00.asm"), &batch.source)?;
    write(&out_dir.join("batch-00.dbg"), &batch.script)?;
    write(
        &out_dir.join("batch-00.manifest.json"),
        &format!("{}\n", serde_json::to_string_pretty(&batch.manifest)?),
    )?;

    println!("{} cases", batch.manifest.cases.len());
    println!(
        "next: mame to770 -window -debug -debugscript {}",
        out_dir.join("batch-00.dbg").display()
    );
    Ok(())
}

fn run_harvest(
    trace: &Path,
    manifest: &Path,
    out: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let manifest: batch::Manifest = serde_json::from_str(&std::fs::read_to_string(manifest)?)?;
    let lines = harvest::parse(&std::fs::read_to_string(trace)?)?;
    let harvested = harvest::harvest(&lines, &manifest);

    println!("{} trace lines", lines.len());
    println!("{} cases", harvested.cases.len());
    println!("{} discarded", harvested.discards.len());
    for discard in &harvested.discards {
        println!("  {discard}");
    }

    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write(out, &to7_tools::corpus::to_json(&harvested.cases))?;
    println!("wrote {}", out.display());

    // The expected discard count is zero, and a non-zero one is a fact about
    // the machine rather than noise to absorb. Say so with an exit code.
    if harvested.discards.is_empty() {
        Ok(())
    } else {
        Err(format!("{} case(s) discarded", harvested.discards.len()).into())
    }
}

fn write(path: &Path, contents: &str) -> std::io::Result<()> {
    std::fs::write(path, contents)
}
