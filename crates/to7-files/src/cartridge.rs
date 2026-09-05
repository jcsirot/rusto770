//! Reading a `.m7` cartridge image off disk.
//!
//! A Memo7 image is a raw dump and nothing here interprets it: the bytes go
//! to [`to7_core::Cartridge`], which is what knows about banks and windows.
//! The one thing this adds is that the file is checked *when it is read*,
//! where the path is still at hand and can be in the message.

use std::path::{Path, PathBuf};

use to7_core::Cartridge;

/// A cartridge image read off disk, and where it came from.
#[derive(Debug, Clone)]
pub struct Image {
    /// Where it was read from. MAME needs it on its command line, and it is
    /// not part of the identity: the same image under two names is the same
    /// cartridge.
    pub path: PathBuf,
    /// The file's name, without its directory. For messages.
    pub file: String,
    pub bytes: Vec<u8>,
}

impl Image {
    /// Reads an image, and checks it is one.
    ///
    /// The check is `to7-core`'s: a file this refused would be refused by the
    /// machine too, and it is better refused here, where the path can be in
    /// the message.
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
