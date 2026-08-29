//! Reading the two TO7/70 ROMs out of a MAME romset zip.
//!
//! The file I/O lives here rather than in `to7-core`, which takes its ROMs as
//! bytes: the Thomson ROMs are not redistributable and are not in this
//! repository, so a machine that could only be built from a file could not be
//! tested at all.
//!
//! The entry names are MAME's, unchanged, so the archive can be used exactly
//! as it comes.

use std::io::Read as _;
use std::path::Path;

use to7_core::{MC6846_ROM_LEN, MONITOR_LEN};

/// The romset entry holding the monitor, `$F000-$FFFF`.
pub const MONITOR_ENTRY: &str = "to770.i29";

/// The romset entry holding the MC6846's internal ROM, `$E800-$EFFF`.
pub const MC6846_ENTRY: &str = "tha010_ef6846p.i33";

/// Both ROMs, at the sizes `to7-core` expects.
#[derive(Debug, Clone)]
pub struct Roms {
    pub monitor: [u8; MONITOR_LEN],
    pub mc6846: [u8; MC6846_ROM_LEN],
}

/// Reads both ROMs out of the romset zip at `path`.
///
/// # Errors
///
/// If the zip cannot be opened or read, if either entry is missing — the
/// message then lists what the archive does hold — or if an entry is not the
/// size it should be.
pub fn load(path: &Path) -> Result<Roms, Box<dyn std::error::Error>> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))?;

    let mut roms = Roms {
        monitor: [0; MONITOR_LEN],
        mc6846: [0; MC6846_ROM_LEN],
    };
    read_entry(&mut archive, path, MONITOR_ENTRY, &mut roms.monitor)?;
    read_entry(&mut archive, path, MC6846_ENTRY, &mut roms.mc6846)?;
    Ok(roms)
}

/// Reads one entry, which must be exactly `into.len()` bytes long.
fn read_entry<R: std::io::Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    path: &Path,
    name: &str,
    into: &mut [u8],
) -> Result<(), Box<dyn std::error::Error>> {
    if archive.index_for_name(name).is_none() {
        let held: Vec<&str> = archive.file_names().collect();
        return Err(format!(
            "{}: no `{name}` in the romset; it holds {}",
            path.display(),
            held.join(", ")
        )
        .into());
    }

    let mut bytes = Vec::with_capacity(into.len());
    archive.by_name(name)?.read_to_end(&mut bytes)?;
    if bytes.len() != into.len() {
        return Err(format!(
            "{}: `{name}` is {} bytes, expected {}",
            path.display(),
            bytes.len(),
            into.len()
        )
        .into());
    }
    into.copy_from_slice(&bytes);
    Ok(())
}
