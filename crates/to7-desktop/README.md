# to7-desktop

A TO7/70 in a window. A keyboard, a screen, the mouse as the light pen, the
speaker, and the machine running at its own speed — no joysticks.

## Running it

```sh
cargo run --release -p to7-desktop -- --cartridge roms/basic.m7
```

**`--release`, and it matters.** A debug build is far too slow to keep a
19.968 ms frame and the window stays empty long enough to look broken.

The cartridge is optional; without one the machine boots to the monitor.

A `.k7` cassette goes in with `--cassette`, and the names it holds are printed
before the window opens:

```sh
cargo run --release -p to7-desktop -- --romset roms/to770.zip \
    --cartridge roms/basic.m7 --cassette ~/tapes/something.k7
```

Then `LOAD` at BASIC's prompt. The tape is rewound and its motor is off until
a program asks for it, so it can be given at start-up whatever happens
afterwards; `Escape` rewinds it, because a reset here is a cold start. See `docs/cassette.md`.

It does not have to be given at start-up: on macOS and Windows the **Cassette
menu** puts one in at any time. See "The cassette menu" below.

**While a tape is loading you can see it.** A `LOAD` at 900 baud takes real
seconds, so the cursor becomes the host's waiting one for as long as the motor
turns, and the window's title carries how far the tape has got:

```
rusto770 – TO7/70 Emulator — HELLO.BAS — tape 43 %
```

That percentage is **how much of the tape has run past the head**, which is not
how much of a program has loaded: the motor also turns over the synchronisation
leaders between blocks, and over every other file on the tape that `LOAD` skips
on its way to the one it was asked for. On a tape carrying three programs,
finishing the first leaves it near a third. It says `tape` rather than
`loading` for exactly that reason.

The name beside it is shown only for a tape carrying **one** program. Nothing
in `to7-core` says which program the head is currently under, so naming the
first one on a tape of three would be a guess dressed up as a fact.

| option | what it does |
|---|---|
| `--romset <ZIP>` | a MAME romset zip to use instead of the ROMs built in |
| `--version` | the About box's text; `-V` gives the version alone |
| `--cartridge <IMAGE>` | a `.m7` image for the slot |
| `--cassette <IMAGE>` | a `.k7` image for the tape reader |
| `--save-dir <DIR>` | where save states are kept, instead of the user's data directory — see "Save states" |
| `--screenshot-dir <DIR>` | where screenshots are written, instead of `rusto770` in the user's pictures directory — see "The keys" |
| `--scale <N>` | the starting scale factor, 1 to 16, default 4 |
| `--mute` | start with the sound off; `Cmd`+`U` turns it back on |

## The menus

On macOS and Windows there is a menu bar. On Linux there is not, and nothing in
it is only there: see "Not on Linux" below.

### Exit

Windows has a `File` menu with `Exit`, which does what closing the window does.
macOS has its `Quit` in the application menu; elsewhere the window's close
button is the way out.

### About

`About rusto770`, in the application menu on macOS and under `Help` on Windows,
opens a box saying what this program is, which version it is, where its source
is and that it ships no ROM. The same words come out of `--version` on every
platform, and `Cmd`+`A` opens the same box — on Linux, where there is no dialog
either, it prints them on the terminal.

Three routes to one paragraph, and it is one string: `src/about.rs`, which is
also where the tests that keep its shape are.

### The cassette menu

On macOS and Windows there is a `Cassette` menu:

| entry | what it does |
|---|---|
| `Insert Cassette…` | the host's own file dialog, filtered to `.k7`. Cancelling changes nothing |
| `New Blank Tape` | a tape with nothing on it, to record on |
| `Eject Cassette` | takes the tape out. Greyed when the reader is empty |
| `Save Cassette` | writes what is on the tape out as a `.k7`. See "Recording a tape" below |
| `Play` | the head up. Ticked when nothing is being recorded |
| `Record` | the head down |
| `Rewind` | back to the start |

`Play` and `Record` are the two states of one head: exactly one of them is
ticked, and clicking `Play` lifts the head the way pressing PLAY on a deck
releases REC.

**Nothing is touched while the motor turns**, so every entry greys itself
during a `LOAD` or a `SAVE`. The machine would not mind — a tape can go in at
any time — but a tape pulled out mid-block makes BASIC report an I/O error
about the tape rather than about the person who pulled it, and a head lifted
mid-`SAVE` would cut the file short. The door of a running deck does not open.

`New Blank Tape`, `Eject Cassette`, `Record`, `Rewind` and `Save Cassette`
also have keys — see "The keys" below — and the keys ask the same question
before acting: there is nothing to grey on a keyboard. `Insert Cassette…` has
none, because it is a file dialog; without the menu, a tape goes in at
start-up with `--cassette`.

### Recording a tape

```
New Blank Tape  →  Record  →  10 PRINT"HI"  →  SAVE"HI"  →  Rewind  →  LOAD
```

Nothing is written without arming the head first: the machine drives the
timer's output pin whenever the monitor writes, and a deck that recorded of its
own accord would overwrite a tape someone only meant to play.

`Rewind` is there because writing leaves the head past what it wrote, so a
`LOAD` straight after a `SAVE` finds nothing — which is also what a real deck
does. A second `SAVE` follows the first on the tape for the same reason.

`Save Cassette` writes the bits the tape holds as a `.k7`, and **opens on the
name of the program on it**: a tape holding `HI.BAS` is offered as `HI.k7`. A
tape with several programs has no name, and the timestamp takes over. On macOS
and Windows the host's save dialog asks where; on Linux, which has no dialog
here, the file is written beside the program and its path printed. Nothing the
frontend writes by itself overwrites anything.

A tape with no block on it at all is refused rather than written out empty: a
`.k7` BASIC could never load is worse than a message.

A tape put in from the menu is the tape a later `Escape` rewinds and reloads:
the reset is a cold start with **the current** tape, not the one the machine
was launched with. A tape that was recorded on is that tape too: the head is
lifted just long enough to write out the burst under it, the deck takes back
what the machine wrote, and the new machine is armed again — REC is a button
on the deck, and a reset of the computer does not pop it.

### The Machine menu

`Machine` starts with `Reset Machine`, which does what the `Escape` key does:
it builds the machine again from the same ROMs, cartridge and tape, with the
tape rewound. Under it, `Insert Cartridge…` chooses a `.m7` and `Eject Cartridge` takes it out
(`Cmd`+`C`, greyed while the slot is empty); both start the machine again, as
a reset does, and both change which save state slots are on offer, because a
slot belongs to a ROM and cartridge pair — those of the other pair are still
on disk. `Sound` turns the sound off and on as `Cmd`+`U` does:
ticked while it plays, and greyed when there is no sound card to play it on.
Below those are two submenus, `Save State` and `Load State`, each
with `Slot 1` to `Slot 9`: the same nine slots `Cmd`+digit reaches. Every
`Save State` entry is usable; a `Load State` entry is greyed while its slot is
empty. See "Save states" below.

No menu entry anywhere carries a keyboard accelerator, the About included:
where an entry also has a key — as the About does — the key is bound in
`src/main.rs` with all the others. The shortcuts below are the whole of this
frontend's keyboard, and a second place where keys are bound is a second place
to check before adding one.

### Not on Linux

`muda`, which the menus are built on, attaches a menu to a **GTK** window, and a
`winit` window is not one — `winit` talks to X11 and Wayland directly. There is
nothing to attach to, so the dependency is gated to macOS and Windows in
`Cargo.toml` rather than carried and ignored. That also keeps `gtk3` and
`libxdo` out of the build entirely, which matters twice over: CI builds this
workspace on Ubuntu, and an emulator that grew a GTK dependency for a menu it
cannot show would have acquired a second subject for nothing.

`--cassette` and `--cartridge` still put a tape and a cartridge in at start-up
on every platform, `--version`
prints the About box's own text, the save state slots are all on the keyboard,
and no keyboard shortcut differs between them.

## Save states

Nine slots. `Cmd`+`1` to `Cmd`+`9` loads one; `Cmd`+`Option`+`1` to `9` —
`Alt` rather than `Option` off a Mac — saves to it. On macOS and Windows the
`Machine` menu does the same.

A save state is **the whole machine**: the CPU to the cycle, all of RAM, both
PIAs, the MC6846, the beam, which keys are down, where the light pen points,
and the tape in the reader with its head where it was — a slot saved in the
middle of a `LOAD` resumes in the middle of it. Loading one and carrying on is
indistinguishable from never having stopped, and `to7-core`'s tests hold it to
that step by step.

It is **not** the ROMs or the cartridge. Those are named by a fingerprint
instead, and a slot only loads into a machine built from the same ones: the
wrong monitor or a different cartridge is refused with a message, never
resumed. The running machine is left as it was whenever a load fails.

After a load, the tape in the reader is the save state's, and it is the one a
later `Escape` rewinds. The light pen follows the mouse again at once, as it
does after a reset.

### Where they are kept

In the user's data directory, as the platform defines one:

| platform | directory |
|---|---|
| Linux | `$XDG_DATA_HOME/rusto770/saves`, or `~/.local/share/rusto770/saves` |
| macOS | `~/Library/Application Support/rusto770/saves` |
| Windows | `%APPDATA%\rusto770\saves` — the roaming profile |

`--save-dir` puts them anywhere else. The directory is created by the first
save, and the one in use is printed at start-up. If the platform reports no
data directory at all and no `--save-dir` was given, saving says so rather
than writing into whatever directory the program was started from.

### Which slots belong to what

A slot file is named after the **configuration** it was saved with — the
cartridge's file name, or `nocart`, then eight hex digits fingerprinting the
ROMs and the cartridge:

```
basic-3fa2c91e-1.sav
basic-3fa2c91e-2.sav
nocart-8d04b7a1-1.sav
```

Only the running configuration's slots are offered, so starting with another
cartridge shows another nine. The cassette is not part of the name: it goes in
and out during a session, and it travels inside the save state.

A save state is about 131 KB with the reader empty, plus about 1.4 bytes for
each byte of tape — around 176 KB with a 32 KB game in the reader. The file
format is `to7-files`' `savestate` module, which also refuses a file that is
truncated, damaged, foreign, or from a newer version of this program. The whole
format, byte for byte, is in `docs/savestate.md`.

**Why `Option` and not `Shift`**: macOS takes `Cmd`+`Shift`+`3`, `4` and `5`
for its screenshots before an application sees them, which would have left
three slots that could not be saved from the keyboard.

## Where the ROMs go

**The two ROMs the machine needs are built in**, from
`crates/to7-desktop/bundled/`, and are not this project's work: see that
directory's `README.md` for whose they are and on what footing they are
redistributed. Nothing needs to be installed.

`--romset <ZIP>` replaces them with a MAME `to770` romset, read straight out
of the archive under MAME's own names — `to770.i29`, the monitor, and
`tha010_ef6846p.i33`, the MC6846's internal ROM. The archive can be used
exactly as it comes; nothing needs unpacking.

Everything else is not built in and is not in the repository. `roms/` is
gitignored and is where it is expected.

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
| `Cmd`+`U` | the sound off, or back on — m**u**te, because `M` is behind the same wall as `W` |
| `Cmd`+`S` | screenshot, written as `to7-<seconds>.png` in `Pictures/rusto770` |
| `Cmd`+`A` | the About box — on Linux, the same text on the terminal |
| `Cmd`+`1` … `9` | load that save state slot |
| `Cmd`+`Option`+`1` … `9` | save to that slot (`Alt` rather than `Option` off a Mac) |
| `Cmd`+`N` | a fresh blank tape, to record on |
| `Cmd`+`E` | take the tape out |
| `Cmd`+`R` | the recording head down, or up |
| `Cmd`+`B` | rewind — **b**ack to the start |
| `Cmd`+`K` | write the tape out as a `.k7` |
| `Cmd`+`C` | take the cartridge out — **c**artridge; the machine starts again |

The five deck keys matter more than the rest: Linux has no menu, so a key is
the only way to reach them there. `Cmd`+`B` rather than `W` because macOS
closes a window on `W`, and `H`, `M` and `Q` are behind the same wall.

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

It goes in `rusto770` inside the pictures directory each platform defines —
`~/Pictures` on macOS, the `Pictures` known folder on Windows,
`XDG_PICTURES_DIR` on Linux — or wherever `--screenshot-dir` says. The
directory appears with the first screenshot. Not the working directory, which
is where they used to go: the macOS `.app` starts in `/` and the Windows Start
menu shortcut in Program Files, and neither can be written to. A screenshot
that cannot be written says so in a dialog on macOS and Windows, and on the
terminal on Linux, which has no dialog here. `src/files.rs` has the rule and
its tests.

On macOS and Windows a system notification says where the screenshot went,
and **clicking it opens the file** in the host's default image viewer. It is
raised under the program's own name only, so it needs the installed program:
the `.app` on macOS, which asks for permission the first time; on Windows, the
program started from the Start menu entry the installer makes, and the click
counts while the toast is on screen. `cargo run` and a bare `.exe` raise
nothing. Linux has none. `src/notify.rs` says why each platform does it the way
it does.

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

**Saving, loading and screenshots say so on the picture.** For two seconds, at
the bottom left, on a darkened band: `SAVED TO SLOT 3`, `LOADED SLOT 3`,
`SLOT 3 IS EMPTY` or `SCREENSHOT SAVED`. A packaged build has no terminal to
print to, and a key press with no visible effect looks like one that did
nothing. Failures keep their dialog; the terminal lines are still printed.

The letters are drawn at the picture's own scale, so they are made of the same
size of pixel as the machine's, in an 8 x 8 font copied from
[font8x8](https://github.com/dhepper/font8x8) (public domain) — not the ROM's,
which is the machine's business. They go into the window and never into the
machine's frame, so a screenshot taken while one is up does not contain it.

## Sound

The machine's two sources — the buzzer and the 6-bit DAC — come out of the
host's default output device, through `cpal`, at whatever rate that device
runs. If there is no device, or it refuses, the reason is printed and the
emulator runs silent: a missing sound card costs the sound and nothing else.

On Linux that is ALSA, and building needs its development files —
`libasound2-dev` on Debian and Ubuntu — while running needs `libasound.so.2`,
which every desktop distribution has.

The sound runs about 60 ms behind the picture: that is the margin the buffer
between the machine and the sound card builds up before it plays, and what
lets it ride out a late frame without a gap. See `src/audio.rs` for the buffer
and for the filter that stands in for the board's coupling capacitor.

**Changing the output device while it runs** — a headset plugged in, another
choice in the system's sound settings — moves the sound to the new default.
On macOS `cpal` follows it by itself and the terminal says so. On Windows the
old stream dies, `cpal` says it "must be rebuilt", and the emulator opens the
new default device, at its own rate, with the sound still off if it was off: a
gap of a few tens of milliseconds while the new buffer fills.

The device is named on the terminal at start-up, with its rate, channels,
sample format and request sizes. When the sound stutters,
`RUSTO770_SOUND_STATS=1` adds a line a second saying what the buffer went
through: how low it got, how often it ran dry (`underrun`) and waited for its
margin (`wait`), how many samples overflow cut, how many requests the card
made and how large, and the longest gap between two frames of the machine and
between two requests of the card. A gap on the machine's side past the 60 ms
margin is the emulator stalling; one on the card's side, or more requests than
the rate accounts for, is the device.

**On macOS, the `.app` asks for the microphone.** It records nothing: macOS
asks when it opens its sound output through `cpal`, and the question says so.
Refusing changes nothing, and the sound plays. The bare `rusto770` started
from a terminal is not asked; the terminal answers for it. See `docs/build.md`
for what was measured, and what was not.

**A click that pops in earphones is the machine, not the emulator.** The
monitor's key click is eleven milliseconds of a 747 Hz tone on the buzzer, and
it ends with the buzzer the other way up from where it started: every key
press flips the speaker's resting level, and earphones that carry the bass
turn the flip into a pop. MAME does the same. A laptop's speakers barely
reproduce it.

## The loop, and the one decision in it

The machine runs at 1 MHz and a frame is 19 968 cycles — 50.08 Hz, which
divides into no host refresh rate. So the pacing is on the machine's clock:
run a frame's worth of cycles, present, and wait until that frame's deadline.
Every deadline is measured from one origin, so nothing drifts.

**When the host falls behind, the missed frames are dropped, not caught up.**
Catching up makes the machine lurch, and the sound did not change that: a
dropped frame leaves a short silence where the stall was, and a burst of
frames caught up would only overflow the sound's buffer back to the same
margin. The count is reported on the way out. `src/pace.rs` has the argument.

## What is not here, deliberately

No joysticks. No debugger, and no menu beyond the About box, the cassette's,
the save states' and the sound's — the menu bar has room for a `Debug` one and
it is deliberately empty until there is something to put in it.

And **no machine behaviour**. If something needs fixing about timing, the
keyboard matrix or a peripheral, it belongs in `to7-core`, where the tests and
the MAME comparisons can reach it. A frontend is where a quirk is easiest to
paper over, and one papered over here is invisible to every instrument this
project has.
