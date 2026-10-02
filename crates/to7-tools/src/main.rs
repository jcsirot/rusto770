//! The corpus pipeline's command line.
//!
//! Four pipelines share it. The corpus:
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
//!
//! The screen is a third, and shares the same oracle — 16 KB of video RAM
//! against MAME's, and the picture behind it:
//!
//! ```sh
//! cargo run -p to7-tools -- video-settle          # when does the screen settle?
//! cargo run -p to7-tools -- video-script --out-dir work
//! MAME_HOME=~/Games/mame work/run-video.sh
//! cargo run -p to7-tools -- video
//! ```
//!
//! And the probes are a fourth, the only one where the program under both
//! emulators is ours rather than the monitor's:
//!
//! ```sh
//! cargo run -p to7-tools -- probe-script --out-dir work
//! MAME_HOME=~/Games/mame work/run-probe-init-edges.sh
//! MAME_HOME=~/Games/mame work/run-probe-firq-edges.sh
//! cargo run -p to7-tools -- probe
//! ```

use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};

use to7_files::{k7, romset};
use to7_tools::compare::{Divergence, MINIMUM_CYCLES_PER_INSTRUCTION};
use to7_tools::config::{Configuration, Fingerprint};
use to7_tools::{
    bas_to_k7, batch, boot, control, corpus, coverage, harvest, img_to_k7, k7_to_bas, pen, probe,
    video, wav,
};

#[derive(Debug, Parser)]
#[command(about = "The MAME-derived corpus, the boot comparison, and the screen")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// Which of the two sweeps `generate` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Sweep {
    /// Both: the 13 `batch-NN` and the `control-NN`.
    All,
    /// The opcodes whose `PC` continues linearly.
    Linear,
    /// Branches, jumps, calls and returns.
    Control,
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
        /// Which sweep to generate. `control` writes only the `control-NN`
        /// batches and leaves the others' files alone, which is how the
        /// control corpus is added without running MAME on the rest again.
        #[arg(long, value_enum, default_value_t = Sweep::All)]
        sweep: Sweep,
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
        /// The cartridge image to put in the slot, an `.m7` file. An empty
        /// slot — no `--cartridge` — is the machine every milestone before
        /// the fourth measured, and its artefacts keep their old names.
        #[arg(long)]
        cartridge: Option<PathBuf>,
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
        /// The cartridge image to put in the slot, an `.m7` file. An empty
        /// slot — no `--cartridge` — is the machine every milestone before
        /// the fourth measured, and its artefacts keep their old names.
        #[arg(long)]
        cartridge: Option<PathBuf>,
    },
    /// Runs our machine from reset, lines it up with a window of MAME's trace,
    /// and compares from there.
    Window {
        /// MAME's window trace, as `run-window.sh` leaves it. Defaults to the
        /// one this configuration's scripts write.
        #[arg(long)]
        trace: Option<PathBuf>,
        #[arg(long, default_value = "roms/to770.zip")]
        romset: PathBuf,
        /// The cycle we are verified through. A window starting past it is
        /// refused, because it would leave a stretch nobody checked.
        #[arg(long, default_value_t = boot::VERIFIED_THROUGH_CYCLE)]
        verified_through: u64,
        /// The cartridge image to put in the slot, an `.m7` file. An empty
        /// slot — no `--cartridge` — is the machine every milestone before
        /// the fourth measured, and its artefacts keep their old names.
        #[arg(long)]
        cartridge: Option<PathBuf>,
    },
    /// Writes the debugger script that dumps both video pages out of MAME,
    /// and the shell script that runs it.
    VideoScript {
        /// Where the scripts go. MAME writes the dumps here too.
        #[arg(long, default_value = "work")]
        out_dir: PathBuf,
        /// How long to let the machine run before dumping, as MAME's `gtime`
        /// counts it. Pick it with `video-settle`, which says when video RAM
        /// stops changing; the default is the one that was picked that way.
        #[arg(long, default_value_t = video::DEFAULT_GTIME)]
        gtime: boot::Gtime,
        /// The cartridge image to put in the slot, an `.m7` file. An empty
        /// slot — no `--cartridge` — is the machine every milestone before
        /// the fourth measured, and its artefacts keep their old names.
        #[arg(long)]
        cartridge: Option<PathBuf>,
        /// A key to hold down from reset, by name — `1`, `e`, `shift`. May be
        /// given more than once. A run with a key held is a different
        /// configuration: its artefacts are named apart and a capture taken
        /// with a different key held is refused rather than compared.
        #[arg(long)]
        hold: Vec<String>,
        /// Where to start measuring from, as a hexadecimal address: the
        /// machine runs to this `PC`, and the capture is taken a fixed number
        /// of cycles later. For a run with a key held this is what makes the
        /// two machines comparable at all — the anchor is an address only
        /// reached once the key has been seen, so whenever the human pressed
        /// it, both sides dump the same distance past the same event.
        #[arg(long, value_parser = parse_address)]
        anchor: Option<u16>,
    },
    /// Runs our machine alone and reports when video RAM stops changing.
    ///
    /// No MAME and no trace: this is what chooses the cycle a capture is taken
    /// at, instead of guessing one and finding out after a MAME run.
    VideoSettle {
        #[arg(long, default_value = "roms/to770.zip")]
        romset: PathBuf,
        /// How far to run, in cycles on MAME's counter.
        #[arg(long, default_value_t = 4_000_000)]
        until: u64,
        /// How often to look at video RAM.
        #[arg(long, default_value_t = 100_000)]
        every: u64,
        /// The cartridge image to put in the slot, an `.m7` file. An empty
        /// slot — no `--cartridge` — is the machine every milestone before
        /// the fourth measured, and its artefacts keep their old names.
        #[arg(long)]
        cartridge: Option<PathBuf>,
        /// A key to hold down from reset, by name — `1`, `e`, `shift`. May be
        /// given more than once. A run with a key held is a different
        /// configuration: its artefacts are named apart and a capture taken
        /// with a different key held is refused rather than compared.
        #[arg(long)]
        hold: Vec<String>,
    },
    /// Compares our video RAM against MAME's dumps and renders the screen.
    Video {
        #[arg(long, default_value = "roms/to770.zip")]
        romset: PathBuf,
        /// Where `run-video.sh` left MAME's dumps.
        #[arg(long, default_value = "work")]
        dumps_dir: PathBuf,
        /// Render at this cycle instead of the captured one. Skips the
        /// comparison: there is nothing to compare against at a cycle MAME
        /// was not stopped at.
        #[arg(long)]
        at_cycle: Option<u64>,
        /// Where the rendered screen goes.
        #[arg(long, default_value = "work/screen.png")]
        png: PathBuf,
        /// The cartridge image to put in the slot, an `.m7` file. An empty
        /// slot — no `--cartridge` — is the machine every milestone before
        /// the fourth measured, and its artefacts keep their old names.
        #[arg(long)]
        cartridge: Option<PathBuf>,
        /// A key to hold down from reset, by name — `1`, `e`, `shift`. May be
        /// given more than once. A run with a key held is a different
        /// configuration: its artefacts are named apart and a capture taken
        /// with a different key held is refused rather than compared.
        #[arg(long)]
        hold: Vec<String>,
    },
    /// Writes the debugger script that runs a probe under MAME, and the shell
    /// script that runs it.
    ///
    /// No `--cartridge`: the monitor never runs and no probe reads the slot,
    /// so a probe has no configuration. See `to7_tools::probe`.
    ProbeScript {
        /// Where the scripts go. MAME writes the dump here too.
        #[arg(long, default_value = "work")]
        out_dir: PathBuf,
        /// Which probe, or every one of them.
        #[arg(long)]
        probe: Option<String>,
    },
    /// Runs a probe on our machine and compares it against MAME's dump.
    Probe {
        #[arg(long, default_value = "roms/to770.zip")]
        romset: PathBuf,
        /// Where `run-probe-<name>.sh` left MAME's dump.
        #[arg(long, default_value = "work")]
        dumps_dir: PathBuf,
        /// Which probe, or every one of them.
        #[arg(long)]
        probe: Option<String>,
    },
    /// Points the light pen at the running machine and reports what the
    /// monitor did about it.
    ///
    /// No MAME and no comparison: an observation of our own machine, which is
    /// the only way to find out what a ROM nobody here wrote does when a pen
    /// is pointed at it.
    Pen(PenOptions),
    /// Decodes a recorded cassette, a `.wav`, into a `.k7`.
    ///
    /// The recording is demodulated the way the machine's own reader
    /// demodulates a tape, framed into bytes, and cut to start at the first
    /// block. The blocks are then listed — names, sizes, checksums and the
    /// data itself — so that what the writer put on tape can be read.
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
    WavToK7 {
        /// The recording.
        wav: PathBuf,
        /// Where the `.k7` goes. Defaults to the recording's name with `.k7`.
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Runs the stand-in machine against MAME's boot trace and reports how
    /// many instructions agree.
    Boot {
        /// MAME's trace, as `run-boot.sh` leaves it. Defaults to the one this
        /// configuration's scripts write.
        #[arg(long)]
        trace: Option<PathBuf>,
        /// The MAME romset zip holding the monitor and the MC6846's ROM.
        #[arg(long, default_value = "roms/to770.zip")]
        romset: PathBuf,
        /// The cartridge image to put in the slot, an `.m7` file. An empty
        /// slot — no `--cartridge` — is the machine every milestone before
        /// the fourth measured, and its artefacts keep their old names.
        #[arg(long)]
        cartridge: Option<PathBuf>,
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

/// One arm per subcommand, each a call. It passed a hundred lines when
/// `img-to-k7` was added, and cutting it in two would only mean choosing
/// which half of an alphabetical list to look in.
#[allow(clippy::too_many_lines)]
fn run() -> Result<(), Box<dyn std::error::Error>> {
    match Cli::parse().command {
        Command::Generate {
            out_dir,
            seed,
            cases_per_op,
            sweep,
        } => generate(&out_dir, seed, cases_per_op, sweep),
        Command::Harvest {
            work_dir,
            corpus_dir,
        } => run_harvest(&work_dir, &corpus_dir),
        Command::BootScript {
            out_dir,
            gtime,
            cartridge,
        } => boot_script(&out_dir, gtime, &configuration(cartridge.as_deref(), &[])?),
        Command::WindowScript {
            out_dir,
            start,
            length,
            cartridge,
        } => window_script(
            &out_dir,
            start,
            length,
            &configuration(cartridge.as_deref(), &[])?,
        ),
        Command::Window {
            trace,
            romset,
            verified_through,
            cartridge,
        } => {
            let config = configuration(cartridge.as_deref(), &[])?;
            let trace = trace
                .unwrap_or_else(|| PathBuf::from(format!("work/{}.tr", config.artefact("window"))));
            run_window(&trace, &romset, verified_through, &config)
        }
        Command::VideoScript {
            out_dir,
            gtime,
            cartridge,
            hold,
            anchor,
        } => video_script(
            &out_dir,
            gtime,
            anchor,
            &configuration(cartridge.as_deref(), &hold)?,
        ),
        Command::VideoSettle {
            romset,
            until,
            every,
            cartridge,
            hold,
        } => video_settle(
            &romset,
            until,
            every,
            &configuration(cartridge.as_deref(), &hold)?,
        ),
        Command::Video {
            romset,
            dumps_dir,
            at_cycle,
            png,
            cartridge,
            hold,
        } => run_video(
            &romset,
            &dumps_dir,
            at_cycle,
            &png,
            &configuration(cartridge.as_deref(), &hold)?,
        ),
        Command::ProbeScript { out_dir, probe } => probe_script(&out_dir, probe.as_deref()),
        Command::Probe {
            romset,
            dumps_dir,
            probe,
        } => run_probes(&romset, &dumps_dir, probe.as_deref()),
        Command::Pen(options) => point_the_pen(&options),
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
        Command::Boot {
            trace,
            romset,
            cartridge,
        } => {
            let config = configuration(cartridge.as_deref(), &[])?;
            let trace = trace
                .unwrap_or_else(|| PathBuf::from(format!("work/{}.tr", config.artefact("boot"))));
            run_boot(&trace, &romset, &config)
        }
    }
}

/// Reads the image `--cartridge` names and the keys `--hold` names.
fn configuration(
    path: Option<&Path>,
    held: &[String],
) -> Result<Configuration, Box<dyn std::error::Error>> {
    let config = Configuration::of(path, held)?;
    println!("configuration: {}", config.fingerprint().describe());
    Ok(config)
}

fn generate(
    out_dir: &Path,
    seed: u64,
    cases_per_op: u32,
    which: Sweep,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out_dir)?;
    // MAME resolves the trace path against its own working directory, which is
    // not ours: an absolute path is what makes a run reproducible from
    // anywhere.
    let absolute = std::path::absolute(out_dir)?;
    let trace_dir = absolute.to_str().ok_or("the output path is not UTF-8")?;

    // Only the selected sweeps are regenerated, and only theirs are cleared:
    // what an earlier run left under the same prefix would otherwise be
    // harvested along with the new batches.
    let mut batches = Vec::new();
    if which != Sweep::Control {
        batch::remove_stale(out_dir, "batch")?;
        batches.extend(batch::sweep(seed, cases_per_op, trace_dir)?);
    }
    if which != Sweep::Linear {
        batch::remove_stale(out_dir, "control")?;
        batches.extend(control::sweep(seed, cases_per_op, trace_dir)?);
    }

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

    // `write_tree` rebuilds every group directory from what was harvested, so a
    // `work/` holding only one sweep would delete the other's corpus. Refuse
    // before anything is touched.
    let missing = harvest::missing_opcodes(&harvested.cases);
    if !missing.is_empty() {
        return Err(format!(
            "the traces in {} do not cover the whole sweep, and writing the corpus would \
             delete what they lack. No case harvested for: {}",
            work_dir.display(),
            missing.join(" ")
        )
        .into());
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

    // The same for the control sweep: a branch that is never taken is a green
    // sweep that tests half of what it claims.
    let branches = coverage::measure_branches(&harvested.cases);
    if !branches.paths.is_empty() {
        println!("\nbranches:\n{branches}");
        if let Err(reasons) = coverage::check_branches(&branches) {
            return Err(format!("a branch is not exercised both ways:\n  {reasons}").into());
        }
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
fn boot_script(
    out_dir: &Path,
    gtime: boot::Gtime,
    config: &Configuration,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out_dir)?;
    // MAME resolves both paths against its own working directory, which is not
    // ours: absolute paths are what make the capture reproducible.
    let absolute = std::path::absolute(out_dir)?;
    let dir = absolute.to_str().ok_or("the output path is not UTF-8")?;
    let trace_file = format!("{dir}/{}.tr", config.artefact("boot"));
    let script_file = format!("{dir}/{}.dbg", config.artefact("boot"));
    let cart = cartridge_path(config)?;

    write(
        Path::new(&script_file),
        &boot::debugscript(&trace_file, gtime),
    )?;
    let runner = out_dir.join(format!("run-{}.sh", config.artefact("boot")));
    write(
        &runner,
        &boot::runner_script(&script_file, &trace_file, cart.as_deref()),
    )?;
    std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755))?;
    // Beside the capture, and before it: MAME's trace cannot say what machine
    // produced it, so this is what stops it being compared against another.
    let sidecar = Fingerprint::sidecar_of(Path::new(&trace_file));
    config.fingerprint().write(&sidecar)?;

    println!("gtime {gtime}, traced to {trace_file}");
    println!("configuration recorded in {}", sidecar.display());
    println!("next: {}", runner.display());
    Ok(())
}

/// The cartridge image's absolute path, for MAME's command line.
///
/// MAME resolves it against `MAME_HOME`, which is not our working directory,
/// so a relative path would either miss or find the wrong file.
fn cartridge_path(config: &Configuration) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let Some(image) = &config.cartridge else {
        return Ok(None);
    };
    let absolute = std::path::absolute(&image.path)?;
    Ok(Some(
        absolute
            .to_str()
            .ok_or("the cartridge path is not UTF-8")?
            .to_owned(),
    ))
}

/// Writes a window capture's two debugger scripts and their runner.
fn window_script(
    out_dir: &Path,
    start: boot::Gtime,
    length: boot::Gtime,
    config: &Configuration,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out_dir)?;
    let absolute = std::path::absolute(out_dir)?;
    let dir = absolute.to_str().ok_or("the output path is not UTF-8")?;
    let stem = config.artefact("window");
    let trace_file = format!("{dir}/{stem}.tr");
    let save_script = format!("{dir}/{stem}-save.dbg");
    let trace_script = format!("{dir}/{stem}-trace.dbg");
    let cart = cartridge_path(config)?;

    let (save, trace) = boot::window_scripts(&trace_file, start, length);
    write(Path::new(&save_script), &save)?;
    write(Path::new(&trace_script), &trace)?;

    let runner = out_dir.join(format!("run-{stem}.sh"));
    write(
        &runner,
        &boot::window_runner(&save_script, &trace_script, &trace_file, cart.as_deref()),
    )?;
    std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755))?;
    let sidecar = Fingerprint::sidecar_of(Path::new(&trace_file));
    config.fingerprint().write(&sidecar)?;

    println!("window: gtime {start} to reach the start, then {length} traced");
    println!("configuration recorded in {}", sidecar.display());
    println!("next: {}", runner.display());
    Ok(())
}

/// Aligns a window against our machine and prints the report.
fn run_window(
    trace: &Path,
    romset: &Path,
    verified_through: u64,
    config: &Configuration,
) -> Result<(), Box<dyn std::error::Error>> {
    let run = boot::compare_window_against(romset, trace, verified_through, config)?;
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
fn run_boot(
    trace: &Path,
    romset: &Path,
    config: &Configuration,
) -> Result<(), Box<dyn std::error::Error>> {
    let run = boot::compare_against(romset, trace, config)?;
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

/// Writes the video capture's script and its runner.
/// Everything the `pen` command takes.
///
/// A struct rather than a variant's fields so that the dispatch stays one
/// line: what the pen does is a sequence, and a sequence needs more knobs than
/// a `match` arm can carry legibly.
#[derive(Debug, clap::Args)]
struct PenOptions {
    #[arg(long, default_value = "roms/to770.zip")]
    romset: PathBuf,
    /// The cartridge image to put in the slot. The menu entry the pen is for
    /// only appears with something in it.
    #[arg(long, default_value = "roms/basic.m7")]
    cartridge: Option<PathBuf>,
    /// How far to boot before aiming the pen, in cycles on MAME's counter.
    #[arg(long, default_value_t = 2_048_011)]
    boot: u64,
    /// Where to aim it, as `X,Y` in pixels of the picture. Leave it out to aim
    /// at nothing, which is a pen off the screen.
    ///
    /// The menu's second entry has its box at `4,107`.
    #[arg(long, value_name = "X,Y", value_parser = parse_point)]
    at: Option<(u16, u16)>,
    /// Hold the pen's button down: the tip in contact.
    #[arg(long)]
    contact: bool,
    /// How long to run with the pen pointing, in cycles.
    #[arg(long, default_value_t = 800_000)]
    after: u64,
    /// Move the pen here afterwards and keep running.
    ///
    /// The menu's second entry is chosen by pointing at its box; what is
    /// behind it is the monitor's calibration routine, which draws a target at
    /// `158,100` and wants the pen on it. One aim cannot show both.
    #[arg(long, value_name = "X,Y", value_parser = parse_point)]
    then: Option<(u16, u16)>,
    /// How long to run after that move.
    #[arg(long, default_value_t = 800_000)]
    then_after: u64,
    /// Where the rendered screen goes.
    #[arg(long, default_value = "work/pen.png")]
    png: PathBuf,
}

/// A point of the picture on a command line, as `X,Y` in decimal.
///
/// Refused rather than clamped if it is not on the picture: aiming a light pen
/// at the border is a thing you can do, and `to7-core` calls it aiming at
/// nothing — but writing `--at 400,300` and getting the bottom-right corner
/// would be the tool guessing.
fn parse_point(text: &str) -> Result<(u16, u16), String> {
    let (x, y) = text
        .split_once(',')
        .ok_or_else(|| format!("`{text}` is not an `X,Y`"))?;
    let parse = |part: &str, what: &str| -> Result<u16, String> {
        part.trim()
            .parse::<u16>()
            .map_err(|e| format!("`{part}` is not a {what}: {e}"))
    };
    let (x, y) = (parse(x, "column")?, parse(y, "line")?);
    if to7_core::frame::Point::new(x, y).is_none() {
        return Err(format!(
            "({x}, {y}) is not on the picture, which is {} by {}",
            to7_core::WIDTH,
            to7_core::HEIGHT
        ));
    }
    Ok((x, y))
}

/// An address on a command line, hexadecimal with or without `0x`.
fn parse_address(text: &str) -> Result<u16, String> {
    let digits = text.trim_start_matches("0x").trim_start_matches('$');
    u16::from_str_radix(digits, 16).map_err(|e| format!("`{text}` is not an address: {e}"))
}

fn video_script(
    out_dir: &Path,
    gtime: boot::Gtime,
    anchor: Option<u16>,
    config: &Configuration,
) -> Result<(), Box<dyn std::error::Error>> {
    // A configuration's dumps live apart from another's, and the sidecar goes
    // in with them: eight kilobytes named `vram-forme.bin` say nothing about
    // the machine that produced them.
    let dumps = video::dumps_dir(out_dir, config);
    std::fs::create_dir_all(&dumps)?;
    // MAME resolves every path against its own working directory, which is not
    // ours: absolute paths are what make the capture reproducible.
    let absolute = std::path::absolute(&dumps)?;
    let dir = absolute.to_str().ok_or("the output path is not UTF-8")?;
    let script_file = format!("{dir}/video.dbg");
    let cart = cartridge_path(config)?;

    let anchor = anchor.map(|pc| video::Anchor {
        pc,
        ceiling: video::DEFAULT_ANCHOR_CEILING,
    });
    // Beside the dumps rather than on the command line of the comparison: an
    // anchor the two halves disagreed about would produce two screens taken
    // from different places and no complaint at all.
    let anchor_file = dumps.join(video::ANCHOR_PC_FILE);
    match anchor {
        Some(a) => write(&anchor_file, &format!("{:04X}\n", a.pc))?,
        None => drop(std::fs::remove_file(&anchor_file)),
    }
    write(
        Path::new(&script_file),
        &video::debugscript(dir, gtime, anchor),
    )?;
    let runner = out_dir.join(format!("run-{}.sh", config.artefact("video")));
    write(
        &runner,
        &video::runner(
            &script_file,
            dir,
            cart.as_deref(),
            config.held(),
            anchor.is_some(),
        ),
    )?;
    std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755))?;
    let sidecar = Fingerprint::sidecar_in(&dumps, video::CAPTURE_STEM);
    config.fingerprint().write(&sidecar)?;

    println!("gtime {gtime}, both video pages dumped to {dir}");
    println!("configuration recorded in {}", sidecar.display());
    println!("next: {}", runner.display());
    Ok(())
}

/// Runs our machine alone and prints when video RAM settles.
fn video_settle(
    romset: &Path,
    until: u64,
    every: u64,
    config: &Configuration,
) -> Result<(), Box<dyn std::error::Error>> {
    let roms = romset::load(romset)?;
    print!(
        "{}",
        video::settle(&roms, config.cartridge(), config.held(), until, every).report()
    );
    Ok(())
}

/// Compares video RAM against MAME's dumps and renders the screen.
fn run_video(
    romset: &Path,
    dumps_dir: &Path,
    at_cycle: Option<u64>,
    png: &Path,
    config: &Configuration,
) -> Result<(), Box<dyn std::error::Error>> {
    let roms = romset::load(romset)?;
    let dumps_dir = &video::dumps_dir(dumps_dir, config);

    // `--at-cycle` renders without comparing, which is what the settle hunt
    // and a quick look need. Without it the capture decides the cycle: there
    // is nothing to compare against at a cycle MAME was not stopped at.
    let capture = if at_cycle.is_none() {
        // Only a comparison can be poisoned by the wrong capture. Rendering at
        // a chosen cycle reads no dumps, so it asks nothing of them.
        Fingerprint::check(
            dumps_dir,
            &Fingerprint::sidecar_in(dumps_dir, video::CAPTURE_STEM),
            config,
        )?;
        Some(video::read_capture(dumps_dir)?)
    } else {
        None
    };
    let cycle = at_cycle.unwrap_or_else(|| capture.as_ref().expect("read above").cycle);

    // An anchored capture is not compared at a cycle count. It is compared at
    // a distance past an address both machines reached, because with a key
    // held the cycle counts cannot line up: MAME's key goes down when a hand
    // decides and ours at the reset. See `video::debugscript`.
    let anchor = video::read_anchor_pc(dumps_dir)?;
    let ran = our_run(
        &roms,
        config,
        anchor,
        capture.as_ref().and_then(|c| c.anchor),
        cycle,
    )?;
    println!(
        "our machine: {} instructions to cycle {}",
        ran.instructions, ran.cycles
    );
    if anchor.is_none() && ran.cycles != cycle {
        println!(
            "note: we stopped at {} rather than {cycle} — no instruction boundary \
             falls on it, so we ran to the first one past it",
            ran.cycles
        );
    }
    if let Some(trap) = ran.trap {
        println!("our machine trapped: {trap:?}");
    }
    if ran.idle_cycles > 0 {
        println!(
            "{} cycles were spent in a CWAI or a SYNC: this machine has no timer \
             and no 50 Hz signal to wake one",
            ran.idle_cycles
        );
    }

    if let Some(capture) = &capture {
        print!("{}", video::compare(&ran.machine, capture).report());
        // The beam and the MC6846's timer are functions of the absolute cycle,
        // and an anchored pair is at two different absolute cycles **by
        // construction**: the key went down at the reset on our side and when
        // a hand decided on MAME's. Comparing them here would report a
        // disagreement that is the anchoring rather than the machine. The
        // beam is checked where it can be — in a capture taken at a cycle
        // both machines were run to, which is every capture without a key.
        if anchor.is_some() {
            println!("the beam and the MC6846 are not compared here:");
            println!("  an anchored pair is at two different absolute cycles on purpose,");
            println!("  and both of those registers count from the reset. Video RAM does not.");
        } else {
            if let Some(theirs) = &capture.mc6846 {
                report_the_mc6846(&ran.machine, theirs);
            }
            if let Some(theirs) = &capture.beam {
                report_the_beam(&ran.machine, theirs);
            }
        }
    }

    let frame = ran.machine.frame();
    let border = frame.border() as usize;
    std::fs::write(png, to7_files::screenshot::png(&frame))?;
    println!(
        "\nscreen: {}x{} written to {}, border index {border} ({})",
        to7_core::WIDTH,
        to7_core::HEIGHT,
        png.display(),
        to7_core::video::COLOUR_NAMES[border]
    );
    Ok(())
}

/// Our machine's half of a video comparison: to a cycle, or past an anchor.
///
/// The two are not variations on one thing. A capture without a key held is
/// taken at an absolute cycle, and landing on it is itself a check. A capture
/// with one is taken a fixed distance past an address both machines reached,
/// because a human decided when MAME's key went down; see
/// `video::debugscript`. Half an anchored capture — an address without a cycle
/// or the reverse — is refused rather than silently treated as the other kind.
fn our_run(
    roms: &romset::Roms,
    config: &Configuration,
    anchor: Option<u16>,
    theirs: Option<u64>,
    cycle: u64,
) -> Result<video::Ran, Box<dyn std::error::Error>> {
    match (anchor, theirs) {
        (Some(pc), Some(theirs)) => {
            let then = cycle.saturating_sub(theirs);
            let anchored = video::run_to_anchor(
                roms,
                config.cartridge(),
                config.held(),
                pc,
                then,
                ANCHOR_SEARCH_LIMIT,
            );
            let Some(ours) = anchored.anchor else {
                return Err(format!(
                    "our machine never reached the anchor ${pc:04X} in \
                     {ANCHOR_SEARCH_LIMIT} cycles: whatever the key was supposed \
                     to make happen did not happen here"
                )
                .into());
            };
            println!(
                "anchor ${pc:04X}: MAME reached it at cycle {theirs}, we reached it \
                 at {ours}; the capture is {then} cycles past it on both"
            );
            Ok(anchored.ran)
        }
        (Some(pc), None) => Err(format!(
            "the capture names an anchor (${pc:04X}) and holds no anchor cycle: \
             recapture with `video-script --anchor`"
        )
        .into()),
        (None, Some(_)) => Err("the capture was taken from an anchor and no anchor \
                                address is recorded beside it: recapture with \
                                `video-script --anchor`"
            .into()),
        (None, None) => Ok(video::run_to_cycle(
            roms,
            config.cartridge(),
            config.held(),
            cycle,
        )),
    }
}

/// How far our machine may run looking for the anchor before giving up.
///
/// Generous: BASIC's cold start is a little over a million cycles in with the
/// key held from reset, and the point of the bound is only that a machine
/// which will never reach the anchor stops and says so.
const ANCHOR_SEARCH_LIMIT: u64 = 20_000_000;

/// Where the beam is, ours against MAME's.
///
/// **This is the only external check there is on the frame clock's phase.**
/// The geometry — 64 cycles a line, 312 lines, the two `INIT` edges — is
/// arithmetic and is tested as arithmetic. Whether our frame *starts* where
/// MAME's does is a different question, and only the oracle can answer it: our
/// origin is the CPU's reset and MAME's is its screen's vertical blank, and
/// nothing makes the two coincide by construction.
///
/// # Why the answer is a search and not a subtraction
///
/// The two counts cannot be compared directly. `count` is
/// `line * 320 + column * 8` with 64 columns to a line, so it **falls** by 184
/// at every line boundary — and it runs past 100 000, while the chip reports
/// sixteen bits, so the high byte is truncated and the value cannot be turned
/// back into a position at all. A difference of one cycle can read as 184
/// pixels, or as 53 768.
///
/// So the question asked here is the one that has an answer: **how far would
/// our clock have to move for all four registers to read what MAME's read?**
/// A window of one line either way is searched, which is enough for a phase
/// error and not enough to find a coincidence — the four bytes carry the line,
/// the column, and two flags.
fn report_the_beam(machine: &to7_core::Machine, theirs: &[u8]) {
    let ours: Vec<u8> = (0..4).map(|reg| machine.peek(0xE7E4 + reg)).collect();
    if ours == theirs {
        println!("the beam agrees, all four registers");
        return;
    }

    println!("the beam differs:");
    for (reg, (ours, theirs)) in ours.iter().zip(theirs.iter()).enumerate() {
        if ours != theirs {
            println!("  $E7E{:X}: ours ${ours:02X}, MAME ${theirs:02X}", reg + 4);
        }
    }

    let frame = i64::from(to7_core::frame::CYCLES_PER_FRAME);
    let now = i64::from(machine.timing().cycle());
    let line = i64::from(to7_core::frame::CYCLES_PER_LINE);
    let matching = (-line..=line).find(|delta| {
        let mut clock = to7_core::Timing::new();
        clock.advance(((now + delta).rem_euclid(frame)) as u32);
        let at = clock.position();
        (0..4).all(|reg| at.gatearray(reg) == theirs[reg as usize])
    });

    match matching {
        Some(delta) => println!(
            "  MAME's four registers are what ours would read {} cycles \
             {}: the two frame clocks are that far out of phase",
            delta.abs(),
            if delta > 0 { "later" } else { "earlier" }
        ),
        None => println!(
            "  and no shift within a scanline reconciles them, so this is not \
             a phase difference: the geometry itself disagrees"
        ),
    }
}

/// The MC6846's register file, ours against MAME's.
///
/// A cross-check rather than the measurement: the port drives the video page
/// and the border, so a disagreement here explains a disagreement in the
/// pages, and agreement says the two machines are looking at the same screen.
fn report_the_mc6846(machine: &to7_core::Machine, theirs: &[u8]) {
    // `peek`, not `read`: MAME's debugger dumps with side effects disabled,
    // and reading this chip's counter can acknowledge its timer. Through the
    // machine rather than the chip, so that the port's input pins — the light
    // pen's button — are the ones the machine is driving.
    let ours: Vec<u8> = (0..8u16).map(|reg| machine.peek(0xE7C0 + reg)).collect();
    if ours == theirs {
        println!("the MC6846's eight registers agree, the port among them");
        return;
    }
    println!("the MC6846 differs:");
    for (reg, (ours, theirs)) in ours.iter().zip(theirs.iter()).enumerate() {
        if ours != theirs {
            println!("  $E7C{reg}: ours ${ours:02X}, MAME ${theirs:02X}");
        }
    }
}

fn write(path: &Path, contents: &str) -> std::io::Result<()> {
    std::fs::write(path, contents)
}

/// Which probes a `--probe` names: one, or all of them.
fn chosen(name: Option<&str>) -> Result<Vec<probe::Probe>, Box<dyn std::error::Error>> {
    match name {
        None => Ok(probe::PROBES.to_vec()),
        Some(name) => probe::by_name(name).map(|p| vec![p]).ok_or_else(|| {
            let known: Vec<&str> = probe::PROBES.iter().map(|p| p.name).collect();
            format!("no probe called `{name}`; there is {}", known.join(", ")).into()
        }),
    }
}

fn probe_script(out_dir: &Path, name: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(out_dir)?;
    // MAME resolves every path against its own working directory, not ours.
    let absolute = std::path::absolute(out_dir)?;
    let dir = absolute.to_str().ok_or("the output path is not UTF-8")?;

    for p in chosen(name)? {
        // The tape goes beside the scripts, and it is written rather than
        // committed: a synthetic image is built from the block format every
        // time, and a real one would be somebody's copyright.
        if p.needs_cassette {
            let image = out_dir.join(probe::image_name(&p));
            std::fs::write(&image, probe::cassette_image())?;
            println!("{}: wrote {}", p.name, image.display());
        }
        let script_file = format!("{dir}/probe-{}.dbg", p.name);
        write(Path::new(&script_file), &probe::debugscript(&p, dir)?)?;
        let runner = out_dir.join(format!("run-probe-{}.sh", p.name));
        write(&runner, &probe::runner(&p, &script_file, dir))?;
        std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755))?;
        println!("{}: {}", p.name, p.about);
        println!("next: {}", runner.display());
    }
    Ok(())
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

fn run_probes(
    romset_path: &Path,
    dumps_dir: &Path,
    name: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let roms = romset::load(romset_path)?;
    let mut disagreed = false;

    for p in chosen(name)? {
        let ran = probe::run(&p, &roms)?;
        print!("{}", probe::report(&p, &ran));

        match probe::read_capture(&p, dumps_dir) {
            Err(e) => println!("  no capture to compare against: {e}"),
            Ok(capture) => {
                // A scan is read back on both sides, and MAME's is the half
                // that can contradict the table: ours can only ever agree with
                // it, because ours is built from it.
                if p.shape == probe::Shape::Scan {
                    print!("{}", probe::scan_report(&p, &capture.buffer, "MAME's"));
                }
                if probe::timed_out(&capture.buffer) {
                    disagreed = true;
                    println!(
                        "  MAME's run recorded nothing: nobody held {} while it ran, \n                           so there is no measurement to compare against. Run \n                           run-probe-{}.sh again and hold the key.",
                        p.hold.map_or("a key", to7_core::Key::name),
                        p.name
                    );
                    continue;
                }
                let c = probe::compare(&p, &ran.buffer, &capture.buffer);
                println!(
                    "  MAME reached the spin at cycle {}, we reached it at {} ({:+})",
                    capture.cycle,
                    ran.cycles,
                    ran.cycles as i64 - capture.cycle as i64
                );
                if p.shape == probe::Shape::Cassette {
                    print!("{}", probe::cassette_report(&capture.buffer, "MAME's"));
                    if c.agrees() {
                        println!(
                            "  all {} samples agree with MAME's away from a transition",
                            c.sample_count
                        );
                        println!(
                            "  {} differ within one sample of a transition, which is where two \
                             demodulators are allowed to disagree",
                            c.edge_local
                        );
                    } else {
                        disagreed = true;
                        println!(
                            "  {} of {} samples differ from MAME's away from any transition",
                            c.differing, c.sample_count
                        );
                        if let Some((at, ours, theirs)) = c.first {
                            println!("  first at sample {at}: ours {ours}, MAME's {theirs}");
                        }
                    }
                    continue;
                }
                if c.agrees() {
                    if c.known == 0 {
                        println!("  all {} bytes identical to MAME's", c.bytes);
                    } else {
                        println!(
                            "  {} of {} bytes identical; the other {} differ exactly as \
                             the declared divergence says they must",
                            c.bytes - c.known,
                            c.bytes,
                            c.known
                        );
                        for d in probe::divergences_of(&p) {
                            println!("    {}", d.what);
                        }
                    }
                } else {
                    disagreed = true;
                    println!(
                        "  {} of {} bytes differ from MAME's, captured at cycle {}",
                        c.differing, c.bytes, capture.cycle
                    );
                    if let Some((offset, ours, theirs)) = c.first {
                        println!(
                            "  first at offset {offset}: ours ${ours:02X}, MAME's ${theirs:02X}"
                        );
                    }
                    // Eight counts is one cycle, so a constant drift here is
                    // the instruction-boundary catch-up and not a misplaced
                    // edge. Saying so is the difference between a report that
                    // names a cause and one that names a symptom.
                    for (i, ours, theirs) in &c.count_drift {
                        let delta = i32::from(*ours) - i32::from(*theirs);
                        println!(
                            "  sample {i}: count {ours} against {theirs}, \
                             {delta} counts and therefore {} cycles",
                            f64::from(delta) / 8.0
                        );
                    }
                }
            }
        }
    }

    if disagreed {
        return Err("a probe disagreed with MAME".into());
    }
    Ok(())
}

/// Points the pen at a running machine and says what came of it.
fn point_the_pen(options: &PenOptions) -> Result<(), Box<dyn std::error::Error>> {
    let roms = romset::load(&options.romset)?;
    let config = Configuration::from_cartridge(options.cartridge.as_deref())?;

    // `parse_point` has already refused anything off the picture, so a `None`
    // is a pen deliberately aimed at nothing. The second move is dropped
    // entirely when there is no `--then`, so leaving it off means one move
    // rather than a move to nowhere.
    let point = |at: Option<(u16, u16)>| at.and_then(|(x, y)| to7_core::frame::Point::new(x, y));
    let mut moves = vec![pen::Move {
        at: point(options.at),
        contact: options.contact,
        cycles: options.after,
    }];
    if options.then.is_some() && options.then_after > 0 {
        moves.push(pen::Move {
            at: point(options.then),
            contact: options.contact,
            cycles: options.then_after,
        });
    }

    let pointed = pen::point(&roms, config.cartridge(), options.boot, &moves);
    print!("{}", pen::report(&pointed, &moves));

    if let Some(dir) = options.png.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(
        &options.png,
        to7_files::screenshot::png(&pointed.machine.frame()),
    )?;
    println!("wrote {}", options.png.display());
    Ok(())
}
