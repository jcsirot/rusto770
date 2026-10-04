#!/usr/bin/env sh
#
# The macOS icon, rebuilt from the SVG.
#
#     ./scripts/make-icns.sh
#
# A `.app` takes its icon from an `.icns` file in its `Resources/`, named by
# `CFBundleIconFile` in its `Info.plist`. An `.icns` is not one picture but ten:
# the same icon at every size the Finder, the Dock and the Launchpad ask for,
# each in a 1x and a Retina 2x version. `iconutil` assembles them, and it reads
# PNGs, not SVG, so the SVG is rasterised first with `resvg`.
#
# This is run by hand when the SVG changes, and the `.icns` it writes is
# committed. Neither tool is then needed to build a release: CI and
# `dist-macos.sh` copy the file and never regenerate it.
set -eu

# `iconutil` ships with macOS and exists nowhere else.
if [ "$(uname -s)" != Darwin ]; then
  echo "make-icns.sh: iconutil is macOS-only; this is $(uname -s)." >&2
  exit 1
fi

# `resvg` does not ship with macOS. `sips` does, and reads SVG badly.
#
# `resvg` rather than librsvg's `rsvg-convert`: it is Rust, so `cargo` builds
# it in a minute on any Mac this project builds on. Homebrew has no bottles for
# older macOS releases, and on those `brew install librsvg` compiles LLVM from
# source first, which takes hours.
if ! command -v resvg >/dev/null 2>&1; then
  echo "make-icns.sh: resvg not found; install it with" >&2
  echo "    cargo install resvg" >&2
  exit 1
fi

# Run from the workspace root whatever the caller's directory, as
# `dist-macos.sh` does.
cd "$(dirname "$0")/.."

ASSETS="crates/to7-desktop/assets"
SVG="$ASSETS/rusto770.svg"
ICNS="$ASSETS/rusto770.icns"

# The `.iconset` is an intermediate and does not belong in the tree, so it goes
# in a temporary directory that is removed on the way out — failure included.
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
iconset="$tmp/rusto770.iconset"
mkdir "$iconset"

# The names are `iconutil`'s and are not negotiable. The number in a name is
# the size in *points*; a Retina screen draws two pixels per point each way, so
# the `@2x` file holds twice as many pixels as its name says.
for points in 16 32 128 256 512; do
  pixels=$((points * 2))
  resvg -w "$points" -h "$points" "$SVG" \
    "$iconset/icon_${points}x${points}.png"
  resvg -w "$pixels" -h "$pixels" "$SVG" \
    "$iconset/icon_${points}x${points}@2x.png"
done

iconutil -c icns "$iconset" -o "$ICNS"
echo "==> $ICNS"
