//! The ROMs this executable carries inside itself.
//!
//! The monitor and the MC6846's internal ROM are 6 KB between them, and a
//! first launch that begins with "where is your zip" is a first launch that
//! ends there. They are committed under `bundled/` — which says whose they are
//! and on what footing, see its `README.md` — and compiled in with
//! `include_bytes!`, so the sizes are checked by the compiler: it yields a
//! reference to an array of exactly the file's length, and a file of any other
//! length does not fit the field.
//!
//! `to7-core` is not involved and does not change. It takes bytes, and this is
//! one more place they can come from, beside `to7_files::romset::load`, which
//! `--romset` still goes through and which wins when given.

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
