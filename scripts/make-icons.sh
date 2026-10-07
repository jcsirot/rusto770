#!/usr/bin/env sh
#
# The macOS and Windows icons, rebuilt from the SVG.
#
#     ./scripts/make-icons.sh
#
# Both platforms want the same picture at several sizes in one file, and
# neither reads SVG, so the SVG is rasterised first with `resvg`.
#
# - **macOS**: a `.app` takes its icon from an `.icns` in its `Resources/`,
#   named by `CFBundleIconFile` in its `Info.plist`. Ten pictures — every size
#   the Finder, the Dock and the Launchpad ask for, each in a 1x and a Retina 2x
#   version — assembled by `iconutil`.
# - **Windows**: an `.exe` carries its icon as a resource inside the file,
#   compiled in from an `.ico` by `crates/to7-desktop/build.rs`. Seven
#   pictures, from the 16 px of a list view to the 256 px of a large tile.
#
# This is run by hand when the SVG changes, and the two files it writes are
# committed. Neither tool is then needed to build a release: CI, the
# `Dockerfile` and `dist-macos.sh` use the files and never regenerate them.
set -eu

# `iconutil` ships with macOS and exists nowhere else.
if [ "$(uname -s)" != Darwin ]; then
  echo "make-icons.sh: iconutil is macOS-only; this is $(uname -s)." >&2
  exit 1
fi

# `resvg` does not ship with macOS. `sips` does, and reads SVG badly.
#
# `resvg` rather than librsvg's `rsvg-convert`: it is Rust, so `cargo` builds
# it in a minute on any Mac this project builds on. Homebrew has no bottles for
# older macOS releases, and on those `brew install librsvg` compiles LLVM from
# source first, which takes hours.
if ! command -v resvg >/dev/null 2>&1; then
  echo "make-icons.sh: resvg not found; install it with" >&2
  echo "    cargo install resvg" >&2
  exit 1
fi

# The `.ico` is assembled by a few lines of Python below: the format is a
# header, a directory and the PNGs one after another, and nothing that ships
# with macOS writes one.
if ! command -v python3 >/dev/null 2>&1; then
  echo "make-icons.sh: python3 not found; it comes with Xcode's command line tools" >&2
  exit 1
fi

# Run from the workspace root whatever the caller's directory, as
# `dist-macos.sh` does.
cd "$(dirname "$0")/.."

ASSETS="crates/to7-desktop/assets"
SVG="$ASSETS/rusto770.svg"
ICNS="$ASSETS/rusto770.icns"
ICO="$ASSETS/rusto770.ico"

# The intermediates do not belong in the tree, so they go in a temporary
# directory that is removed on the way out — failure included.
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# --- macOS ------------------------------------------------------------------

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

# --- Windows ----------------------------------------------------------------

# The SVG's `viewBox` leaves the margin Apple's grid asks for: the rounded
# square fills 824 of 1024 pixels, so that every icon in the Dock looks the same
# size. Windows has no such grid, and an icon with a tenth of empty space on
# each side looks small next to its neighbours in the Explorer. So the Windows
# pictures are drawn from a copy of the SVG cropped back to the drawing itself:
# the rounded square spans x 30–476 and y 19–475, and `25 19 456 456` is the
# square that holds it.
tight="$tmp/tight.svg"
sed 's/viewBox="[^"]*"/viewBox="25 19 456 456"/' "$SVG" > "$tight"

sizes="16 24 32 48 64 128 256"
for size in $sizes; do
  resvg -w "$size" -h "$size" "$tight" "$tmp/ico-$size.png"
done

# The layout is Microsoft's: a 6-byte header (reserved, type 1 for an icon, the
# count), then one 16-byte directory entry per picture, then the pictures. Each
# entry gives the width and height in one byte — 0 meaning 256 — the colour
# count and planes, 32 bits per pixel, the picture's length and where it
# starts. The pictures are PNGs as they are, which Windows has read since Vista.
python3 - "$ICO" "$tmp" $sizes <<'EOF'
import struct
import sys

out, tmp, sizes = sys.argv[1], sys.argv[2], [int(s) for s in sys.argv[3:]]
pngs = [open(f"{tmp}/ico-{size}.png", "rb").read() for size in sizes]

header = struct.pack("<HHH", 0, 1, len(pngs))
offset = len(header) + 16 * len(pngs)
entries = b""
for size, png in zip(sizes, pngs):
    edge = 0 if size == 256 else size
    entries += struct.pack("<BBBBHHII", edge, edge, 0, 0, 1, 32, len(png), offset)
    offset += len(png)

with open(out, "wb") as f:
    f.write(header + entries + b"".join(pngs))
EOF
echo "==> $ICO"
