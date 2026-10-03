//! Pointing the light pen at the monitor's menu, and seeing what it does.
//!
//! # Why this is a tool and not a test
//!
//! The pen's arithmetic is `to7-core`'s and is tested there. What cannot be
//! asserted in a unit test is what the **monitor's ROM** does when a pen is
//! pointed at it: nobody here wrote that code, nothing documents it, and the
//! only way to find out is to run it and look. So this runs the machine to the
//! menu, aims the pen at a chosen pixel, keeps running, and reports what
//! changed — with the screen as a PNG.
//!
//! # No MAME, and the report says so
//!
//! Nothing here is compared against anything. It is an observation of our own
//! machine, and the one thing it can honestly say is whether the monitor's
//! routine reacted. Reading it as agreement with a real TO7/70 would be
//! reading it as something nobody checked.
//!
//! # What is worth watching
//!
//! The first question is not "did the screen change" but **"did the monitor
//! ever arm the pen"**: `to770_video_device::gatearray_w` only sets
//! `m_lightpen` when the program writes bit 0 of `$E7E4`, and until something
//! does, the pen cannot pulse and the counter answers from the beam. So the
//! run records every write to `$E7E4` and every read of the four gate array
//! registers, and reports them before anything else.

use std::fmt::Write as _;

use m6809::{Bus, StepKind, Trap};
use to7_core::frame::Point;
use to7_core::{Cartridge, Clocked, Machine, System};
use to7_files::Roms;

use crate::boot::MAME_RESET_CHARGE;

/// Where the monitor keeps the pen's horizontal calibration.
///
/// MAME's `TO7_LIGHTPEN_DECAL` is commented "horizontal lightpen shift, stored
/// in $60D2". It is base RAM, so both the monitor's default and whatever its
/// calibration routine works out can be read straight out of it.
pub const DECAL_BYTE: u16 = 0x60D2;

/// The gate array's four registers.
pub const GATE_ARRAY: std::ops::RangeInclusive<u16> = 0xE7E4..=0xE7E7;

/// A machine with a note of what the guest asked the gate array.
#[derive(Debug)]
struct Watching {
    inner: Machine,
    /// Every write to `$E7E4`, with the cycle and the value.
    arms: Vec<(u64, u8)>,
    /// How many times the four gate array registers were read.
    reads: usize,
    cycles: u64,
}

impl Bus for Watching {
    fn read(&mut self, addr: u16) -> u8 {
        if GATE_ARRAY.contains(&addr) {
            self.reads += 1;
        }
        self.inner.read(addr)
    }

    fn write(&mut self, addr: u16, value: u8) {
        if addr == *GATE_ARRAY.start() {
            self.arms.push((self.cycles, value));
        }
        self.inner.write(addr, value);
    }

    fn nmi(&self) -> bool {
        self.inner.nmi()
    }

    fn irq(&self) -> bool {
        self.inner.irq()
    }

    fn firq(&self) -> bool {
        self.inner.firq()
    }
}

impl Clocked for Watching {
    fn tick(&mut self, cycles: u32) {
        self.cycles += u64::from(cycles);
        self.inner.tick(cycles);
    }
}

/// What pointing the pen produced.
#[derive(Debug)]
pub struct Pointed {
    pub machine: Machine,
    /// Where it stopped, on MAME's counter.
    pub cycles: u64,
    /// Instructions executed after the pen was aimed.
    pub instructions: usize,
    /// Interrupts taken after the pen was aimed. The pen's arrive as `FIRQ`,
    /// and so does the 50 Hz signal — this does not tell them apart, and the
    /// arming record below is what says whether any of them could be the
    /// pen's.
    pub interrupts: usize,
    /// Every write to `$E7E4` of the whole run: the cycle, and the value.
    pub arms: Vec<(u64, u8)>,
    /// How many of those happened during the boot, before the pen was aimed.
    pub arms_before_aiming: usize,
    /// Reads of the four gate array registers after the pen was aimed.
    pub reads: usize,
    /// Bytes of video RAM that changed after the pen was aimed.
    pub changed: usize,
    /// What `$60D2` holds at the end.
    ///
    /// `thomson.cpp` describes `TO7_LIGHTPEN_DECAL` — 17 — as the
    /// "horizontal lightpen shift, **stored in $60D2**", so this is the same
    /// constant seen from the ROM's side. The monitor puts its default there
    /// during the boot and its calibration routine overwrites it with whatever
    /// the pen it just measured says. Reading it back is therefore the only
    /// check in this project that goes through the real routine: aim at the
    /// target the routine draws, and see what number it comes to.
    pub decal: u8,
    pub trap: Option<Trap>,
}

/// One thing the pen does: where it points, whether it is touching, and for
/// how long before the next.
#[derive(Debug, Clone, Copy)]
pub struct Move {
    pub at: Option<Point>,
    pub contact: bool,
    /// How many cycles to run with the pen like this.
    pub cycles: u64,
}

/// Runs to `boot`, then plays `moves` out one after another.
///
/// A sequence rather than a single aim, because one aim cannot show what this
/// is for: selecting the menu's second entry takes the pen on the entry's box,
/// and seeing what the program behind it does with the pen takes the pen
/// somewhere else afterwards. Nothing is timed against the machine — each move
/// simply lasts its own cycles.
///
/// Everything after the boot is counted together: what matters is what
/// happened once the pen was pointing, and the boot's own writes to video RAM
/// would drown it.
#[must_use]
pub fn point(roms: &Roms, cartridge: Option<Cartridge>, boot: u64, moves: &[Move]) -> Pointed {
    let mut system = System::new(Watching {
        inner: Machine::with_cartridge(&roms.monitor, &roms.mc6846, cartridge),
        arms: Vec::new(),
        reads: 0,
        cycles: 0,
    });

    let mut trap = None;
    // The boot, up to wherever the menu is by then.
    while trap.is_none() && system.cpu().cycles + MAME_RESET_CHARGE < boot {
        if let Err(t) = system.step() {
            trap = Some(t);
        }
    }

    let before = system.bus().inner.video_ram().to_vec();
    let reads_before = system.bus().reads;
    let arms_before = system.bus().arms.len();

    let mut instructions = 0;
    let mut interrupts = 0;
    for move_ in moves {
        system
            .bus_mut()
            .inner
            .set_light_pen(move_.at, move_.contact);
        let target = system.cpu().cycles + move_.cycles;
        while trap.is_none() && system.cpu().cycles < target {
            match system.step() {
                Ok(step) => match step.kind {
                    StepKind::Instruction => instructions += 1,
                    StepKind::Interrupt => interrupts += 1,
                    StepKind::Idle => {}
                },
                Err(t) => trap = Some(t),
            }
        }
    }

    let cycles = system.cpu().cycles + MAME_RESET_CHARGE;
    let watching = system.into_parts().1;
    let changed = watching
        .inner
        .video_ram()
        .iter()
        .zip(before.iter())
        .filter(|(a, b)| a != b)
        .count();

    Pointed {
        cycles,
        decal: watching.inner.peek(DECAL_BYTE),
        instructions,
        interrupts,
        arms_before_aiming: arms_before,
        arms: watching.arms,
        reads: watching.reads - reads_before,
        changed,
        machine: watching.inner,
        trap,
    }
}

/// The run, in words.
#[must_use]
pub fn report(pointed: &Pointed, moves: &[Move]) -> String {
    let mut s = String::new();
    for move_ in moves {
        let aimed = move_.at.map_or_else(
            || "nowhere -- off the picture".to_string(),
            |p| format!("({}, {})", p.x(), p.y()),
        );
        let _ = writeln!(
            s,
            "the pen was aimed at {aimed}, {}, for {} cycles",
            if move_.contact {
                "in contact"
            } else {
                "not touching"
            },
            move_.cycles
        );
    }
    let _ = writeln!(
        s,
        "  stopped at cycle {}, {} instructions and {} interrupts after aiming",
        pointed.cycles, pointed.instructions, pointed.interrupts
    );

    let armed = pointed.arms.len() - pointed.arms_before_aiming;
    if pointed.arms.is_empty() {
        s.push_str(
            "  the monitor never wrote $E7E4, so it never armed the pen: no \
             pulse can\n  reach it and the counter still answers from the \
             beam.\n",
        );
    } else {
        let _ = writeln!(
            s,
            "  {} writes to $E7E4, {} of them while pointing -- the monitor \
             arms the pen\n  for a frame at a time and disarms it again:",
            pointed.arms.len(),
            armed
        );
        for (cycle, value) in pointed.arms.iter().take(4) {
            let _ = writeln!(
                s,
                "    cycle {cycle}: ${value:02X}, which {} it",
                if value & 1 != 0 { "arms" } else { "disarms" }
            );
        }
    }
    let _ = writeln!(
        s,
        "  {} reads of the gate array while pointing",
        pointed.reads
    );
    let _ = writeln!(
        s,
        "  {} bytes of video RAM changed while pointing",
        pointed.changed
    );
    let _ = writeln!(
        s,
        "  $60D2 holds ${:02X} ({}), the monitor's own horizontal pen \
         calibration",
        pointed.decal, pointed.decal
    );
    if let Some(trap) = pointed.trap {
        let _ = writeln!(s, "  the CPU trapped: {trap:?}");
    }
    s.push_str(
        "  nothing here was compared against MAME. It is an observation of \
         our own\n  machine and says nothing about agreement with one.\n",
    );
    s
}
