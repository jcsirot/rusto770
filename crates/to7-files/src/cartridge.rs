//! Reading a `.m7` cartridge image off disk.
//!
//! A Memo7 image is a raw dump: the bytes go to [`to7_core::Cartridge`]. The
//! file is checked when it is read, with the path in the message.

use std::path::{Path, PathBuf};

use to7_core::Cartridge;

/// A cartridge image read off disk, and where it came from.
#[derive(Debug, Clone)]
pub struct Image {
    /// Where it was read from.
    pub path: PathBuf,
    /// The file's name, without its directory. For messages.
    pub file: String,
    pub bytes: Vec<u8>,
}

impl Image {
    /// Reads an image, and checks it is one.
    ///
    /// The check is [`to7_core::Cartridge::load`]'s.
    ///
    /// # Errors
    ///
    /// If the file cannot be read, or is not a legal cartridge image.
    pub fn load(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Cartridge::load(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self {
            path: path.to_path_buf(),
            file: path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into(),
            ),
            bytes,
        })
    }

    /// The cartridge itself, for a machine.
    ///
    /// # Panics
    ///
    /// Never: [`Image::load`] has already accepted the bytes.
    #[must_use]
    pub fn cartridge(&self) -> Cartridge {
        Cartridge::load(&self.bytes).expect("the image was checked when it was read")
    }
}
