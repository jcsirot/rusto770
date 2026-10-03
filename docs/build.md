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
  linux-aarch64/rusto770
  windows-x86_64/rusto770.exe
  macos-x86_64/rusto770
  macos-aarch64/rusto770
```

**The binary is `rusto770` and the crate is `to7-desktop`.** On macOS that is
not a preference: with no `.app` bundle to read a `CFBundleName` out of, AppKit
titles the application menu with the process name, which is the executable's
file name. See `crates/to7-desktop/Cargo.toml`.

The first command needs Docker with buildx and nothing else — no Rust
toolchain on the host, no development packages. The second needs Xcode's
command line tools, because it is the one that cannot be containerised.

Only the frontend is shipped. `to7-tools` is a set of converters and
`to7-dev-tools` is instrumentation for this repository's own measurements, and
`asm6809` is a library with no binary target at all. ROMs are neither built nor
bundled: they are not redistributable, `.dockerignore` keeps `roms/` out of the
build context entirely, and the binary reads a romset zip at run time.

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

Neither Linux stage installs a single development package, and that is not an
oversight. winit reaches X11 through `x11-dl` and Wayland through
`wayland-sys`, both of which `dlopen` their library at run time rather than
linking it, and wgpu reaches Vulkan the same way through `ash`. So the build
needs a libc and nothing more, and the binary picks up whatever display stack
the machine running it actually has.

Windows is built for the **GNU ABI** rather than MSVC. mingw-w64 is a Debian
package and needs nothing downloaded from Microsoft at build time, which is
what keeps the image reproducible and free of a click-through licence; the ABI
difference matters to someone linking C++ against us and to nobody running an
emulator. `+crt-static` links the runtime in, and the resulting `.exe` was
checked to import only system DLLs — it travels alone.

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

## In CI

`.github/workflows/release.yml` runs the same two things: the image, and this
same script on a `macos-14` runner. The script is called rather than inlined,
so a release built on a runner and one built on a desk are the same build.

A third job collects the five artifacts, makes one archive per platform —
`.tar.gz`, or `.zip` for Windows — writes a `SHA256SUMS` beside them, and on a
`v*` tag publishes them as a release. It also runs on `workflow_dispatch`,
where the archives are named after the short SHA instead of a version and no
release is created.

Two other workflows build and test rather than release.
`.github/workflows/pr.yml` runs on every pull request and
`.github/workflows/main.yml` on every push to `main`; both run
`cargo fmt --all --check`, `cargo clippy --all-targets --all-features`,
`cargo test --all` and `cargo check -p m6809 --no-default-features` with
warnings denied, on Ubuntu, and `main.yml` adds a release build of the
workspace.
