//! The Windows executable's icon and properties, compiled into the `.exe`.
//!
//! `winresource` writes the resource script, has `windres` compile it, and
//! tells Cargo to link the result. It does nothing for any other target, and
//! nothing outside a release build, where a missing `windres` fails the build.
//!
//! The icon is `assets/rusto770.ico`, built from the SVG by
//! `scripts/make-icons.sh`. Design notes are in `docs/to7-desktop.md`.

use std::env;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/rusto770.ico");

    // The *target's* operating system, not the machine running this script.
    if env::var("CARGO_CFG_TARGET_OS")? != "windows" || env::var("PROFILE")? != "release" {
        return Ok(());
    }

    let icon = format!("{}/assets/rusto770.ico", env::var("CARGO_MANIFEST_DIR")?);
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(&icon);
    // `FileDescription` is what the Task Manager and "Open with" show.
    resource.set("ProductName", "rusto770");
    resource.set("FileDescription", "rusto770");
    resource.set("OriginalFilename", "rusto770.exe");
    // The licence is `Cargo.toml`'s. Not ASCII: `winresource` writes the
    // script as UTF-8 under `#pragma code_page(65001)`.
    resource.set(
        "LegalCopyright",
        "© 2026 Jean-Christophe Sirot — Apache-2.0",
    );
    // What to install depends on the target's Windows toolchain.
    let needs = match env::var("CARGO_CFG_TARGET_ENV")?.as_str() {
        "msvc" => {
            "`rc.exe` from the Windows SDK — `llvm-rc` when cross-compiling — or \
             its path in `RC_PATH`"
        }
        _ => {
            "mingw's `windres` and `ar` — `x86_64-w64-mingw32-windres` when \
             cross-compiling — or the path to them in `WINDRES` and `AR`"
        }
    };
    resource.compile().map_err(|error| {
        format!(
            "could not compile the Windows resources ({error}). A release build for \
             Windows needs {needs}"
        )
    })?;
    Ok(())
}
