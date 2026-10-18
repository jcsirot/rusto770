# syntax=docker/dockerfile:1.7

# Release builds for the three platforms a Linux container can honestly reach:
# Linux x86_64, Linux aarch64 and Windows x86_64. The two macOS targets are
# *not* here, and their absence is deliberate — see the note at the bottom of
# this file and `.github/workflows/release.yml`, which builds them natively.
#
# The whole thing is meant to be driven with `--output`, not `docker run`:
#
#     docker buildx build --output type=local,dest=dist .
#
# The last stage is a `scratch` holding nothing but the binaries, so that
# command drops them straight into `dist/` on the host.

# The toolchain is pinned by `rust-toolchain.toml` (1.90, the declared MSRV),
# and this base image is pinned to the same version so the container is not
# quietly building against something newer than what CI checks. Bump the two
# together.
#
# `--platform=linux/amd64` pins the *build* architecture as well, and it is not
# decoration: without it the image inherits the host's architecture, and the
# stage below named `linux-amd64` would quietly produce an arm64 binary on an
# Apple Silicon machine. Everything here is a cross-build from one fixed
# builder instead, so the same three artifacts come out on any host. The price
# is emulation on an arm64 host; Docker Desktop's Rosetta backend makes that
# cheap enough, and CI runs on amd64 where it costs nothing.
FROM --platform=linux/amd64 rust:1.90-bookworm AS base

# `cargo build` in a container has no reason to look at a terminal.
ENV CARGO_TERM_COLOR=never

# The sound, for the builder's own architecture. cpal reaches the sound card
# through ALSA on Linux, and `alsa-sys` *links* `libasound`, found by
# `pkg-config` — unlike the display stack below, which is opened at run time.
# Installed here rather than in `linux-amd64` because `cargo fetch` does not
# need it but every Linux stage does, and the Windows stage simply never asks.
RUN apt-get update \
 && apt-get install --no-install-recommends -y libasound2-dev pkg-config \
 && rm -rf /var/lib/apt/lists/*

# The binaries this workspace has that anyone would want to run: the
# emulator, and `to7-tools`, the converters between a TO7/70's files and
# today's — a `.wav` recording, a `.k7`, a `.bas`, a picture — which is what
# somebody with a tape and the emulator reaches for next. `to7-dev-tools`
# (instrumentation for this repository's own measurements) is not shipped, and
# `asm6809` is a library with no binary target at all — its own documentation
# calls it a test tool rather than a product, and giving it a command-line front
# end is a feature, not a packaging decision. Whatever is in this list is in
# `scripts/dist-macos.sh` too: they are the two halves of the same decision
# and have to agree. That script also wraps the emulator in a `.app`, beside
# the plain executables it ships as here.
ENV BINARIES="rusto770 to7-tools"

WORKDIR /src

# The dependency graph, without the sources. This layer is what makes an
# edit-and-rebuild cheap: it only changes when `Cargo.lock` or a manifest
# does. Everything below re-runs on every source change.
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates/asm6809/Cargo.toml crates/asm6809/
COPY crates/m6809/Cargo.toml crates/m6809/
COPY crates/to7-core/Cargo.toml crates/to7-core/
COPY crates/to7-desktop/Cargo.toml crates/to7-desktop/
COPY crates/to7-dev-tools/Cargo.toml crates/to7-dev-tools/
COPY crates/to7-files/Cargo.toml crates/to7-files/
COPY crates/to7-tools/Cargo.toml crates/to7-tools/
# Cargo refuses to read a manifest whose targets do not exist on disk, so the
# dependency-only layer needs a source file per crate to parse at all. They are
# overwritten by the real ones below; the list is every crate's `src/lib.rs`
# plus a `src/main.rs` for the three crates that declare a binary, and it must
# not name a file the real crate does not have — a stray `main.rs` would
# survive the copy and become a phantom binary target.
RUN set -eux; \
    for crate in asm6809 m6809 to7-core to7-desktop to7-dev-tools to7-files to7-tools; do \
      mkdir -p "crates/$crate/src"; \
      : > "crates/$crate/src/lib.rs"; \
    done; \
    for crate in to7-desktop to7-dev-tools to7-tools; do \
      echo 'fn main() {}' > "crates/$crate/src/main.rs"; \
    done
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo fetch --locked

COPY crates crates

# --- Linux x86_64 -----------------------------------------------------------
#
# Native to the pinned builder, and the display needs no development packages
# at all. That is not luck: winit reaches X11 through `x11-dl` and Wayland
# through `wayland-sys`, both of which `dlopen` their library at runtime rather
# than linking it, and wgpu reaches Vulkan the same way through `ash`. So the
# resulting binary picks up whatever display stack the user's machine actually
# has, and adding `libx11-dev` here would change nothing except the image size.
#
# **The sound is the one exception.** `alsa-sys` links `libasound.so.2`, so the
# build needs `libasound2-dev` — installed in the base stage above — and the
# binary needs `libasound2` on the machine that runs it. Every desktop Linux
# has it: it is ALSA's own library, and PulseAudio and PipeWire both answer
# through it.
FROM base AS linux-amd64
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,sharing=locked \
    set -eux; \
    for bin in $BINARIES; do cargo build --release --locked --bin "$bin"; done; \
    mkdir -p /out/linux-x86_64; \
    for bin in $BINARIES; do cp "target/release/$bin" /out/linux-x86_64/; done

# --- Linux aarch64 ----------------------------------------------------------
#
# Cross-compiled. For the same reason as above the display needs only a cross
# linker and its libc sysroot, and no multiarch dance for X11 or Wayland,
# because nothing links against them. `libc6-dev-arm64-cross` is named
# separately because `--no-install-recommends` drops it: without it the
# compile succeeds and the link fails looking for `Scrt1.o`.
#
# The sound does need the multiarch dance, and only for ALSA: the arm64
# `libasound2-dev`, from the arm64 architecture added to `dpkg`, and
# `pkg-config` pointed at the arm64 `.pc` files *instead of* the builder's —
# `PKG_CONFIG_LIBDIR` replaces the search path where `PKG_CONFIG_PATH` would
# only add to it, so an amd64 `alsa.pc` cannot be picked up by mistake. Its
# `-L` names the multiarch directory, which is how the cross linker finds the
# arm64 `libasound.so`.
FROM base AS linux-arm64
RUN dpkg --add-architecture arm64 \
 && apt-get update \
 && apt-get install --no-install-recommends -y \
      gcc-aarch64-linux-gnu libc6-dev-arm64-cross libasound2-dev:arm64 \
 && rm -rf /var/lib/apt/lists/*
RUN rustup target add aarch64-unknown-linux-gnu
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
    PKG_CONFIG_ALLOW_CROSS=1 \
    PKG_CONFIG_LIBDIR=/usr/lib/aarch64-linux-gnu/pkgconfig:/usr/share/pkgconfig
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,sharing=locked \
    set -eux; \
    for bin in $BINARIES; do \
      cargo build --release --locked --target aarch64-unknown-linux-gnu --bin "$bin"; \
    done; \
    mkdir -p /out/linux-aarch64; \
    for bin in $BINARIES; do \
      cp "target/aarch64-unknown-linux-gnu/release/$bin" /out/linux-aarch64/; \
    done

# --- Windows x86_64 ---------------------------------------------------------
#
# The GNU ABI rather than MSVC: mingw-w64 is in Debian and needs nothing
# downloaded from Microsoft at build time, which is what keeps this image
# reproducible and free of an EULA click-through. The cost is the ABI, which
# matters to a C++ consumer linking against us and to nobody running an
# emulator.
#
# `-C target-feature=+crt-static` links the mingw runtime in, so the `.exe`
# does not need `libgcc_s_seh-1.dll` and friends sitting next to it.
#
# The installer is built here too, by `makensis` from Debian's `nsis`: it is a
# compiler that runs on Linux and writes a Windows `.exe`, so it needs no
# Windows machine and no Wine. It packs the two executables above into one
# `rusto770-<version>-setup.exe` beside them.
FROM base AS windows-amd64
RUN apt-get update \
 && apt-get install --no-install-recommends -y gcc-mingw-w64-x86-64 nsis \
 && rm -rf /var/lib/apt/lists/*
RUN rustup target add x86_64-pc-windows-gnu
ENV CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
    CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C target-feature=+crt-static"
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,sharing=locked \
    set -eux; \
    for bin in $BINARIES; do \
      cargo build --release --locked --target x86_64-pc-windows-gnu --bin "$bin"; \
    done; \
    mkdir -p /out/windows-x86_64; \
    for bin in $BINARIES; do \
      cp "target/x86_64-pc-windows-gnu/release/$bin.exe" /out/windows-x86_64/; \
    done

# The installer's source, which the build context does not otherwise carry.
COPY installer installer
# The version is the workspace's, the one `--version` and the macOS bundle
# carry, so the installer's name and its version resource cannot disagree with
# them. `[workspace.package]` is the manifest's only `version =` line. The installer is written into the same directory as the two
# executables it packs, which is where the `artifacts` stage picks it up.
RUN set -eux; \
    version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml); \
    test -n "$version"; \
    makensis -V2 \
      -DVERSION="$version" \
      -DBINDIR=/out/windows-x86_64 \
      -DICON=/src/crates/to7-desktop/assets/rusto770.ico \
      -DOUTFILE="/out/windows-x86_64/rusto770-$version-setup.exe" \
      installer/windows/rusto770.nsi

# --- Windows only -----------------------------------------------------------
#
# The same `scratch` idea for the Windows stage alone, which is what the
# `installers` workflow builds: `--target windows-artifacts` writes
# `windows-x86_64/` and does not compile the two Linux targets. It sits above
# `artifacts` on purpose: the last stage in the file is the default target.
FROM scratch AS windows-artifacts
COPY --from=windows-amd64 /out/ /

# --- The artifacts ----------------------------------------------------------
#
# `scratch`, so `--output type=local,dest=dist` writes the binaries and only
# the binaries. This stage is the default target: `docker buildx build .` with
# no `--target` builds all three above, because each is copied from here.
#
# The two macOS targets are missing and cannot be added. Cross-compiling for
# macOS needs Apple's SDK, which is not redistributable and whose licence ties
# it to Apple hardware; on top of that, `pixels` reaches the GPU through Metal,
# whose frameworks live in that same SDK. An image claiming to build for macOS
# would either ship something it has no right to ship or produce a binary that
# has never seen a Metal header. So the macOS builds run natively on a macOS
# runner instead — `.github/workflows/release.yml` is where the four platforms
# are finally assembled into one set.
FROM scratch AS artifacts
COPY --from=linux-amd64   /out/ /
COPY --from=linux-arm64   /out/ /
COPY --from=windows-amd64 /out/ /
