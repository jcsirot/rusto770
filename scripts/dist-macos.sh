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
# The emulator comes out not as a bare executable but as an application
# bundle, `rusto770.app`: the executable, `crates/to7-desktop/macos/Info.plist`
# and the icon `scripts/make-icons.sh` builds. On macOS that is what carries a
# name, an identity and an icon — the Finder, the Dock and the application menu
# read them from the bundle, and an executable alone has none of the three. The
# converters are a command-line tool and need none of that: they come out bare,
# beside the bundle.
#
# `.github/workflows/release.yml` runs this very script on a `macos-14`
# runner rather than inlining a copy of it, so a release built in CI and one
# built on a developer's Mac are the same build. What still has to agree by
# hand is the other half: the binary and the directory naming here and in
# the `Dockerfile`, which both say `rusto770` and `<platform>/`.
set -eu

# The emulator, which goes in the bundle, and the same name as in the
# Dockerfile's `BINARIES`. It also goes beside the bundle, bare: started from
# a terminal, `rusto770 --cartridge roms/basic.m7` takes its arguments and its working
# directory as typed, which `open rusto770.app --args` does not — `open` starts
# the application from `/`. That copy has no icon and no identity; it is the
# same program, for the command line.
APP="rusto770"

# The other shipped binaries, which are command-line tools and go *beside* the
# bundle as plain executables, the way they sit on the other three platforms.
# Together with `APP` this is the Dockerfile's `BINARIES`: the emulator and the
# converters. `to7-dev-tools` (this repository's own instrumentation) is not
# shipped, and `asm6809` is a library with no binary target.
#
# A tool could go *inside* the bundle instead, in `Contents/Helpers/`, and then
# install and update with the application as one object; but then it is
# reached by a path nobody types, and the bundle's seal has to be made inside
# out. Beside it, it goes wherever its user keeps such things.
TOOLS="to7-tools"

# What goes in the bundle beside the executable.
PLIST="crates/to7-desktop/macos/Info.plist"
# The disk image's background, drawn by `scripts/make-dmg-background.py`.
BACKGROUND="crates/to7-desktop/macos/dmg/background.tiff"
# Lays out the disk image's window in Finder: see that file.
LAYOUT="scripts/dmg-layout.applescript"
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

# A failure part-way through an image (a `set -e` exit after the attach, say)
# must not leave a volume mounted or a writable image on the disk. These are
# what the disk-image block below may have made, and the trap detaches and
# removes whichever of them exist. They are cleared as each one is finished.
mnt=""
stage=""
rw_dir=""
cleanup() {
  if [ -n "$mnt" ]; then
    hdiutil detach -quiet "$mnt" 2>/dev/null ||
      hdiutil detach -quiet -force "$mnt" 2>/dev/null || true
  fi
  if [ -n "$stage" ]; then rm -rf "${stage:?}"; fi
  if [ -n "$rw_dir" ]; then rm -rf "${rw_dir:?}"; fi
}
trap cleanup EXIT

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
  for bin in $APP $TOOLS; do
    cargo build --release --locked --target "$target" --bin "$bin"
  done
  mkdir -p "$out"
  for bin in $APP $TOOLS; do
    cp "target/$target/release/$bin" "$out/"
  done

  # The layout is Apple's and is not negotiable: `Info.plist` at the top of
  # `Contents/`, the executable in `MacOS/` under the name `CFBundleExecutable`
  # gives, the icon in `Resources/` under the name `CFBundleIconFile` gives.
  # Built from nothing each time, so a file dropped from the bundle does not
  # survive in it from an earlier run.
  app="$out/$APP.app"
  rm -rf "${app:?}"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  cp "target/$target/release/$APP" "$app/Contents/MacOS/"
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

  # The disk image a Mac user drags from: the bundle beside a link to
  # /Applications, on a window laid out the way a drag is meant to read. It
  # holds the emulator alone; `to7-tools` is a command-line tool and stays
  # beside the bundle, as in the archives. The name carries the version and
  # the architecture the way the archives do.
  #
  # `ditto` rather than `cp -R`: it is the copy Apple's own tools use for
  # bundles, and it keeps the extended attributes a signed bundle carries.
  dmg="$out/$APP-$version-macos-$arch.dmg"
  volname="$APP $version"
  stage=$(mktemp -d)
  ditto "$app" "$stage/$APP.app"
  ln -s /Applications "$stage/Applications"

  # The image is made writable first, because the window's layout is a set of
  # settings Finder writes into the image's `.DS_Store`, and a compressed
  # image cannot be written to. It is converted to a compressed one at the end.
  # The room is the staged size plus forty megabytes for the background and
  # Finder's own files.
  rw_dir=$(mktemp -d)
  rw="$rw_dir/rw.dmg"
  size=$(( $(du -sm "$stage" | cut -f1) + 40 ))
  hdiutil create -quiet -volname "$volname" -srcfolder "$stage" \
    -fs HFS+ -format UDRW -size "${size}m" -ov "$rw"
  rm -rf "${stage:?}"
  stage=""

  # Mounted where hdiutil puts it, under /Volumes, because Finder only knows
  # the disks it can see there: a mount anywhere else is refused by name
  # ("cannot get disk"). The mount point is read back rather than assumed,
  # since hdiutil adds a number to the name when another volume has it.
  mnt=$(hdiutil attach -readwrite -noverify -noautoopen "$rw" |
    awk -F'\t' '/Apple_HFS|Apple_APFS/ { print $3; exit }')
  test -n "$mnt"
  disk=$(basename "$mnt")
  # A folder whose name starts with a dot is hidden from the Finder, which is
  # what keeps the picture out of the window it is drawn behind.
  mkdir "$mnt/.background"
  cp "$BACKGROUND" "$mnt/.background/background.tiff"

  # Positions, size and background are set by Finder, through AppleScript. The
  # coordinates are the ones `scripts/make-dmg-background.py` draws the arrow
  # between. This needs a Finder to talk to: on a Mac it asks, once, for
  # permission to control Finder. Where there is no Finder session (a CI
  # runner, say) the layout is skipped and the image is still a working disk
  # image, plain instead of styled, so a release is not held up by it.
  if ! osascript "$LAYOUT" "$disk"
  then
    echo "dist-macos.sh: no Finder to lay out $disk; the image is plain." >&2
  fi
  # Finder writes `.DS_Store` when the window closes, and not before.
  sync
  hdiutil detach -quiet "$mnt" || hdiutil detach -quiet -force "$mnt"
  mnt=""

  rm -f "$dmg"
  hdiutil convert -quiet "$rw" -format UDZO -imagekey zlib-level=9 -o "$dmg"
  rm -rf "${rw_dir:?}"
  rw_dir=""
done

echo
echo "==> $DIST"
find "$DIST" -type f -print
