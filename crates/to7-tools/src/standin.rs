//! A deliberately crude TO7/70, so that there is something to compare against.
//!
//! **This is a stand-in that milestone 1 replaces.** `to7-core` — the real
//! memory map, the PIAs, the MC6846, the video — does not exist yet, and the
//! comparator needs a machine today. So: 64 KB of RAM with the two ROMs
//! dropped into it, nothing decoded, no banking, no peripherals.
//!
//! Its crudeness *is* the measurement. It will get the first instructions
//! right — they are plain ROM fetches and RAM writes — and diverge as soon as
//! banking or a peripheral matters, and where it stops is what says what to
//! build first. Making it cleverer would blur exactly that.
//!
//! Two concessions to reality, and no more. The two ROM windows ignore writes,
//! because a ROM is a ROM and letting the monitor overwrite its own code would
//! produce a divergence that says nothing about the TO7/70. And the RAM comes
//! up holding what MAME's RAM comes up holding — see [`POWER_ON`], which is
//! about the memory's *initial contents*, not about decoding it.

use std::fmt;
use std::io::Read as _;
use std::path::Path;

use m6809::Bus;

/// The monitor ROM: `$F000-$FFFF`, including the vectors at the top.
pub const MONITOR_BASE: u16 = 0xF000;

/// The MC6846's internal ROM: `$E800-$EFFF`.
pub const MC6846_ROM_BASE: u16 = 0xE800;

/// The two romset entries this machine needs, with the address each is loaded
/// at and the size it must have.
///
/// The names are MAME's, unchanged, so that a romset zip can be used as it
/// comes. The `to770a/` entries in the same archive are the other variant of
/// the set and are ignored.
const ROMS: [(&str, u16, usize); 2] = [
    ("to770.i29", MONITOR_BASE, 0x1000),
    ("tha010_ef6846p.i33", MC6846_ROM_BASE, 0x0800),
];

/// What the memory holds before the first instruction, as MAME's `to770` has
/// it at power-on.
///
/// Dumped rather than guessed, with `save ram.bin,0x0000,0x10000` typed into
/// the debugger of a freshly started `to770`:
///
/// ```text
/// $0000-$3FFF  39   the video RAM
/// $4000-$DFFF  FF   the base RAM and the extension
/// ```
///
/// A real machine's DRAM comes up holding whatever it feels like, so this is
/// not a fact about the hardware — it is the state of the oracle we are
/// compared against. It matters because the monitor reads RAM it has never
/// written: its fourth instruction is `CMPX <$FE`, testing for the warm-boot
/// marker `$A55A`, and with a zeroed memory that comparison sets a different
/// `C` from MAME's on the fourth line of the trace. Matching the fill removes
/// noise that would otherwise hide every divergence that actually matters.
///
/// A program whose behaviour depends on this fill is telling us something, and
/// what it is telling us is easier to hear with the two machines starting
/// from the same bytes.
const POWER_ON: [(u16, u16, u8); 2] = [(0x0000, 0x4000, 0x39), (0x4000, 0xA000, 0xFF)];

/// 64 KB of memory holding the monitor and the MC6846's ROM.
pub struct StandIn {
    /// Boxed rather than inline: 64 KB is more than a stack frame should hold.
    mem: Box<[u8]>,
}

impl fmt::Debug for StandIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StandIn").field("mem", &"[64 KB]").finish()
    }
}

impl StandIn {
    /// A machine with both ROMs in place, read out of a MAME romset zip.
    ///
    /// # Errors
    ///
    /// If the zip cannot be opened or read, if either entry is missing — the
    /// message then lists what the archive does hold — or if an entry is not
    /// the size it should be.
    pub fn from_romset(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut archive =
            zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))?;

        let mut machine = Self::at_power_on();

        for (name, base, size) in ROMS {
            if archive.index_for_name(name).is_none() {
                let held: Vec<&str> = archive.file_names().collect();
                return Err(format!(
                    "{}: no `{name}` in the romset; it holds {}",
                    path.display(),
                    held.join(", ")
                )
                .into());
            }
            let mut entry = archive.by_name(name)?;
            let mut bytes = Vec::with_capacity(size);
            entry.read_to_end(&mut bytes)?;
            if bytes.len() != size {
                return Err(format!(
                    "{}: `{name}` is {} bytes, expected {size}",
                    path.display(),
                    bytes.len()
                )
                .into());
            }
            machine.mem[base as usize..base as usize + size].copy_from_slice(&bytes);
        }

        Ok(machine)
    }

    /// An empty machine holding what MAME's holds before the first
    /// instruction. No ROM in it yet.
    fn at_power_on() -> Self {
        let mut machine = Self {
            mem: vec![0; 0x1_0000].into_boxed_slice(),
        };
        for (base, len, fill) in POWER_ON {
            let base = base as usize;
            machine.mem[base..base + len as usize].fill(fill);
        }
        machine
    }

    /// Whether `addr` falls in one of the two ROM windows.
    const fn is_rom(addr: u16) -> bool {
        addr >= MC6846_ROM_BASE
    }
}

impl Bus for StandIn {
    fn read(&mut self, addr: u16) -> u8 {
        self.mem[addr as usize]
    }

    fn write(&mut self, addr: u16, value: u8) {
        if !Self::is_rom(addr) {
            self.mem[addr as usize] = value;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `$E800` upwards is ROM in this machine, and the two windows are
    /// contiguous: everything from the MC6846's ROM to the vectors.
    #[test]
    fn the_two_rom_windows_meet_and_run_to_the_top_of_memory() {
        assert!(!StandIn::is_rom(MC6846_ROM_BASE - 1));
        assert!(StandIn::is_rom(MC6846_ROM_BASE));
        assert!(StandIn::is_rom(MONITOR_BASE));
        assert!(StandIn::is_rom(0xFFFF));
    }

    /// The monitor reads RAM it has never written, so what the RAM comes up
    /// holding is part of the comparison whether we like it or not.
    #[test]
    fn the_ram_comes_up_holding_what_mames_ram_holds() {
        let mut machine = StandIn::at_power_on();
        assert_eq!(machine.read(0x0000), 0x39, "the video RAM");
        assert_eq!(machine.read(0x3FFF), 0x39);
        assert_eq!(machine.read(0x4000), 0xFF, "the base RAM");
        assert_eq!(machine.read(0x60FE), 0xFF, "the warm-boot marker's address");
        assert_eq!(machine.read(0xDFFF), 0xFF);
    }

    #[test]
    fn rom_ignores_writes_and_ram_takes_them() {
        let mut machine = StandIn::at_power_on();
        machine.mem[MONITOR_BASE as usize] = 0x12;

        machine.write(MONITOR_BASE, 0x34);
        assert_eq!(machine.read(MONITOR_BASE), 0x12, "a ROM is a ROM");

        machine.write(0x2000, 0x34);
        assert_eq!(machine.read(0x2000), 0x34);
    }
}
