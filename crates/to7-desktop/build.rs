//! The Windows executable's icon and properties, compiled into the `.exe`.
//!
//! Windows does not read an icon from beside a program: the Explorer takes it
//! out of the `.exe` itself, where it is a *resource* — a section the linker
//! puts in alongside the code. `winresource` writes the resource script, has
//! `windres` (mingw's resource compiler, which the `Dockerfile` already
//! installs with the linker) compile it, and tells Cargo to link the result.
//!
//! It does nothing for any other target, and nothing outside a release build.
//! CI's Clippy step for Windows runs this script too, and so would a developer
//! checking the Windows code on a Mac; neither has `windres`, and neither
//! produces an executable anybody runs. A release build is the one that ships,
//! so there it is not optional: a missing `windres` fails the build rather than
//! producing an `.exe` without its icon and with nobody the wiser.
//!
//! The icon is `assets/rusto770.ico`, built from the SVG by
//! `scripts/make-icons.sh` and committed, like the `.icns`.

use std::env;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/rusto770.ico");

    // The *target's* operating system, which is what the executable is for.
    // `cfg!(windows)` would be the machine running this script, and the
    // Windows release is cross-compiled from Linux.
    if env::var("CARGO_CFG_TARGET_OS")? != "windows" || env::var("PROFILE")? != "release" {
        return Ok(());
    }

    let icon = format!("{}/assets/rusto770.ico", env::var("CARGO_MANIFEST_DIR")?);
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(&icon);
    // `winresource` fills these from `CARGO_PKG_NAME`, which is the package,
    // `to7-desktop`. Windows shows `FileDescription` as the program's name in
    // the Task Manager and in "Open with", so it says what the executable and
    // the macOS bundle say. See `Cargo.toml` on why the binary is `rusto770`.
    resource.set("ProductName", "rusto770");
    resource.set("FileDescription", "rusto770");
    resource.set("OriginalFilename", "rusto770.exe");
    // The licence is `Cargo.toml`'s. Not ASCII: `winresource` writes the
    // script as UTF-8 under `#pragma code_page(65001)`, which `windres` reads.
    resource.set(
        "LegalCopyright",
        "© 2026 Jean-Christophe Sirot — Apache-2.0",
    );
    // What to install depends on which of Rust's two Windows toolchains the
    // target is, because `winresource` calls a different compiler for each.
    // The release is `gnu`, cross-compiled in the `Dockerfile`; `msvc` is what
    // `cargo build` picks by default on a Windows machine.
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
