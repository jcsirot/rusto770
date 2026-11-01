# Building a release

This document covers how the release binaries are produced, and why the build
is split the way it is. To run the emulator from a checkout, see the
[Quick start](../README.md#quick-start) instead.

## The two commands

Two commands, and the second one only on a Mac:

```sh
docker buildx build --output type=local,dest=dist .
./scripts/dist-macos.sh
```

Together they produce all four platforms, in one directory:

```text
dist/
  linux-x86_64/rusto770
  linux-x86_64/to7-tools
  linux-aarch64/rusto770
  linux-aarch64/to7-tools
  windows-x86_64/rusto770.exe
  windows-x86_64/to7-tools.exe
  windows-x86_64/rusto770-<version>-setup.exe
  macos-x86_64/rusto770.app
  macos-x86_64/rusto770
  macos-x86_64/to7-tools
  macos-x86_64/rusto770-<version>-macos-x86_64.dmg
  macos-aarch64/rusto770.app
  macos-aarch64/rusto770
  macos-aarch64/to7-tools
  macos-aarch64/rusto770-<version>-macos-aarch64.dmg
```

The two installers are the ones a person downloads: the `.dmg` for a Mac, the
`-setup.exe` for Windows. They are built from the same executables as the rest,
and the release publishes them as they are, beside the archives; see
[In CI](#in-ci).

**The binary is `rusto770` and the crate is `to7-desktop`.** On macOS that is
not a preference: `cargo run` starts the executable with no bundle around it,
and then AppKit titles the application menu with the process name, which is
the executable's file name. See `crates/to7-desktop/Cargo.toml`.

**On macOS the emulator is also an application bundle.** On macOS the name in
the menu bar, the icon in the Dock and the Finder, and the identity the system
files preferences under all come from a bundle; an executable alone has none of
the three. The bare `rusto770` is shipped beside it all the same, for the
command line, and `to7-tools` is a command-line tool and needs no bundle at
all. See "The macOS bundle" below.

The first command needs Docker with buildx and nothing else — no Rust
toolchain on the host, no development packages. The second needs Xcode's
command line tools, because it is the one that cannot be containerised.

Two programs are shipped: the emulator, and `to7-tools`, the converters
between a TO7/70's files and today's — a recorded `.wav` to a `.k7`, a `.k7` to
its BASIC listings and back, a picture to a tape that draws it. See
`crates/to7-tools/README.md`. `to7-dev-tools` is instrumentation for this
repository's own measurements and is not shipped, and `asm6809` is a library
with no binary target at all. The emulator embeds the two ROMs it needs
(6 KB), committed under `crates/to7-desktop/bundled/` and compiled in by
`include_bytes!`; the container's build context admits them because it admits
`crates/`. `roms/`, which holds the full romset and the cartridge, is still
kept out of it by `.dockerignore`.

## The container, and what it decides

The last stage of the `Dockerfile` is a `scratch` image holding nothing but the
binaries, which is why the build is driven with `--output` rather than
`docker run`: it writes them straight onto the host and leaves no container
behind.

The builder is pinned to `linux/amd64`, not inherited from the host. Without
that, the stage named `linux-amd64` quietly emits an arm64 binary on an Apple
Silicon machine — a stage that lies about what it produced. Everything is a
cross-build from one fixed builder instead, so the same three artifacts come
out anywhere; the price is emulation on an arm64 host, which Docker Desktop's
Rosetta backend makes cheap enough.

The display needs no development package, and that is not an oversight.
winit reaches X11 through `x11-dl` and Wayland through `wayland-sys`, both of
which `dlopen` their library at run time rather than linking it, and wgpu
reaches Vulkan the same way through `ash`. So the binary picks up whatever
display stack the machine running it actually has.

**The sound is the one exception.** cpal reaches the sound card through ALSA,
and `alsa-sys` *links* `libasound`, found by `pkg-config`. So the base stage
installs `libasound2-dev`, the aarch64 stage installs the arm64 one through
`dpkg`'s multiarch and points `pkg-config` at it with `PKG_CONFIG_LIBDIR`, and
the Linux binaries need `libasound.so.2` on the machine that runs them —
checked with `readelf`, it is the one library they need beyond libc, libm and
libgcc. Every desktop Linux has it: it is ALSA's own library, and PulseAudio
and PipeWire both answer through it. CI installs the same package for the
same reason.

Windows is built for the **GNU ABI** rather than MSVC. mingw-w64 is a Debian
package and needs nothing downloaded from Microsoft at build time, which is
what keeps the image reproducible and free of a click-through licence; the ABI
difference matters to someone linking C++ against us and to nobody running an
emulator. `+crt-static` links the runtime in, and the resulting `.exe` was
checked to import only system DLLs — it travels alone.

The installer, `rusto770-<version>-setup.exe`, is built in the same stage by
`makensis` from Debian's `nsis` package, from `installer/windows/rusto770.nsi`.
It is a compiler that runs on Linux and writes a Windows program, so it needs
no Windows machine. It copies both executables into `Program Files`, adds a
Start menu entry, and registers an uninstaller in Apps & Features. It asks for
administrator rights, because `Program Files` requires them. Uninstalling leaves
the save states, which live in the user's data folder. The installer is not
signed: SmartScreen warns about an unknown publisher until a certificate is
bought, which the project has not done.

### The Windows icon

Windows takes an executable's icon out of the `.exe` itself, where it is a
*resource* the linker puts in beside the code. `crates/to7-desktop/build.rs`
compiles one in with `winresource`, from `crates/to7-desktop/assets/rusto770.ico`,
and sets the properties Windows shows — `ProductName` and `FileDescription` are
`rusto770`, not the package's name. The resource compiler is mingw's
`x86_64-w64-mingw32-windres`, which comes with the linker the image already
installs. The taskbar takes its icon from the `.exe` by itself; the title
bar's is the window's own, and `main.rs` sets it from the same resource with
`winit`'s `Icon::from_resource(1, …)`, so there is no second copy of the
picture to decode.

The script does that only for a Windows target and only in a release build.
CI's Clippy step for Windows runs build scripts too, and has no `windres`;
neither does a Mac checking the Windows code. A release build without it fails,
rather than shipping an `.exe` without its icon.

The `.ico` is built by `scripts/make-icons.sh`, with the `.icns`, and
committed. It holds seven sizes, 16 to 256 px, drawn from the SVG cropped to the
drawing itself: the margin Apple's grid asks for would make the icon look small
in the Explorer.

## Why macOS is not in the image

Cross-compiling for macOS needs Apple's SDK, which is not redistributable and
whose licence ties it to Apple hardware; on top of that `pixels` reaches the
GPU through Metal, whose frameworks live in that same SDK. An image claiming
to build for macOS would either ship something it has no right to ship or
produce a binary that has never seen a Metal header.

So macOS is built where the SDK already is. `scripts/dist-macos.sh` does both
targets — the arm64 one natively, the x86_64 one as a cross-build the Xcode
toolchain supports out of the box — and writes them into the same `dist/` the
container does. It refuses to run anywhere but macOS, rather than letting
`rustup target add` succeed and the link fail in a pile of missing frameworks.

## The macOS bundle

`scripts/dist-macos.sh` wraps each macOS executable in `rusto770.app`, in the
layout Apple fixes:

```text
rusto770.app/
  Contents/
    Info.plist
    MacOS/rusto770
    Resources/rusto770.icns
```

`Info.plist` is `crates/to7-desktop/macos/Info.plist`, with its two version
strings filled in from `[workspace.package]` in `Cargo.toml` — the same version
`--version` and the About box print, so the Finder cannot show another. The
identifier is `org.chelonix.rusto770`, and it must never change once released:
it is what macOS files the application's preferences and permissions under.
`NSHighResolutionCapable` is set because a bundle without it is drawn at half
resolution and magnified on a Retina screen, blurring the pixel edges
`scale.rs` draws sharp.

`NSMicrophoneUsageDescription` is set although rusto770 records nothing,
because macOS asks the bundle for the microphone when it opens its sound
output through `cpal`. That was measured, and the claim goes no further than
the measurement: a bundle that only opens the default output with `cpal` and
plays silence is asked, with every `cpal` from 0.15 to 0.18, on the built-in
speakers and on earphones alike, and the bare executable run from a terminal
is not asked, because the terminal answers for it. Whether another of Apple's
output APIs would be spared the question was not tested. Refusing changes
nothing — the sound plays — so the key's text tells the user that.

The icon is `crates/to7-desktop/assets/rusto770.icns`, built from
`rusto770.svg` beside it by `scripts/make-icons.sh` and **committed**: the
script is run by hand when the SVG changes, so neither a release build nor CI
needs its tools. The same script writes the Windows `.ico`; see "The Windows
icon" above. It rasterises the SVG at the ten sizes an `.icns` holds with
`resvg` (`cargo install resvg`) and assembles them with `iconutil`.

The disk image, `rusto770-<version>-macos-<arch>.dmg`, is written by the same
script with `hdiutil`, one per architecture. It holds the bundle beside a link to
`/Applications`, so the window it opens on shows where to drag the application.
It holds the emulator only; `to7-tools` is a command-line tool and is not in it.
The version comes from the same place as the bundle's.

The bundle is signed **ad hoc** (`codesign --sign -`). That identifies nobody —
Gatekeeper still asks on first launch, as it did for the bare executable — but
it seals the executable, `Info.plist` and the icon together, and an arm64 Mac
refuses code whose signature does not cover what is there.

**The ROMs are built in**, so the bundle needs no romset; `--romset <ZIP>`
replaces them when given. The BASIC cartridge is still a command-line
argument, so a double-click starts the machine with an empty slot — the
`Machine` menu inserts one. The bundle is launched from a terminal with a
cartridge like this:

```sh
open dist/macos-aarch64/rusto770.app --args --cartridge "$PWD/roms/basic.m7"
```

The paths are absolute because `open` starts the application from `/`, not
from the current directory. That is why the bare `rusto770` ships beside the
bundle: `./rusto770 --cartridge roms/basic.m7` takes relative paths as typed. It is the
same program, without the icon and the bundle's identity.

## In CI

`.github/workflows/release.yml` runs the same two things: the image, and this
same script on a `macos-14` runner. The script is called rather than inlined,
so a release built on a runner and one built on a desk are the same build.

A third job collects the five artifacts, makes one archive per platform —
`.tar.gz`, or `.zip` for Windows — writes a `SHA256SUMS` beside them, and on a
`v*` tag publishes them as a release. It also runs on `workflow_dispatch`,
where the archives are named after the short SHA instead of a version and no
release is created.

`.github/workflows/installers.yml` builds the two installers on demand and
nothing else. It has no trigger but `workflow_dispatch` (Actions, "installers",
"Run workflow"), and two checkboxes choose which to build: the Windows
`-setup.exe`, from the Dockerfile's `windows-artifacts` stage on Ubuntu, and the
macOS `.dmg` files, from `scripts/dist-macos.sh` on `macos-14`. A macOS minute
is billed at ten times a Linux one, which is why this is not part of
`pr.yml`. The installers are kept as the `installer-windows` and
`installer-macos` artifacts; the macOS job also writes into the run summary
whether Finder laid the window out and whether the background is in each image.

Two other workflows build and test rather than release.
`.github/workflows/pr.yml` runs on every pull request and
`.github/workflows/main.yml` on every push to `main`; both run
`cargo fmt --all --check`, `cargo clippy --all-targets --all-features`,
`cargo test --all` and `cargo check -p m6809 --no-default-features` with
warnings denied, on Ubuntu, and `main.yml` adds a release build of the
workspace.

Both also run Clippy **for Windows**, on `to7-desktop` and `to7-tools`, with
`--target x86_64-pc-windows-gnu`. Code under `#[cfg(target_os = "windows")]`
is removed before it is checked, so an Ubuntu build never sees it; that is how
a call to an `unsafe` function in the Windows menu went unnoticed until the
first Docker build. Clippy checks without linking, so the step needs only
Rust's Windows standard library — no mingw, no Docker. The macOS half of the
menu is still checked only on a developer's Mac.
