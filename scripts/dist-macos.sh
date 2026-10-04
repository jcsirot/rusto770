#!/usr/bin/env sh
#
# The two macOS builds, natively, into the same `dist/` the container writes.
#
#     docker buildx build --output type=local,dest=dist .
#     ./scripts/dist-macos.sh
#
# Together those two commands produce the full set of four platforms on one
# machine. This script exists because the container cannot: cross-compiling for
# macOS needs Apple's SDK, which is not redistributable and whose licence ties
# it to Apple hardware, and `pixels` reaches the GPU through Metal, whose
# frameworks live in that same SDK. So macOS is built where the SDK already is.
#
# What comes out is not a bare executable but an application bundle,
# `rusto770.app`: the executable, `crates/to7-desktop/macos/Info.plist` and the
# icon `scripts/make-icns.sh` builds. On macOS that is what carries a name, an
# identity and an icon — the Finder, the Dock and the application menu read
# them from the bundle, and an executable alone has none of the three.
#
# `.github/workflows/release.yml` runs this very script on a `macos-14`
# runner rather than inlining a copy of it, so a release built in CI and one
# built on a developer's Mac are the same build. What still has to agree by
# hand is the other half: the binary and the directory naming here and in
# the `Dockerfile`, which both say `rusto770` and `<platform>/`.
set -eu

# The shipped binary, and the same one as the Dockerfile's `BINARIES`:
# `to7-tools` (converters) and `to7-dev-tools` (this repository's own
# instrumentation) are not shipped, and `asm6809` is a library with no binary
# target. One name rather than a list, because a bundle is one application: a
# second shipped program would be a second bundle, with its own `Info.plist`
# and its own identifier, and that is a decision rather than a loop.
BINARY="rusto770"

# What goes in the bundle beside the executable.
PLIST="crates/to7-desktop/macos/Info.plist"
ICNS="crates/to7-desktop/assets/rusto770.icns"

# Where the container's `--output type=local,dest=...` put its own directories.
# Overridable so a caller who sends the container elsewhere can send this
# there too.
DIST="${DIST:-dist}"

# An x86_64 macOS binary is a cross-build even here, and the Xcode SDK carries
# both slices — but only on a Mac. On anything else `rustup target add` would
# succeed and the link would fail with a pile of missing frameworks, which is a
# worse way to learn this.
if [ "$(uname -s)" != Darwin ]; then
  echo "dist-macos.sh: macOS builds need macOS; this is $(uname -s)." >&2
  echo "Use the container for Linux and Windows, and CI for these two." >&2
  exit 1
fi

# Run from the workspace root whatever the caller's directory, so `dist/` lands
# beside `Cargo.toml` rather than beside `scripts/`.
cd "$(dirname "$0")/.."

# The version the bundle claims, from `[workspace.package]` in `Cargo.toml` —
# the same one `env!("CARGO_PKG_VERSION")` puts in `--version` and the About
# box, so the Finder cannot come to show a different one. Read out of that
# section and no other, and refused if it is not there, rather than writing an
# empty version into the bundle.
version=$(awk '
  /^\[workspace\.package\]/ { in_section = 1; next }
  /^\[/                      { in_section = 0 }
  in_section && /^version *=/ { gsub(/^version *= *"|".*$/, ""); print; exit }
' Cargo.toml)
if [ -z "$version" ]; then
  echo "dist-macos.sh: no version under [workspace.package] in Cargo.toml." >&2
  exit 1
fi

# aarch64 first: it is the native one on every Mac sold since 2020, so if
# something is wrong with the toolchain it fails on the cheap build.
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  # `${target%-apple-darwin}` is the architecture, and it is what names the
  # directory — `macos-aarch64`, `macos-x86_64` — matching the Dockerfile's
  # `linux-aarch64` and the rest.
  arch="${target%-apple-darwin}"
  out="$DIST/macos-$arch"

  echo "==> $target"
  # rust-toolchain.toml pins the channel; this only adds the target's std.
  rustup target add "$target"

  # `--locked` for the same reason the container uses it: a release build
  # resolves the dependencies `Cargo.lock` names, or it does not run.
  cargo build --release --locked --target "$target" --bin "$BINARY"

  # The layout is Apple's and is not negotiable: `Info.plist` at the top of
  # `Contents/`, the executable in `MacOS/` under the name `CFBundleExecutable`
  # gives, the icon in `Resources/` under the name `CFBundleIconFile` gives.
  # Built from nothing each time, so a file dropped from the bundle does not
  # survive in it from an earlier run.
  app="$out/$BINARY.app"
  rm -rf "${app:?}"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  cp "target/$target/release/$BINARY" "$app/Contents/MacOS/"
  cp "$ICNS" "$app/Contents/Resources/"
  sed "s/@VERSION@/$version/g" "$PLIST" > "$app/Contents/Info.plist"
  plutil -lint -s "$app/Contents/Info.plist"

  # An ad hoc signature: `-` is no identity at all, so this proves nothing about
  # who built it and Gatekeeper still asks on first launch, as it does for the
  # bare executable today. What it does is seal the bundle — executable,
  # `Info.plist` and resources together — and an arm64 Mac refuses to run code
  # whose signature does not cover what is there. The linker signs the bare
  # executable this way already; putting it in a bundle beside a new
  # `Info.plist` is what breaks that seal, so it is made again over the whole.
  codesign --force --sign - "$app"
  codesign --verify --strict "$app"
done

echo
echo "==> $DIST"
find "$DIST" -type f -print
