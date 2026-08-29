//! The corpus pipeline's command line.
//!
//! Two pipelines share it. The corpus:
//!
//! ```sh
//! cargo run -p to7-tools -- generate --out-dir work
//! MAME_HOME=~/Games/mame work/run-mame.sh
//! cargo run -p to7-tools -- harvest --work-dir work --corpus-dir corpus
//! ```
//!
//! and the boot comparison, which is the progress meter for the emulator
//! itself:
//!
//! ```sh
//! cargo run -p to7-tools -- boot-script --out-dir work
//! MAME_HOME=~/Games/mame work/run-boot.sh
//! cargo run -p to7-tools -- boot
//! ```

use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use to7_tools::compare::{Divergence, MINIMUM_CYCLES_PER_INSTRUCTION};
use to7_tools::{batch, boot, corpus, coverage, harvest};

#[derive(Debug, Parser)]
#[command(about = "Generate and harvest the MAME-derived 6809 test corpus")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Writes one debugger script, manifest and assembly source per batch,
    /// plus the shell script that runs MAME over all of them.
    Generate {
        /// Where the files go. MAME writes its traces here too.
        #[arg(long, default_value = "work")]
        out_dir: PathBuf,
        /// The PRNG seed. Changing it changes the corpus.
        #[arg(long, default_value_t = 0x0D15_EA5E)]
        seed: u64,
        /// How many cases to generate for each opcode.
        #[arg(long, default_value_t = 32)]
        cases_per_op: u32,
    },
    /// Turns the traces and their manifests into corpus JSON.
    Harvest {
        #[arg(long, default_value = "work")]
        work_dir: PathBuf,
        #[arg(long, default_value = "corpus")]
        corpus_dir: PathBuf,
    },
    /// Writes the debugger script that captures MAME's boot trace, and the
    /// shell script that runs it.
    BootScript {
        /// Where the scripts go. MAME writes the trace here too.
        #[arg(long, default_value = "work")]
        out_dir: PathBuf,
        /// How long to let the machine run, as MAME's `gtime` counts it.
        ///
        /// Named after the command and not after a unit: `gtime 500` produces
        /// a capture ending at 1 280 008 cycles, which is not the 500 000 that
        /// 500 milliseconds at 1 MHz would be, and this project does not
        /// interpret the difference. **A capture is identified by the cycle
        /// count it ends at**, which its last line carries.
        ///
        /// The default reproduces the committed boot score: 312 287
        /// instructions, 24 MB. Raise it when there is something past that
        /// worth comparing.
        #[arg(long, default_value_t = boot::DEFAULT_GTIME)]
        gtime: boot::Gtime,
    },
    /// Writes the two debugger scripts that capture a window of the boot,
    /// starting where the last capture stopped.
    WindowScript {
        /// Where the scripts go. MAME writes the trace here too.
        #[arg(long, default_value = "work")]
        out_dir: PathBuf,
        /// How far to run before saving the window's starting point, as
        /// MAME's `gtime` counts it. The default reaches the cycle we are
        /// verified through.
        #[arg(long, default_value_t = boot::DEFAULT_GTIME)]
        start: boot::Gtime,
        /// How much to trace from there. 100 is about 40 000 instructions.
        #[arg(long, default_value_t = 100)]
        length: boot::Gtime,
    },
    /// Runs our machine from reset, lines it up with a window of MAME's trace,
    /// and compares from there.
    Window {
        /// MAME's window trace, as `run-window.sh` leaves it.
        #[arg(long, default_value = "work/window.tr")]
        trace: PathBuf,
        #[arg(long, default_value = "roms/to770.zip")]
        romset: PathBuf,
        /// The cycle we are verified through. A window starting past it is
        /// refused, because it would leave a stretch nobody checked.
        #[arg(long, default_value_t = boot::VERIFIED_THROUGH_CYCLE)]
        verified_through: u64,
    },
    /// Runs the stand-in machine against MAME's boot trace and reports how
    /// many instructions agree.
    Boot {
        /// MAME's trace, as `run-boot.sh` leaves it.
        #[arg(long, default_value = "work/boot.tr")]
        trace: PathBuf,
        /// The MAME romset zip holding the monitor and the MC6846's ROM.
        #[arg(long, default_value = "roms/to770.zip")]
        romset: PathBuf,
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
        Command::Generate {
            out_dir,
            seed,
            cases_per_op,
        } => generate(&out_dir, seed, cases_per_op),
        Command::Harvest {
            work_dir,
            corpus_dir,
        } => run_harvest(&work_dir, &corpus_dir),
        Command::BootScript { out_dir, gtime } => boot_script(&out_dir, gtime),
        Command::WindowScript {
            out_dir,
            start,
            length,
        } => window_script(&out_dir, start, length),
        Command::Window {
            trace,
            romset,
            verified_through,
        } => run_window(&trace, &romset, verified_through),
        Command::Boot { trace, romset } => run_boot(&trace, &romset),
    }
}

fn generate(
    out_dir: &Path,
    seed: u64,
    cases_per_op: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out_dir)?;
    // MAME resolves the trace path against its own working directory, which is
    // not ours: an absolute path is what makes a run reproducible from
    // anywhere.
    let absolute = std::path::absolute(out_dir)?;
    let trace_dir = absolute.to_str().ok_or("the output path is not UTF-8")?;

    let batches = batch::sweep(seed, cases_per_op, trace_dir)?;

    for b in &batches {
        write(&out_dir.join(format!("{}.asm", b.name)), &b.source)?;
        write(&out_dir.join(format!("{}.dbg", b.name)), &b.script)?;
        write(
            &out_dir.join(format!("{}.manifest.json", b.name)),
            &format!("{}\n", serde_json::to_string_pretty(&b.manifest)?),
        )?;
    }

    let runner = out_dir.join("run-mame.sh");
    write(&runner, &runner_script(&batches, trace_dir))?;
    std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755))?;

    let total: usize = batches.iter().map(|b| b.manifest.cases.len()).sum();
    println!("{total} cases in {} batches", batches.len());
    for (group, n) in batch::coverage(&batches) {
        println!("  {:<12} {n:>5}", group.dir());
    }
    println!("next: {}", runner.display());
    Ok(())
}

/// The shell script that runs MAME once per batch.
///
/// It stops at the first batch that produces no trace rather than carrying on
/// and leaving the harvester to discover the gap later.
fn runner_script(batches: &[batch::Batch], trace_dir: &str) -> String {
    let mut s = String::from(
        "#!/bin/sh\n\
         # Generated by to7-tools. Do not edit.\n\
         #\n\
         # Runs MAME once per batch. Each run quits by itself: the debugger script\n\
         # breaks on the halt instruction the last trampoline points at, and a\n\
         # watchpoint stops it early if the PC ever leaves base RAM.\n\
         #\n\
         # MAME must find the `to770` romset on its rompath, so MAME_HOME should be\n\
         # the directory holding mame.ini.\n\
         set -e\n\
         MAME=${MAME:-mame}\n\
         MAME_HOME=${MAME_HOME:-.}\n\
         cd \"$MAME_HOME\"\n\n",
    );
    for b in batches {
        let name = &b.name;
        let _ = write!(
            s,
            "echo \"{name}\"\n\
             rm -f {trace_dir}/{name}.trace\n\
             \"$MAME\" to770 -window -debug -video none -sound none -nothrottle \\\n\
                 -debugscript {trace_dir}/{name}.dbg\n\
             test -s {trace_dir}/{name}.trace || {{ echo \"{name}: no trace\" >&2; exit 1; }}\n\n"
        );
    }
    s
}

fn run_harvest(work_dir: &Path, corpus_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let harvested = harvest::all(work_dir)?;

    for report in &harvested.batches {
        println!(
            "{:<10} {:>5} lines  {:>5} cases  {:>3} discarded",
            report.batch, report.lines, report.cases, report.discards
        );
        for discard in &report.details {
            println!("    {discard}");
        }
    }

    let written = corpus::write_tree(corpus_dir, &harvested.cases)?;
    println!("\n{} cases in {} files", harvested.cases.len(), written);

    // Correctness is checked everywhere else in this pipeline. This is the one
    // measure of *richness* -- the `CLR` incident produced a corpus in which
    // every case was correct and a long tail of them tested almost nothing.
    println!("\ncoverage:\n{}", harvested.coverage);
    if let Err(reasons) = coverage::check(&harvested.coverage) {
        return Err(format!("the corpus is thinner than it should be:\n  {reasons}").into());
    }

    // The expected discard count is zero, and a non-zero one is a fact about
    // the machine rather than noise to absorb. Say so with an exit code.
    let discards: usize = harvested.batches.iter().map(|b| b.discards).sum();
    if discards == 0 {
        Ok(())
    } else {
        Err(format!("{discards} case(s) discarded").into())
    }
}

/// Writes the boot capture's two scripts.
fn boot_script(out_dir: &Path, gtime: boot::Gtime) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out_dir)?;
    // MAME resolves both paths against its own working directory, which is not
    // ours: absolute paths are what make the capture reproducible.
    let absolute = std::path::absolute(out_dir)?;
    let dir = absolute.to_str().ok_or("the output path is not UTF-8")?;
    let trace_file = format!("{dir}/boot.tr");
    let script_file = format!("{dir}/boot.dbg");

    write(
        Path::new(&script_file),
        &boot::debugscript(&trace_file, gtime),
    )?;
    let runner = out_dir.join("run-boot.sh");
    write(&runner, &boot::runner_script(&script_file, &trace_file))?;
    std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755))?;

    println!("gtime {gtime}, traced to {trace_file}");
    println!("next: {}", runner.display());
    Ok(())
}

/// Writes a window capture's two debugger scripts and their runner.
fn window_script(
    out_dir: &Path,
    start: boot::Gtime,
    length: boot::Gtime,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out_dir)?;
    let absolute = std::path::absolute(out_dir)?;
    let dir = absolute.to_str().ok_or("the output path is not UTF-8")?;
    let trace_file = format!("{dir}/window.tr");
    let save_script = format!("{dir}/window-save.dbg");
    let trace_script = format!("{dir}/window-trace.dbg");

    let (save, trace) = boot::window_scripts(&trace_file, start, length);
    write(Path::new(&save_script), &save)?;
    write(Path::new(&trace_script), &trace)?;

    let runner = out_dir.join("run-window.sh");
    write(
        &runner,
        &boot::window_runner(&save_script, &trace_script, &trace_file),
    )?;
    std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755))?;

    println!("window: gtime {start} to reach the start, then {length} traced");
    println!("next: {}", runner.display());
    Ok(())
}

/// Aligns a window against our machine and prints the report.
fn run_window(
    trace: &Path,
    romset: &Path,
    verified_through: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    let run = boot::compare_window_against(romset, trace, verified_through)?;
    println!(
        "window: cycles {} to {}, aligned ({} cycles of reload drift)",
        run.window.start, run.window.end, run.window.skew
    );
    print!("{}", run.window.outcome.report());
    if let Some(trap) = run.trap {
        println!("\nour machine trapped: {trap:?}");
    }
    if run.stalled {
        println!(
            "\nour machine stopped fetching: a CWAI or a SYNC waiting for an interrupt \
             nothing on this machine can raise"
        );
    }
    if let Some(rate) = run.window.outcome.implausible_cycle_rate() {
        return Err(format!(
            "{rate:.2} cycles per instruction, and no 6809 averages under \
             {MINIMUM_CYCLES_PER_INSTRUCTION}"
        )
        .into());
    }

    // The high-water mark only moves when the window agreed all the way
    // through, and it only ever moves *forward*: a window that ended before
    // the mark proved something already proved.
    match run.window.outcome.divergence {
        Divergence::ReferenceExhausted if run.window.end > verified_through => println!(
            "\nverified through cycle {} — raise VERIFIED_THROUGH_CYCLE to it",
            run.window.end
        ),
        Divergence::ReferenceExhausted => println!(
            "\nthe window agreed all through and ended at cycle {}, inside ground \
             already verified: the mark stays at {verified_through}",
            run.window.end
        ),
        _ => println!("\nthe high-water mark does not move: the window diverged"),
    }
    Ok(())
}

/// Runs the comparison and prints the report.
fn run_boot(trace: &Path, romset: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let run = boot::compare_against(romset, trace)?;
    print!("{}", run.outcome.report());
    if let Some(trap) = run.trap {
        println!("\nour machine trapped: {trap:?}");
    }
    if run.stalled {
        println!(
            "\nour machine stopped fetching: a CWAI or a SYNC waiting for an interrupt \
             nothing on this machine can raise"
        );
    }

    // One division, no false positives: no 6809 instruction costs fewer than
    // two cycles, so a lower mean means something is miscounting rather than
    // that the machine is fast.
    if let Some(rate) = run.outcome.implausible_cycle_rate() {
        return Err(format!(
            "{rate:.2} cycles per instruction, and no 6809 averages under \
             {MINIMUM_CYCLES_PER_INSTRUCTION}: the two traces are not one line per \
             instruction, or a cycle field is being read from the wrong place"
        )
        .into());
    }
    Ok(())
}

fn write(path: &Path, contents: &str) -> std::io::Result<()> {
    std::fs::write(path, contents)
}
