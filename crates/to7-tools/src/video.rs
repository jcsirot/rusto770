//! Video RAM against MAME's, and the picture it makes.
//!
//! # Why the screen is a cheap check on everything
//!
//! Video RAM is 16 KB, and every byte in it is the product of the memory map,
//! the page switching, the MC6846's port, both PIAs and every instruction that
//! ran. Comparing it against MAME at a chosen cycle is therefore a dense check
//! on *all* of that up to that cycle — sixteen kilobytes instead of the
//! hundreds of megabytes of trace the same stretch would cost, most of it
//! delay loops.
//!
//! # Two questions, kept apart
//!
//! **What the machine computed** is the bytes, and they are compared
//! mechanically: [`compare`] says how many differ and where. **How those bytes
//! become a picture** is `to7_core::video`, checked by unit tests on the
//! encoding and by a human looking at a PNG.
//!
//! Merging the two would hide which half is wrong: a bad nibble order and a
//! bad screen look identical if a rendered image is all that is compared.
//!
//! # Finding the moment rather than guessing it
//!
//! The verified window ends deep in the monitor's initialisation and nothing
//! says whether anything has been drawn by then. [`settle`] runs our machine
//! alone — no MAME, no trace, a few seconds — and reports when video RAM stops
//! changing. That is what picks the cycle the capture is taken at.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use m6809::{StepKind, Trap};
use to7_core::video::Frame;
use to7_core::video::{BYTES_PER_LINE, PAGE_LEN, SCANNED_PER_PAGE};
use to7_core::{Cartridge, Key, Machine, System};

use crate::boot::{Gtime, MAME_RESET_CHARGE};
use crate::config::Configuration;
use crate::romset::Roms;

/// The `gtime` a video capture is taken at.
///
/// Chosen with [`settle`] rather than guessed: it is comfortably past the
/// cycle at which our machine stops writing to video RAM during the boot. See
/// this crate's `README.md` for the run it came from.
///
/// As everywhere else in this crate, the number is `gtime`'s argument and not
/// a cycle count — `boot::debugscript` explains why the bound cannot be a
/// cycle. **The capture is identified by the cycle MAME records in
/// [`CYCLE_FILE`]**, not by this.
pub const DEFAULT_GTIME: Gtime = 800;

/// MAME's dump of the *forme* page, the one bit 0 of the port selects when set.
pub const FORME_DUMP: &str = "vram-forme.bin";

/// MAME's dump of the *couleur* page.
pub const COULEUR_DUMP: &str = "vram-couleur.bin";

/// The cycle the dumps were taken at, as MAME's counter reads it.
pub const CYCLE_FILE: &str = "vram.cycle";

/// MAME's MC6846 register file at the same moment, `$E7C0-$E7C7`.
pub const IO_DUMP: &str = "vram-mc6846.bin";

/// The cycle the machine reached the anchor at, for an anchored capture.
///
/// Present only when the capture was taken from an anchor rather than from an
/// absolute cycle; see [`debugscript`].
pub const ANCHOR_CYCLE_FILE: &str = "anchor.cycle";

/// Where the anchor is, written beside the dumps by the script generator so
/// that the comparison cannot be run against a different one.
pub const ANCHOR_PC_FILE: &str = "anchor.pc";

/// MAME's gate array at the same moment, `$E7E4-$E7E7`: where its beam is.
///
/// The one thing in the machine that moves without the CPU touching it, and
/// therefore the only external check there is on the frame clock's **phase**.
/// The geometry can be tested against arithmetic; where the beam is at a given
/// cycle can only be asked of the oracle.
pub const BEAM_DUMP: &str = "beam.bin";

/// Where an anchored capture starts measuring from.
///
/// The `pc` is an address the machine only reaches once the key has been seen
/// — BASIC's cold start, for the capture this was built for. The ceiling is
/// how long MAME may wait there for a human, in `gtime`'s units; a run nobody
/// pressed a key in ends at it, dumps the monitor's own screen, and is caught
/// by the comparison rather than hanging.
#[derive(Debug, Clone, Copy)]
pub struct Anchor {
    pub pc: u16,
    pub ceiling: Gtime,
}

/// How long MAME waits at the anchor for somebody to press the key.
///
/// `gtime`'s argument, so this is emulated milliseconds and the run is
/// throttled — half a minute of somebody's actual time.
pub const DEFAULT_ANCHOR_CEILING: Gtime = 30_000;

/// Which of the two pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// Which pixels are lit.
    Forme,
    /// What colour they are.
    Couleur,
}

impl Page {
    /// Its name, lower case, for a sentence.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Forme => "forme",
            Self::Couleur => "couleur",
        }
    }
}

// ============================================== capturing MAME's copy

/// The debugger script that dumps both video pages out of MAME.
///
/// # Only one page is visible at a time
///
/// The window at `$4000-$5FFF` shows one 8 KB page, so a single `save` can
/// only ever produce half the video RAM. The script forces bit 0 of the
/// MC6846's port either way and saves twice, which also **labels** the two
/// dumps: the page saved is the one that bit selected, not "whichever was
/// showing".
///
/// **Writing to an I/O register during a capture is deliberate here**, and it
/// is the kind of thing that should otherwise raise an eyebrow. It is safe
/// because the run is over: `gtime` has already stopped the machine, nothing
/// continues from this point, and the script quits. Everything that could be
/// read *before* the perturbation is read before it — the MC6846's own
/// registers are dumped first, so the port's real value at the capture point
/// survives in [`IO_DUMP`].
///
/// # The cycle the dumps were taken at
///
/// A capture is identified by a cycle count, and `gtime`'s argument is not
/// one — `boot::debugscript` explains at length why the bound cannot be a
/// cycle. So the script asks the machine: a one-line trace around a single
/// `step` records `totalcycles` as it stood when the debugger stopped.
///
/// It comes **after** the dumps for a reason. That `step` executes an
/// instruction, and an instruction can write to video RAM; taken first, it
/// would leave the dumps one instruction past the cycle they claim. Poking the
/// port costs no cycles, so the recorded count is still the one the dumps were
/// taken at.
///
/// A condition containing `=` aborts a MAME debugger script outright, which is
/// why nothing here is conditional. `b@... = ...` is an assignment and a
/// command, not a condition, and is what the corpus scripts already use.
/// # An anchored capture waits for the human
///
/// A capture with a key held cannot use an absolute cycle. The key is a hand
/// on MAME's side and a field on ours, so the two runs reach the same state at
/// different times — and worse, MAME's debugger window takes the focus at
/// startup, so the machine window may not even be able to receive the key
/// until somebody clicks it. Both are the same problem the keyboard probe
/// has, and they take the same answer: **put the waiting outside the
/// measurement.**
///
/// So the script breaks on an anchor — an address the machine only reaches
/// once the key has been seen — records the cycle it got there, and only then
/// runs the fixed stretch that the dumps are taken at the end of. The tool
/// runs *our* machine to the same anchor and then the same number of cycles,
/// which MAME's two cycle files give it exactly. Whenever the human pressed
/// the key, both sides dump the same distance past the same event.
#[must_use]
pub fn debugscript(dir: &str, gtime: Gtime, anchor: Option<Anchor>) -> String {
    let wait = anchor.map_or_else(String::new, |anchor| {
        format!(
            "# Wait for the anchor -- the address the machine only reaches once\n\
             # the key has been seen -- and record the cycle it got there. The\n\
             # `gtime` is the guard against a run nobody ever pressed a key in.\n\
             bp 0x{:04X}\n\
             gtime {}\n\
             bpclear\n\
             trace {dir}/{ANCHOR_CYCLE_FILE},,noloop,{{tracelog \"%d\\n\",totalcycles}}\n\
             step 1\n\
             trace off\n\
             traceflush\n",
            anchor.pc, anchor.ceiling,
        )
    });
    format!(
        "# Generated by to7-tools. Do not edit.\n\
         #\n\
         # Runs the monitor untouched, then dumps both video pages.\n\
         #\n\
         {wait}\
         # The two writes to $E7C3 below perturb the machine on purpose: they\n\
         # flip the video page so that both halves of video RAM can be saved\n\
         # through an 8 KB window. The run is over by then -- `gtime` has\n\
         # stopped it and this script quits -- so nothing continues from the\n\
         # perturbed state, and the MC6846's registers are dumped first so its\n\
         # real port value survives.\n\
         gtime {gtime}\n\
         save {dir}/{IO_DUMP},0xE7C0,0x8\n\
         save {dir}/{BEAM_DUMP},0xE7E4,0x4\n\
         b@0xE7C3 = 0x01\n\
         save {dir}/{FORME_DUMP},0x4000,0x2000\n\
         b@0xE7C3 = 0x00\n\
         save {dir}/{COULEUR_DUMP},0x4000,0x2000\n\
         # And the cycle all of that was taken at: one traced instruction,\n\
         # after the dumps, so that it cannot change what they hold.\n\
         trace {dir}/{CYCLE_FILE},,noloop,{{tracelog \"%d\\n\",totalcycles}}\n\
         step 1\n\
         trace off\n\
         traceflush\n\
         quit\n"
    )
}

/// The shell script that runs the capture.
#[must_use]
pub fn runner(
    script: &str,
    dir: &str,
    cartridge: Option<&str>,
    held: &[Key],
    anchored: bool,
) -> String {
    let cart = crate::config::mame_cart_argument(cartridge);
    // A capture with a key held needs a human, and a human needs the machine
    // to run at its own speed with a window to type into. The same trade the
    // keyboard probe's runner makes, for the same reason — see
    // `crate::probe::runner`.
    let (speed, video) = if held.is_empty() {
        (" -nothrottle", "none")
    } else {
        ("", "auto")
    };
    let prompt = if held.is_empty() {
        String::new()
    } else {
        let keys: Vec<String> = held.iter().map(|k| k.name().to_uppercase()).collect();
        let when = if anchored {
            "MAME waits at the anchor until the key arrives, so take your time"
        } else {
            "hold it from the first frame: without an anchor a late press is a \
             different boot"
        };
        format!(
            "echo \"click the MAME machine window -- the one with the screen in it, \
             not the debugger --\"\n\
             echo \"then hold {} down and keep it down until MAME quits.\"\n\
             echo \"{when}.\"\n",
            keys.join(" and "),
        )
    };
    format!(
        "#!/bin/sh\n\
         # Generated by to7-tools. Do not edit.\n\
         #\n\
         # Captures MAME's video RAM. MAME must find the `to770` romset on its\n\
         # rompath, so MAME_HOME should be the directory holding mame.ini.\n\
         # Unlike the window capture, this script's MAME quits by itself: there\n\
         # is no state command in it.\n\
         set -e\n\
         MAME=${{MAME:-mame}}\n\
         MAME_HOME=${{MAME_HOME:-.}}\n\
         cd \"$MAME_HOME\"\n\
         rm -f {dir}/{FORME_DUMP} {dir}/{COULEUR_DUMP} {dir}/{CYCLE_FILE} {dir}/{IO_DUMP} \\
\
             {dir}/{BEAM_DUMP}\n\
         {prompt}\
         \"$MAME\" to770{cart} -window -debug -video {video} -sound none{speed} \\\n\
             -debugscript {script}\n\
         for f in {FORME_DUMP} {COULEUR_DUMP} {CYCLE_FILE} {IO_DUMP} {BEAM_DUMP}; do\n\
             test -s {dir}/\"$f\" || {{ echo \"no {dir}/$f\" >&2; exit 1; }}\n\
         done\n\
         echo \"captured at cycle $(head -1 {dir}/{CYCLE_FILE})\"\n"
    )
}

/// What a capture left in the work directory.
#[derive(Debug)]
pub struct Capture {
    pub forme: Vec<u8>,
    pub couleur: Vec<u8>,
    /// The cycle the dumps were taken at, on MAME's counter.
    pub cycle: u64,
    /// The MC6846's eight registers at that moment, before the script poked
    /// the port. `None` if the dump is not there — it is a cross-check, not
    /// something the comparison needs.
    pub mc6846: Option<Vec<u8>>,
    /// The gate array's four beam registers at that moment. `None` for a
    /// capture taken before milestone 5 added them, which is why this is an
    /// option rather than a required file.
    pub beam: Option<Vec<u8>>,
    /// The cycle the machine reached the anchor at, for an anchored capture,
    /// and `None` for one taken at an absolute cycle.
    ///
    /// What the comparison uses is `cycle - anchor`: the distance past an
    /// event both machines reached, rather than a cycle count neither of them
    /// can be held to when a human decides when the key goes down.
    pub anchor: Option<u64>,
}

/// Where a configuration's dumps live under `base`.
///
/// The empty slot keeps `base` itself, so every capture taken before there was
/// anything to put in the slot stays where it is; a cartridge gets a
/// subdirectory of its own. Two configurations writing over each other's dumps
/// is the failure this prevents, and the sidecar beside them is what catches
/// it when a directory is copied by hand.
#[must_use]
pub fn dumps_dir(base: &Path, configuration: &Configuration) -> std::path::PathBuf {
    match configuration.cartridge {
        None => base.to_path_buf(),
        Some(_) => base.join(configuration.name()),
    }
}

/// The stem the sidecar beside a set of dumps is named after.
pub const CAPTURE_STEM: &str = "capture";

/// Every file a capture is made of, for a caller that wants to say which one
/// is missing.
#[must_use]
pub fn artefacts(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut wanted = vec![FORME_DUMP, COULEUR_DUMP, CYCLE_FILE];
    // An anchored capture has one more file, and a run that never reached the
    // anchor is exactly the run that leaves it out.
    if dir.join(ANCHOR_PC_FILE).exists() {
        wanted.push(ANCHOR_CYCLE_FILE);
    }
    wanted.iter().map(|name| dir.join(name)).collect()
}

/// Reads a capture back.
///
/// # Errors
///
/// If a file is missing or unreadable, if a page is not [`PAGE_LEN`] bytes, or
/// if the cycle file does not start with a number.
pub fn read_capture(dir: &Path) -> Result<Capture, Box<dyn std::error::Error>> {
    let page = |name: &str| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let path = dir.join(name);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if bytes.len() != PAGE_LEN {
            return Err(format!(
                "{}: {} bytes, and a video page is {PAGE_LEN}",
                path.display(),
                bytes.len()
            )
            .into());
        }
        Ok(bytes)
    };

    let cycle_in = |name: &str| -> Result<u64, Box<dyn std::error::Error>> {
        let path = dir.join(name);
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(text
            .split_whitespace()
            .next()
            .ok_or_else(|| format!("{}: empty", path.display()))?
            .parse::<u64>()
            .map_err(|e| format!("{}: {e}", path.display()))?)
    };
    let cycle = cycle_in(CYCLE_FILE)?;
    // Absent for every capture taken at an absolute cycle, which is all of
    // them until a key was held.
    let anchor = dir
        .join(ANCHOR_CYCLE_FILE)
        .exists()
        .then(|| cycle_in(ANCHOR_CYCLE_FILE))
        .transpose()?;

    Ok(Capture {
        forme: page(FORME_DUMP)?,
        couleur: page(COULEUR_DUMP)?,
        cycle,
        mc6846: std::fs::read(dir.join(IO_DUMP)).ok(),
        beam: std::fs::read(dir.join(BEAM_DUMP)).ok(),
        anchor,
    })
}

// ============================================== running our own machine

/// Our machine, run to a cycle.
#[derive(Debug)]
pub struct Ran {
    pub machine: Machine,
    /// Where it stopped, on MAME's counter — ours plus [`MAME_RESET_CHARGE`].
    pub cycles: u64,
    pub instructions: usize,
    /// What stopped it early, if anything did.
    pub trap: Option<Trap>,
    /// Cycles burned by a `CWAI` or a `SYNC` with nothing to wake it. Not an
    /// error, and worth saying: this machine has no timer and no 50 Hz signal.
    pub idle_cycles: u64,
}

/// A machine mid-run, CPU and peripherals together.
struct Running {
    system: System<Machine>,
    instructions: usize,
    idle_cycles: u64,
    trap: Option<Trap>,
}

impl Running {
    fn new(roms: &Roms, cartridge: Option<Cartridge>, held: &[Key]) -> Self {
        let mut machine = Machine::with_cartridge(&roms.monitor, &roms.mc6846, cartridge);
        // Before the reset, and never released. Holding a key from reset
        // rather than pressing it at a chosen moment is what sidesteps the
        // synchronisation problem entirely: a key that was always down needs
        // no timing at all, on either machine.
        for key in held {
            machine.set_key(*key, true);
        }
        Self {
            system: System::new(machine),
            instructions: 0,
            idle_cycles: 0,
            trap: None,
        }
    }

    /// Where we are on MAME's counter.
    ///
    /// MAME charges the reset sequence and `Cpu::reset` charges nothing, so
    /// the two clocks are offset by [`MAME_RESET_CHARGE`] for ever.
    const fn cycles(&self) -> u64 {
        self.system.cpu().cycles + MAME_RESET_CHARGE
    }

    /// One step, counted the way [`Running::advance_to`] counts them.
    fn step(&mut self) {
        match self.system.step() {
            Ok(step) => {
                if step.kind == StepKind::Instruction {
                    self.instructions += 1;
                } else if step.kind == StepKind::Idle {
                    self.idle_cycles += u64::from(step.cycles);
                }
            }
            Err(trap) => self.trap = Some(trap),
        }
    }

    /// Runs until the clock reaches `target`, or until the CPU traps.
    ///
    /// Stopping *at or after* the target is what MAME's own break does:
    /// instructions are indivisible, so both machines stop on the boundary
    /// after the last instruction that started before the mark. If the two
    /// agree, it is the same boundary.
    fn advance_to(&mut self, target: u64) {
        while self.trap.is_none() && self.cycles() < target {
            self.step();
        }
    }
}

/// Runs our machine from reset to `target` on MAME's clock.
#[must_use]
pub fn run_to_cycle(roms: &Roms, cartridge: Option<Cartridge>, held: &[Key], target: u64) -> Ran {
    let mut running = Running::new(roms, cartridge, held);
    running.advance_to(target);
    Ran {
        cycles: running.cycles(),
        instructions: running.instructions,
        trap: running.trap,
        idle_cycles: running.idle_cycles,
        machine: running.system.into_parts().1,
    }
}

/// The anchor address a capture was taken from, if it was taken from one.
///
/// Read from beside the dumps rather than given again on the comparison's
/// command line: two halves that disagreed about the anchor would produce two
/// screens taken from different places and no complaint at all.
///
/// # Errors
///
/// If the file is there and is not an address.
pub fn read_anchor_pc(dir: &Path) -> Result<Option<u16>, Box<dyn std::error::Error>> {
    let path = dir.join(ANCHOR_PC_FILE);
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let digits = text.trim().trim_start_matches("0x").trim_start_matches('$');
    let pc = u16::from_str_radix(digits, 16).map_err(|e| {
        format!(
            "{}: `{}` is not an address: {e}",
            path.display(),
            text.trim()
        )
    })?;
    Ok(Some(pc))
}

/// Runs our machine to `anchor`, then `then` cycles further.
///
/// The mirror of what the anchored debugger script does to MAME, and the
/// reason it exists is the same: a run with a key held cannot be compared at
/// an absolute cycle, because the key goes down when a hand decides on one
/// side and at the reset on the other. Measured from the anchor, the two are
/// comparable again.
///
/// `giving_up_at` bounds the search for the anchor so that a machine that
/// never reaches it stops rather than running for ever; the report says which
/// happened.
#[must_use]
pub fn run_to_anchor(
    roms: &Roms,
    cartridge: Option<Cartridge>,
    held: &[Key],
    anchor: u16,
    then: u64,
    giving_up_at: u64,
) -> Anchored {
    let mut running = Running::new(roms, cartridge, held);
    let mut reached = None;
    while running.trap.is_none() && running.cycles() < giving_up_at {
        if running.system.cpu().pc == anchor {
            reached = Some(running.cycles());
            break;
        }
        running.step();
    }
    if let Some(at) = reached {
        running.advance_to(at + then);
    }
    Anchored {
        anchor: reached,
        ran: Ran {
            cycles: running.cycles(),
            instructions: running.instructions,
            trap: running.trap,
            idle_cycles: running.idle_cycles,
            machine: running.system.into_parts().1,
        },
    }
}

/// An anchored run: where the anchor was reached, and the run itself.
#[derive(Debug)]
pub struct Anchored {
    /// The cycle our machine reached the anchor at, or `None` if it never
    /// did — which means the key never had the effect the anchor stands for.
    pub anchor: Option<u64>,
    pub ran: Ran,
}

// ============================================== when does the screen settle

/// Video RAM at one moment of a run.
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub cycle: u64,
    /// Bytes that changed since the previous sample.
    pub changed: usize,
    /// Bytes that are no longer what the RAM powered on holding.
    pub written: usize,
}

/// A run of our machine, watching video RAM.
#[derive(Debug)]
pub struct Settled {
    pub samples: Vec<Sample>,
    /// The last sample at which anything changed.
    pub last_change: Option<u64>,
    pub trap: Option<Trap>,
}

/// What every byte of RAM holds at power-on. `to7-core` dumped it from MAME;
/// here it only separates "written" from "untouched" in a report.
const RAM_AT_POWER_ON: u8 = 0xFF;

/// Runs our machine alone and reports when video RAM stops changing.
///
/// No MAME, no trace, nothing written to disk. This is what chooses the cycle
/// a capture is taken at, instead of a guess that would be discovered to be
/// wrong only after a MAME run.
#[must_use]
pub fn settle(
    roms: &Roms,
    cartridge: Option<Cartridge>,
    held: &[Key],
    until: u64,
    every: u64,
) -> Settled {
    let mut running = Running::new(roms, cartridge, held);
    let mut previous = running.system.bus().video_ram().to_vec();
    let mut samples = Vec::new();
    let mut last_change = None;

    let mut mark = every;
    while mark <= until {
        running.advance_to(mark);
        let now = running.system.bus().video_ram();

        let changed = now
            .iter()
            .zip(previous.iter())
            .filter(|(a, b)| a != b)
            .count();
        let written = now.iter().filter(|&&b| b != RAM_AT_POWER_ON).count();
        let cycle = running.cycles();

        if changed > 0 {
            last_change = Some(cycle);
        }
        samples.push(Sample {
            cycle,
            changed,
            written,
        });
        previous.clear();
        previous.extend_from_slice(now);

        if running.trap.is_some() {
            break;
        }
        mark += every;
    }

    Settled {
        samples,
        last_change,
        trap: running.trap,
    }
}

impl Settled {
    /// One line per sample, and then what it all says.
    #[must_use]
    pub fn report(&self) -> String {
        let mut s = String::from("     cycle    changed    written\n");
        for sample in &self.samples {
            let _ = writeln!(
                s,
                "{:>10} {:>10} {:>10}",
                sample.cycle, sample.changed, sample.written
            );
        }
        match self.last_change {
            Some(cycle) => {
                let _ = writeln!(s, "\nvideo RAM last changed by cycle {cycle}");
            }
            None => s.push_str("\nvideo RAM never changed\n"),
        }
        if let Some(trap) = self.trap {
            let _ = writeln!(s, "our machine trapped: {trap:?}");
        }
        s
    }
}

// ============================================== the comparison

/// How the differences on one page are laid out.
///
/// Thresholds for *reading* a report, not for deciding anything: a hundred
/// differences on one line is a different bug from a hundred scattered over
/// the screen, and this says which one is being looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spread {
    /// Nothing differs.
    None,
    /// One run of adjacent bytes.
    Contiguous,
    /// A few lines, but not the whole screen.
    Clustered,
    /// All over.
    Scattered,
}

/// One page, ours against MAME's.
#[derive(Debug)]
pub struct PageComparison {
    pub page: Page,
    /// Bytes compared: a whole page, screen and tail alike.
    pub bytes: usize,
    pub differing: usize,
    /// The first offset that differs, with what each side holds there.
    pub first: Option<(usize, u8, u8)>,
    /// The lowest and highest differing offsets.
    pub span: Option<(usize, usize)>,
    /// How many distinct screen lines carry a difference.
    pub lines: usize,
    /// Differences past the 8000 bytes the screen scans, which no picture
    /// would show.
    pub off_screen: usize,
    pub spread: Spread,
}

impl PageComparison {
    /// Whether this page agrees byte for byte.
    #[must_use]
    pub const fn agrees(&self) -> bool {
        self.differing == 0
    }
}

/// Both pages.
#[derive(Debug)]
pub struct Comparison {
    pub forme: PageComparison,
    pub couleur: PageComparison,
    /// The cycle both sides were read at.
    pub cycle: u64,
}

impl Comparison {
    /// How many of the 16 384 bytes are identical.
    #[must_use]
    pub const fn matched(&self) -> usize {
        (self.forme.bytes - self.forme.differing) + (self.couleur.bytes - self.couleur.differing)
    }

    /// How many were compared.
    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.forme.bytes + self.couleur.bytes
    }

    /// Whether every byte of video RAM agrees.
    #[must_use]
    pub const fn agrees(&self) -> bool {
        self.forme.agrees() && self.couleur.agrees()
    }

    /// The report, which says *where* rather than dumping 16 KB.
    #[must_use]
    pub fn report(&self) -> String {
        // On its own line and always spelled the same way, so a build log can
        // be grepped for it.
        let mut s = format!(
            "video RAM: {} of {} bytes match at cycle {}\n",
            self.matched(),
            self.bytes(),
            self.cycle
        );
        s.push_str(&self.forme.report());
        s.push_str(&self.couleur.report());
        s
    }
}

impl PageComparison {
    /// This page's half of the report.
    #[must_use]
    pub fn report(&self) -> String {
        if self.agrees() {
            return format!(
                "  {:<8} all {} bytes identical\n",
                self.page.name(),
                self.bytes
            );
        }

        let mut s = format!(
            "  {:<8} {} of {} bytes differ\n",
            self.page.name(),
            self.differing,
            self.bytes
        );
        if let Some((offset, ours, theirs)) = self.first {
            let _ = writeln!(
                s,
                "           first at ${offset:04X}: ours ${ours:02X}, MAME ${theirs:02X} \
                 -- {}",
                where_on_screen(offset)
            );
        }
        if let Some((low, high)) = self.span {
            let _ = writeln!(
                s,
                "           spanning ${low:04X}-${high:04X} over {} line(s): {}",
                self.lines,
                match self.spread {
                    Spread::None => "nothing",
                    Spread::Contiguous => "one solid run, so one thing wrote it",
                    Spread::Clustered => "clustered, a few lines",
                    Spread::Scattered => "scattered over the screen",
                }
            );
        }
        if self.off_screen > 0 {
            let _ = writeln!(
                s,
                "           {} of them past byte {SCANNED_PER_PAGE}, which the screen \
                 never scans",
                self.off_screen
            );
        }
        s
    }
}

/// An offset put in screen terms, or told it is not on the screen at all.
///
/// 40 bytes to a line, so the line is the offset divided by 40 and the byte
/// within it the remainder. A byte covers eight pixels, which is what makes a
/// column out of it.
fn where_on_screen(offset: usize) -> String {
    if offset >= SCANNED_PER_PAGE {
        return format!("past the last scanned byte ({SCANNED_PER_PAGE}), off the screen");
    }
    let line = offset / BYTES_PER_LINE;
    let byte = offset % BYTES_PER_LINE;
    format!(
        "line {line}, byte {byte} of {BYTES_PER_LINE}, pixels {}-{}",
        byte * 8,
        byte * 8 + 7
    )
}

/// One page compared, byte for byte.
#[must_use]
pub fn compare_page(page: Page, ours: &[u8], theirs: &[u8]) -> PageComparison {
    let differences: Vec<usize> = ours
        .iter()
        .zip(theirs.iter())
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(offset, _)| offset)
        .collect();

    let lines: BTreeSet<usize> = differences
        .iter()
        .filter(|&&o| o < SCANNED_PER_PAGE)
        .map(|&o| o / BYTES_PER_LINE)
        .collect();
    let span = match (differences.first(), differences.last()) {
        (Some(&low), Some(&high)) => Some((low, high)),
        _ => None,
    };
    let spread = match span {
        None => Spread::None,
        Some((low, high)) if high - low + 1 == differences.len() => Spread::Contiguous,
        _ if lines.len() <= 4 => Spread::Clustered,
        _ => Spread::Scattered,
    };

    PageComparison {
        page,
        bytes: ours.len().min(theirs.len()),
        differing: differences.len(),
        first: differences.first().map(|&o| (o, ours[o], theirs[o])),
        span,
        lines: lines.len(),
        off_screen: differences
            .iter()
            .filter(|&&o| o >= SCANNED_PER_PAGE)
            .count(),
        spread,
    }
}

/// Our machine's video RAM against a capture of MAME's.
#[must_use]
pub fn compare(ours: &Machine, theirs: &Capture) -> Comparison {
    let (forme, couleur) = ours.video_ram().split_at(PAGE_LEN);
    Comparison {
        forme: compare_page(Page::Forme, forme, &theirs.forme),
        couleur: compare_page(Page::Couleur, couleur, &theirs.couleur),
        cycle: theirs.cycle,
    }
}

/// A frame as an indexed PNG, at one pixel per pixel.
///
/// No scaling and no border. A TO7/70 pixel is not square on a 4:3 screen, and
/// stretching one here would bake a rendering opinion into the file that says
/// what the machine computed.
///
/// Sixteen colours on a 320 x 200 grid is exactly what PNG's colour type 3 is
/// for, so this is a palette, a bit depth and the indices — the `png` crate
/// does the rest. That is the point of the dependency: none of the container's
/// details are this project's problem.
///
/// # Panics
///
/// If the encoder refuses what is handed to it. The size, the palette's length
/// and the pixel count are all fixed by `to7-core`, so a failure here is a
/// mistake in this function rather than anything about the machine.
#[must_use]
pub fn png(frame: &Frame) -> Vec<u8> {
    let mut out = Vec::new();
    let palette: Vec<u8> = to7_core::video::palette().into_iter().flatten().collect();

    let mut encoder = png::Encoder::new(&mut out, to7_core::WIDTH as u32, to7_core::HEIGHT as u32);
    encoder.set_color(png::ColorType::Indexed);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_palette(palette);

    let mut writer = encoder.write_header().expect("a fixed 320x200 header");
    writer
        .write_image_data(frame.pixels())
        .expect("64000 indices, which is what the header just promised");
    writer
        .finish()
        .expect("a Vec takes everything written to it");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(byte: u8) -> Vec<u8> {
        vec![byte; PAGE_LEN]
    }

    #[test]
    fn two_identical_pages_report_nothing() {
        let c = compare_page(Page::Forme, &page(0x11), &page(0x11));

        assert!(c.agrees());
        assert_eq!(c.differing, 0);
        assert_eq!(c.spread, Spread::None);
        assert!(c.report().contains("all 8192 bytes identical"));
    }

    /// The report has to say *where*, and where means a line and a byte within
    /// it, not just an offset.
    #[test]
    fn the_first_difference_is_reported_in_screen_coordinates() {
        let mut ours = page(0x00);
        // Line 7, byte 11: 7 * 40 + 11.
        ours[7 * BYTES_PER_LINE + 11] = 0xAB;

        let c = compare_page(Page::Couleur, &ours, &page(0x00));

        assert_eq!(c.differing, 1);
        assert_eq!(c.first, Some((291, 0xAB, 0x00)));
        assert_eq!(c.lines, 1);
        let report = c.report();
        assert!(report.contains("line 7, byte 11 of 40"), "{report}");
        assert!(report.contains("pixels 88-95"), "{report}");
    }

    /// A hundred differences on one line and a hundred scattered are different
    /// bugs, and the report must not make them look alike.
    #[test]
    fn a_solid_run_and_a_scattering_are_told_apart() {
        let mut solid = page(0x00);
        solid[100..150].fill(0xFF);
        assert_eq!(
            compare_page(Page::Forme, &solid, &page(0x00)).spread,
            Spread::Contiguous
        );

        let mut scattered = page(0x00);
        for line in 0..40 {
            scattered[line * BYTES_PER_LINE * 5] = 0xFF;
        }
        let c = compare_page(Page::Forme, &scattered, &page(0x00));
        assert_eq!(c.spread, Spread::Scattered);
        assert_eq!(c.lines, 40, "one per line touched");
    }

    /// 8000 of a page's 8192 bytes reach the screen. A difference in the tail
    /// is real and invisible, and saying so is the difference between "the
    /// picture is wrong" and "the picture is right and something else is not".
    #[test]
    fn differences_past_the_last_scanned_byte_are_counted_separately() {
        let mut ours = page(0x00);
        ours[SCANNED_PER_PAGE] = 0xFF;
        ours[PAGE_LEN - 1] = 0xFF;

        let c = compare_page(Page::Forme, &ours, &page(0x00));

        assert_eq!(c.differing, 2);
        assert_eq!(c.off_screen, 2);
        assert_eq!(c.lines, 0, "no line of the screen is involved");
        assert!(c.report().contains("never scans"));
    }

    /// The indices and the palette come back out the other side.
    ///
    /// Not a test of the `png` crate, which does not need one here: what this
    /// pins is that *our* pixels and *our* sixteen colours are what get handed
    /// to it. A frame encoded from the wrong buffer, or a palette flattened in
    /// the wrong order, would produce a perfectly valid PNG of the wrong
    /// picture.
    #[test]
    fn the_frame_and_the_palette_survive_the_round_trip() {
        let mut forme = page(0x00);
        forme[0] = 0x80; // the top-left pixel
        forme[SCANNED_PER_PAGE - 1] = 0xFF; // and the bottom-right one
        let frame = Frame::from_pages(&forme, &page(0b1100_1010), 0);

        let bytes = png(&frame);
        let mut decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
        // Without this the decoder expands the palette for us, and the indices
        // — the thing under test — never come back.
        decoder.set_transformations(png::Transformations::IDENTITY);
        let mut reader = decoder.read_info().expect("a PNG we just wrote");
        let mut out = vec![0u8; reader.output_buffer_size().expect("a bounded image")];
        let info = reader.next_frame(&mut out).expect("one frame");

        assert_eq!((info.width, info.height), (320, 200));
        assert_eq!(info.color_type, png::ColorType::Indexed);
        assert_eq!(info.bit_depth, png::BitDepth::Eight);
        assert_eq!(&out[..info.buffer_size()], frame.pixels());

        let expected: Vec<u8> = to7_core::video::palette().into_iter().flatten().collect();
        let plte = reader.info().palette.clone().expect("a PLTE chunk");
        assert_eq!(plte.as_ref(), expected.as_slice(), "sixteen colours, RGB");
    }

    /// The script must dump the pages in a labelled order, and it must read
    /// the chip's registers before it perturbs the port.
    #[test]
    fn the_capture_script_reads_the_port_before_it_pokes_it() {
        let script = debugscript("/w", 700, None);

        let io = script.find(IO_DUMP).expect("the MC6846 dump");
        let poke = script.find("b@0xE7C3").expect("the page flip");
        let forme = script.find(FORME_DUMP).expect("the forme dump");
        let cycle = script.find("step 1").expect("the traced step");

        assert!(io < poke, "the registers are read before the port is poked");
        assert!(poke < forme, "and the page is selected before it is dumped");
        assert!(
            forme < cycle,
            "the step that records the cycle comes last, so it cannot change \
             what was dumped"
        );
    }

    /// An anchored script waits at the anchor first, records the cycle it got
    /// there, and only then runs the stretch the dumps are taken at the end
    /// of. In that order: a `gtime` before the breakpoint would run past the
    /// anchor before anything was armed.
    #[test]
    fn an_anchored_script_breaks_before_it_runs_and_records_where_it_broke() {
        let script = debugscript(
            "/w",
            700,
            Some(Anchor {
                pc: 0x3832,
                ceiling: 30_000,
            }),
        );

        let bp = script.find("bp 0x3832").expect("the breakpoint");
        let anchor_cycle = script.find(ANCHOR_CYCLE_FILE).expect("the anchor cycle");
        let run = script.find("gtime 700").expect("the run past the anchor");
        let forme = script.find(FORME_DUMP).expect("the forme dump");

        assert!(bp < anchor_cycle, "the cycle is recorded at the breakpoint");
        assert!(anchor_cycle < run, "and before the stretch that follows it");
        assert!(
            run < forme,
            "which is what the dumps are taken at the end of"
        );
        assert!(
            script.contains("bpclear"),
            "the breakpoint is cleared, or the run past it stops at once"
        );

        // And an unanchored script is exactly what it was before anchors
        // existed.
        let plain = debugscript("/w", 700, None);
        assert!(!plain.contains("bp 0x"), "no breakpoint without an anchor");
        assert!(!plain.contains(ANCHOR_CYCLE_FILE));
    }
}
