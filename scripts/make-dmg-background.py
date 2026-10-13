#!/usr/bin/env python3
"""Draw the background of the macOS disk image, as `dist-macos.sh` uses it.

    python3 scripts/make-dmg-background.py

Writes `crates/to7-desktop/macos/dmg/background.tiff`, one file holding a
1x and a 2x (Retina) picture, which Finder picks between by screen. It is run
by hand when the design changes, and the TIFF is committed, the same way
`make-icons.sh` output is: a release build needs no image tools.

Nothing here depends on a Python package. The PNG is written with `zlib`,
and the TIFF is made by `tiffutil`, which ships with macOS, so this script
runs only on a Mac.

The layout is the Finder window's, in points: 660 x 400, with the application
on the left and the `Applications` folder on the right, both 128 points wide
and centred on y = 190 (see the AppleScript in `dist-macos.sh`). The arrow
sits between them, where a person drags from one to the other.
"""

import os
import struct
import subprocess
import sys
import tempfile
import zlib

WIDTH, HEIGHT = 660, 400
# Icon centres, in points, shared with the Finder layout in dist-macos.sh.
APP_X, FOLDER_X, ROW_Y = 165, 495, 190

# The palette of the icon, crates/to7-desktop/assets/rusto770.svg, on a light
# ground: the icon itself is nearly black, so a light background is what lets
# its edge show, and the arrow keeps the icon's blue.
BG_TOP = (0xF3, 0xF6, 0xFA)
BG_BOTTOM = (0xC9, 0xD7, 0xE8)
BLUE = (0x4C, 0x99, 0xED)
WHITE = (0xFF, 0xFF, 0xFF)

# Supersampling per axis, so the arrow's edges are not stair-stepped.
SAMPLES = 3


def inside_arrow(x, y):
    """Whether (x, y) falls in the arrow, in points.

    A shaft and a head, both centred on ROW_Y. The head starts where the shaft
    ends and its tip stops short of the Applications icon's left edge.
    """
    shaft_left, shaft_right, shaft_half = APP_X + 88, FOLDER_X - 100, 9
    head_left, head_tip, head_half = shaft_right, FOLDER_X - 66, 22
    if shaft_left <= x <= shaft_right and abs(y - ROW_Y) <= shaft_half:
        return True
    if head_left <= x <= head_tip:
        # Linear taper from the full head height to a point at the tip.
        half = head_half * (head_tip - x) / (head_tip - head_left)
        return abs(y - ROW_Y) <= half
    return False


def background_at(x, y):
    """The colour of the point (x, y) in points, before the arrow.

    A vertical gradient, with a soft white glow behind the arrow so the
    background is not flat where the eye lands.
    """
    t = y / HEIGHT
    base = [BG_TOP[i] + (BG_BOTTOM[i] - BG_TOP[i]) * t for i in range(3)]
    dx = (x - WIDTH / 2) / (WIDTH / 2)
    dy = (y - ROW_Y) / (HEIGHT / 2)
    glow = max(0.0, 1.0 - (dx * dx + dy * dy) ** 0.5) * 0.45
    return [base[i] + (WHITE[i] - base[i]) * glow for i in range(3)]


def render(scale):
    """Rows of RGB bytes for the picture at the given scale."""
    w, h = WIDTH * scale, HEIGHT * scale
    rows = []
    step = 1 / (scale * SAMPLES)
    count = SAMPLES * SAMPLES
    for py in range(h):
        row = bytearray()
        for px in range(w):
            r = g = b = 0.0
            for sy in range(SAMPLES):
                for sx in range(SAMPLES):
                    x = (px + (sx + 0.5) / SAMPLES) / scale
                    y = (py + (sy + 0.5) / SAMPLES) / scale
                    if inside_arrow(x, y):
                        c = BLUE
                    else:
                        c = background_at(x, y)
                    r += c[0]
                    g += c[1]
                    b += c[2]
            row += bytes((int(r / count), int(g / count), int(b / count)))
        rows.append(bytes(row))
    return w, h, rows


def png(w, h, rows):
    """A truecolour PNG from rows of RGB bytes."""

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    raw = b"".join(b"\x00" + row for row in rows)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    out_dir = os.path.join(here, "..", "crates", "to7-desktop", "macos", "dmg")
    os.makedirs(out_dir, exist_ok=True)
    out = os.path.join(out_dir, "background.tiff")

    with tempfile.TemporaryDirectory() as tmp:
        paths = []
        for scale, name in ((1, "background.png"), (2, "background@2x.png")):
            w, h, rows = render(scale)
            path = os.path.join(tmp, name)
            with open(path, "wb") as f:
                f.write(png(w, h, rows))
            paths.append(path)
            print(f"rendered {name}: {w}x{h}", file=sys.stderr)
        # `-cathidpicheck` checks that the second picture really is twice the
        # first, so a mis-sized @2x is refused rather than shown blurred.
        subprocess.run(
            ["tiffutil", "-cathidpicheck", *paths, "-out", out],
            check=True,
        )
    print(out)


if __name__ == "__main__":
    main()
