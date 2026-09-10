# to7-desktop

A TO7/70 in a window. A keyboard, a screen, the mouse as the light pen, and the
machine running at its own speed — no sound and no joysticks.

## Running it

```sh
cargo run --release -p to7-desktop -- roms/to770.zip --cartridge roms/basic.m7
```

**`--release`, and it matters.** A debug build is far too slow to keep a
19.968 ms frame and the window stays empty long enough to look broken.

The cartridge is optional; without one the machine boots to the monitor.

A `.k7` cassette goes in with `--cassette`, and the names it holds are printed
before the window opens:

```sh
cargo run --release -p to7-desktop -- roms/to770.zip \
    --cartridge roms/basic.m7 --cassette ~/tapes/something.k7
```

Then `LOAD` at BASIC's prompt — **not** `CLOAD`, which BASIC 1.0 does not
have. The tape is rewound and its motor is off until a program asks for it, so
it can be given at start-up whatever happens afterwards; `Escape` rewinds it,
because a reset here is a cold start. See `docs/cassette.md`.

| option | what it does |
|---|---|
| `<ROMSET>` | the MAME romset zip, positional and required |
| `--cartridge <IMAGE>` | a `.m7` image for the slot |
| `--cassette <IMAGE>` | a `.k7` image for the tape reader |
| `--scale <N>` | the starting scale factor, 1 to 16, default 4 |

## Where the ROMs go

**They are not in this repository and never will be**: the Thomson ROMs are not
redistributable. `roms/` is gitignored and is where they are expected.

Two files are needed, read straight out of a MAME `to770` romset zip under
MAME's own names — `to770.i29`, the monitor, and `tha010_ef6846p.i33`, the
MC6846's internal ROM. The archive can be used exactly as it comes; nothing
needs unpacking.

A cartridge image is a raw Memo7 dump, bank *n* at offset *n* x 16 KB. A
cassette image is a `.k7`, which is just as copyrighted and goes in the same
place.

## The keys

The mapping is **symbolic**: the host key that produces `A` is the Thomson `A`,
whatever layout the host is set to. It is a table, one line per host key, in
`src/keymap.rs` — changing it is editing a list.

Letters, digits and `. , / * + - @` are themselves, and so are `! " # $ % & ' (
) : ; = > < ?`. Control and the four arrows are themselves.

**Where `"`, `(` and `)` come from is not obvious**, and it is why that second
list matters: the TO7/70 has no key of its own for any of them. They are the
shifted legends of `2`, `8` and `9`, which nothing but the machine could have
said. The table knows, so on the host they are simply themselves — type `"` and
you get `"`.

**The shift is the table's, not yours.** On an AZERTY keyboard a digit is typed
*with* shift, and the TO7/70's digits are unshifted — so passing your shift
through would mean `1` was not `1`, and the monitor would not start BASIC. Each
line of the table carries the shift state its character needs and asserts it on
every press. Typing `:` gives `:`, whatever your keyboard needed to make it.

That is measured rather than assumed. Held from reset, `1` starts BASIC and `1`
with shift does not; at the prompt, `PRINT` and shift-`PRINT` both give
`PRINT`, `* + - . , /` under shift give `:;=><?` — which are the shifted
legends MAME's port names give for the same six keys — and `1` to `9` under
shift give `!"#$%&'()`. Shift and `0` gives a blank, so nothing is mapped to
it, and `CONTROL` changes nothing about any of them.

What the machine does not have at all, on any key: `[ ] { } \ | ^ _ ~`.

The TO7/70 has five keys a modern keyboard does not, and these are **choices,
not measurements**:

| Thomson | host | why |
|---|---|---|
| `EFF` (erase) | Backspace | the host's erase key |
| `INS` (insert) | Tab | no counterpart; a key that is free |
| `ACC` (accent) | F1 | no counterpart |
| `CLEAR` | F2 | no counterpart |
| `STOP` | F3 | Escape would have been the obvious one — it is the reset |

The frontend keeps one key for itself and puts everything else behind the
**command modifier** — `Cmd` on a Mac, the Windows key elsewhere:

| key | what it does |
|---|---|
| `Escape` | reset — builds the machine again from the same ROMs, cartridge and tape, with the tape rewound |
| `Cmd`+`F` | borderless fullscreen, on and off |
| `Cmd`+`S` | screenshot, written as `to7-<seconds>.png` in the working directory |

Only `Escape` costs the machine a key, and a test keeps it out of the table.
The TO7/70 has no key like the command modifier — its modifiers are shift and
`CONTROL` — so nothing reaches the machine while it is held, and the shortcuts
take nothing away.

**Not the function keys**, which were the obvious choice and were wrong: macOS
binds F11 to Show Desktop and F12 to Notification Centre before an application
ever sees them. A shortcut the window system eats is a shortcut that does not
exist.

The shortcuts are matched on where the key **is**, not on what it produces: a
character is a meaning and belongs to the layout, and holding a modifier
changes what a key produces on most layouts anyway.

### One thing to check on macOS

`ACC`, `CLEAR` and `STOP` are on F1, F2 and F3, and macOS binds those to
brightness and Mission Control unless **Keyboard → "Use F1, F2, etc. keys as
standard function keys"** is on. Without it those three Thomson keys cannot be
pressed. Everything else — letters, digits, punctuation, Enter, Space, the
arrows, Backspace, Tab — is unaffected.

The screenshot is **the same PNG the tools produce**, from the same encoder in
`to7-files`: 320 x 200 indexed, one pixel per pixel, no border and no scaling.
That is the point of it beyond convenience — it turns something noticed by eye
into a file the comparison machinery can pick up.

**`Escape` is where the real RESET is.** The TO7/70 has a large RESET button at
the top left of the machine, which is where `Escape` sits on a modern keyboard.
Everything else here is mapped by what a key *means*; the reset is mapped by
where it *is*, on purpose.

What it does is a cold start — the machine built again from the same ROMs and
the same cartridge — rather than whatever the real button does. What that
button does to RAM has not been measured, and a frontend is not where that
question gets answered.

**There is no way to remap any of this yet.** The table in `src/keymap.rs` is
where such a thing would hook in: it is already data, one line per host key, so
what is missing is a way to read that list from somewhere else rather than a
different shape for it.

## The mouse is the light pen

Where the cursor is over the picture is where the pen points; the **left
button** held is the pen in contact. Nothing else about the mouse reaches the
machine.

A cursor on the letterbox bands is on the *border*, and a cursor outside the
window is nowhere at all — neither is a pixel of the picture, so both put the
pen down. It is not clamped to the nearest edge: a clamped pen would go on
pulsing as though it were aimed at the corner.

The only thing this crate does about the pen is undo its own arithmetic —
subtract the letterbox offsets, divide by the scale factor — and hand
`to7-core` a pixel or nothing. What a pulse is, when one fires and what the
counter reads is the machine's, in `to7_core::lightpen`.

Try it with BASIC 1.0 in the slot:

```basic
10 INPEN X,Y
20 IF X<0 THEN 10
30 PRINT X,Y
40 GOTO 10
```

`INPEN` fills two variables with the pen's position in points, and answers
`-1, -1` where there is no reading — which includes the picture's first line
and its last column, both of them real blind spots of the gate array rather
than anything about this frontend.

## The window

Resizable, and the picture fits itself to it: the largest **integer** factor
that fits, nearest-neighbour, centred, never below 1. Integer factors keep the
pixels crisp — anything else turns a sharp 8 x 1 attribute cell, which is what
the TO7/70's colour encoding is, into mush.

The bands left over are filled with **the machine's own border colour**, out of
the MC6846's port, so a program that changes the border changes the surround.

The factor is computed against the **physical** surface, so the picture is
sharp on a Retina display rather than soft on exactly the screens where
sharpness is the point. `--scale` is in logical pixels, because that is what
somebody asking for "4x" means by it.

**The pixels are square, and the real machine's are not.** 320 across a 4:3
screen makes them about 1.2 times taller than wide. Correcting it means
independent horizontal and vertical factors; it is a nicety rather than a need
and is not done.

## The loop, and the one decision in it

The machine runs at 1 MHz and a frame is 19 968 cycles — 50.08 Hz, which
divides into no host refresh rate. So the pacing is on the machine's clock:
run a frame's worth of cycles, present, and wait until that frame's deadline.
Every deadline is measured from one origin, so nothing drifts.

**When the host falls behind, the missed frames are dropped, not caught up.**
Nothing without sound needs emulated time to track wall time exactly, and
catching up makes the machine lurch. The count is reported on the way out. This
is the first thing audio will have to revisit.

## What is not here, deliberately

No sound, no joysticks, no cassette. No debugger, no menus, no file dialog.

And **no machine behaviour**. If something needs fixing about timing, the
keyboard matrix or a peripheral, it belongs in `to7-core`, where the tests and
the MAME comparisons can reach it. A frontend is where a quirk is easiest to
paper over, and one papered over here is invisible to every instrument this
project has.
