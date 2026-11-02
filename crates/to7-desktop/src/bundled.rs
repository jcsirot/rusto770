//! The ROMs this executable carries inside itself.
//!
//! The monitor and the MC6846's internal ROM, committed under `bundled/` (see
//! its `README.md` for whose they are) and compiled in with `include_bytes!`,
//! so the compiler checks their sizes. `--romset` goes through
//! `to7_files::romset::load` instead and wins when given.

use to7_files::Roms;

/// The ROMs of this build.
#[must_use]
pub fn roms() -> Roms {
    Roms {
        monitor: *include_bytes!("../bundled/to770.i29"),
        mc6846: *include_bytes!("../bundled/tha010_ef6846p.i33"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever is embedded must be a monitor: its reset vector, in the last
    /// two bytes, points inside the ROM itself (`$F000-$FFFF`).
    #[test]
    fn the_embedded_monitor_resets_into_itself() {
        let monitor = roms().monitor;
        let vector = u16::from_be_bytes([monitor[0xFFE], monitor[0xFFF]]);
        assert!(
            vector >= 0xF000,
            "reset vector {vector:#06X} is outside the monitor"
        );
    }
}
