# to7-desktop: design notes

Design decisions behind the `to7-desktop` crate, the platform quirks its
workarounds answer and the questions it leaves open. The source comments say
what the code does; this document says why it is shaped that way. How each part
was checked is in [verification.md](verification.md#frontend). The release
build, the bundle and the installers are in [build.md](build.md).

## Contents

1. [Scope](#scope)
2. [Pacing](#pacing)
3. [Presentation](#presentation)
4. [The on-screen display](#the-on-screen-display)
5. [The keyboard](#the-keyboard)
6. [The light pen](#the-light-pen)
7. [Sound](#sound)
8. [The cassette deck](#the-cassette-deck)
9. [Save states and files](#save-states-and-files)
10. [The menu and the dialogs](#the-menu-and-the-dialogs)
11. [Notifications](#notifications)
12. [About, the embedded ROMs and the binary's name](#about-the-embedded-roms-and-the-binarys-name)
13. [Windows](#windows)
14. [Dependencies](#dependencies)
15. [Known open questions](#known-open-questions)

## Scope

**No machine behaviour lives here.** `to7-desktop` is a window, a keyboard and
the machine running at its own speed: 19 968 cycles, present, wait for the
frame's own deadline. If timing, the keyboard matrix or a peripheral needs
fixing, it goes in `to7-core`, where the tests and the MAME comparisons can
reach it. A frontend is where a quirk is easiest to paper over, and a quirk
papered over here is invisible to every instrument the project has built.

What is left is small enough to test: the best-fit integer scaling and its
centring (`scale`), the pacing arithmetic (`pace`), the key table (`keymap`),
the cassette deck's bookkeeping (`transport`), where save states and
screenshots go (`states`, `files`), the buffer and filter in front of the sound
card (`audio`), the on-screen messages (`osd`) and the About text (`about`).

**Nothing in the library opens a window, and no test does either.** A test that
needs a display does not run on a build machine and gets deleted the first time
it is inconvenient. The window, the event pump, the sound card, the menu, the
dialogs and the notifications are in the binary (`main.rs`, `speaker.rs`,
`notify.rs`), kept as thin as they can be so that what they contain is obvious
by reading. Anything in them that has a rule — which menu entries are usable,
where a file goes, what a key means — is a function in the library that the
binary only obeys.

**Whatever the menu offers stays reachable from the command line and the
keyboard on every platform.** Linux has no menu and no file dialog, so that is
the condition on anything going into one: `--cassette`, `--cartridge` and
`--romset` put things in at start-up, and every menu entry has a shortcut or a
printed equivalent. A feature that existed on two platforms out of three would
be a frontend with two behaviours to remember.

## Pacing

**The machine is paced on its own clock, not the display's.** The TO7/70 runs
at 1 MHz and a frame is 19 968 cycles, so 50.08 Hz. The host's display is 60 Hz
or 120 or something else entirely, and none of them divides. Presenting once per
host refresh would run the machine at the wrong speed; presenting once per
machine frame and waiting for the machine's own deadline runs it at the right
one. The loop runs in `ControlFlow::Poll` for the same reason: the machine has
somewhere to be every 19.968 ms whether or not anything happened, and
`about_to_wait` decides how long to give the host in between.

**Every deadline is measured from one origin.** Frame *n* is due at
`n * FRAME` after the loop started, a multiplication and not a running sum.
Adding a frame's worth to "now" each time would accumulate every overshoot, and
`thread::sleep` overshoots by up to a millisecond, which is 5 % of a frame; a
sum drifts visibly after a few thousand frames and a product cannot drift at
all.

**A wait is slept a margin short and spun out.** `thread::sleep` lands within a
millisecond at best, so sleeping the whole remaining time overshoots the
deadline about as often as it meets it. The loop hands everything above a
two-millisecond margin back to the host and spins the rest: a sliver of one
core, and it lands where the arithmetic says. Two milliseconds is more than the
overshoot a sleep typically has and a tenth of a frame.

**When the host stalls, frames are dropped, not caught up.** A stall (a window
drag, a compositor hiccup, a debugger) leaves several deadlines already past.
Running the missed frames back to back would make the machine visibly lurch, and
the sound card does not need it: it needs a supply that does not run dry in the
ordinary course of things and a decision about what to play when it does, both
of which are `audio`'s. Dropped frames are frames the machine never ran, so they
leave no samples; the buffer runs dry, fades, and plays again once it has
rebuilt its margin, a gap of a few tens of milliseconds where the stall was.
Catching up would hand the buffer a burst of frames that overflows it and is cut
back to the same margin: the same gap plus a lurch on the screen.

The threshold for giving up is one whole frame. Being a little late is normal (a
sleep that overshot, a present that took longer than usual) and the answer is to
run at once, which lets the next deadline pull the loop back into step. More
than a frame late means the deadlines in between cannot be met at all, and
pretending otherwise only moves the backlog forward. The drops are counted and
reported at exit, because a frontend that silently drops frames is one nobody
can tell is running slowly.

**An instruction's overrun is carried into the next frame.** A step cannot be
interrupted part-way, so every frame overruns by up to one instruction. Started
from zero each time the overruns add up: a loop of two- and three-cycle
instructions runs 19 970 cycles a frame, a tenth of a millisecond ahead every
second. The picture cannot show that and the sound card can, as samples it was
not expecting. With the carry the machine runs as many cycles as the frames
hold, to within one instruction.

**The clock is re-origined after anything modal.** The file and message dialogs
hold the event loop for as long as somebody takes to answer, seconds or
minutes. `pace` would then see every deadline in that gap as missed, drop them
all and report thousands of abandoned frames at exit as though the emulator
could not keep up. It kept up perfectly; nobody was asking it to run. So every
path that can open a dialog (the menu entries, `Cmd`+`K`, the About box, a
reported failure) starts the count again, as `resumed` does for the time the
window system takes to come up. The menu is served at the top of
`about_to_wait`, before the pacing, so the frame that follows is the first of
the new count and none of `pace`'s arithmetic sees the gap.

**The pacing is on the host's clock, not the sound card's.** Pacing the machine
on the card is the other school, and a defensible one. It is not this one
because everything in `pace` is built and tested on the host's clock, and
because the sound is optional: a machine with no sound card has to run as well.
The two clocks differ and the buffer takes up the difference; see
[Sound](#sound).

## Presentation

**`pixels` carries the buffer to the GPU; the scaling is ours.** The frontend
started on `softbuffer`, the smaller dependency and the right first choice,
since a CPU-side buffer blitted across is what this is. It was measured and it
did not hold: its `present` costs about 12.5 ns a pixel on macOS, linear in the
window's area, so a 2560 x 1600 Retina surface takes 52 ms and caps the default
window at 20 Hz against a 19.968 ms frame. Drops went from 699 in 1430 frames to
110 in 1020, all of them in the first two seconds (see
[verification.md](verification.md#frontend)). What `pixels` is *not* used for is
scaling: the frame is drawn at the window's own size by `scale.rs`, which has
tests, and `pixels` carries the result across and nothing more. Its buffer is
the window's physical size and is resized with the surface.

**The scale is the largest integer factor that fits, centred.** Integer factors
and nearest-neighbour keep the pixels crisp; anything else turns a sharp 8 x 1
attribute cell, which is what the TO7/70's colour encoding actually is, into
mush. A window smaller than the picture shows it at one pixel per pixel and
clips it, which is better than showing nothing and far better than a fractional
factor. The window is resizable and the picture refits itself, so `--scale` is
only the window's starting size. Four is the default: 1280 x 800 is big enough
to read on a normal display without filling it, and 3x is cramped while 5x is
most of a laptop screen.

**Everything is in physical pixels.** On a Retina display a window sized in
logical pixels has twice as many physical ones, and a factor computed against
the logical size is half what it should be, so the picture would be soft on
exactly the screens where sharpness is the point. The window is *requested* in
logical pixels, so "4x" is the same physical size on every display, and the
factor actually drawn is computed from the physical surface.

**The letterbox is the machine's border.** The bands around the picture are
filled with the border colour `to7-core` already exposes, so a program that
changes the border changes the surround, which is what the real machine does.

**The palette is built once.** `to7_core::video::palette()` computes the sixteen
colours (a `powf` per component) rather than reading a table, which is right
there, since it keeps the twelve-bit entries the thing that was transcribed from
MAME, and far too expensive per pixel. `scale` called it per pixel at first:
24 million `powf` calls a frame and 850 ms to draw one. The table is built once
per frame and indexed. One source row is scaled across once and copied down
`factor` times, since nearest-neighbour vertically is repetition and repetition
of a contiguous run is a memcpy.

**The pixels are square.** The real machine's are not: 320 across a 4:3 screen
makes them about 1.2 times taller than wide. Correcting that would mean
independent horizontal and vertical factors; it is a nicety rather than a need.
See the open questions.

**Borderless fullscreen, not exclusive**: nothing here wants to change the
display's mode.

## The on-screen display

**The confirmations are drawn into the window's buffer, after the frame has been
scaled into it, and never into the machine's `Frame`.** A frame is what the
machine produced, palette indices out of video RAM, and a frame with a message in
it is one the machine never made. The screenshot reads the frame again from the
machine, so the message cannot end up in the PNG, including the one saying the
PNG was written.

**Why they exist.** Saving a state, loading one and taking a screenshot used to
answer with a line on stderr. From a terminal that is enough; from the `.app` or
the Windows installer there is no terminal, and a key press with no visible
effect looks like one that did nothing. Failures have a dialog of their own, so
what the display says is that things went *right*, and it goes away by itself
after two seconds. Only one message is up at a time, a new one replacing the old
and restarting the clock, and the time is always handed in rather than read so
that tests can cross the end of a message without waiting.

**The letters are scaled by the same integer factor as the picture**, so they
are made of the same size of pixel as what they sit on and the text has the
machine's own grain, not a host font's. The font has no lower case, which is why
the on-screen message does not name the screenshot's file and the notification
does (see [Notifications](#notifications)).

**The font is a private module of its own** (`osd/font.rs`), the only code that
knows how a glyph is stored, so that it can be replaced as one file. It is a
bitmap font of the project's own: no font dependency, no host font, and nothing
read from the ROMs, because where the ROM's character set lives is a fact about
the machine that a frontend has no business knowing. The bitmaps are copied from
`font8x8_basic.h` in [dhepper/font8x8](https://github.com/dhepper/font8x8), which
its README puts in the public domain, tracing them to IBM's public-domain VGA
fonts via an assembler file by Marcel Sondaar. Public domain asks for nothing
and conflicts with nothing in Apache-2.0; the source is named anyway, because a
table of bytes with no provenance is one nobody can check or replace. Only the
characters the messages use are there, copied byte for byte so each can be
compared with the original line, and as a table rather than the `font8x8` crate
because forty lines of data do not justify a dependency. **The bytes keep the
source's bit order** (bit 0 is the leftmost pixel, the opposite of the order
binary is written in): a transformation applied to forty glyphs is forty chances
to get one wrong, and a copy that no longer matches its original cannot be
checked against it. A test pins the orientation with a glyph written as a
picture. Every glyph leaves its last row and column dark, so characters set side
by side are already spaced.

## The keyboard

**The mapping is a table, not a function.** Two philosophies disagree: a
*positional* mapping (the key in that place on the host is the key in that place
on the Thomson) is what games want, because a game reads where the fingers are;
a *symbolic* one (the key that produces `A` is the Thomson `A`) is what typing
BASIC wants. Neither wins outright, so neither is baked into code. `MAPPINGS`
is one line per host key, in the same shape as `m6809`'s opcode tables, and
changing it is editing a list; a positional table would be a second array beside
it. **Symbolic is the default**, because the immediate use is typing at a BASIC
prompt.

**The letters appear twice.** A host reports the character a key produced, `a`
on its own and `A` with shift, and both map to the same matrix key. That is what
makes *releases* work: a key pressed with shift and released without it arrives
as two different characters, and only because both name the same key does the
release find what the press put down. A table keyed on one case would leave keys
stuck.

**The shift is the table's, not the host's.** On an AZERTY keyboard the
character `1` needs shift to make, and the TO7/70's digits are unshifted, so
passing the host's shift through alongside would not type a `1`. Every entry
therefore carries the shift state the *character* needs and a press asserts it;
the host's own shift key is one entry among the rest, there so that a program
reading the key rather than a character can have it held. The shifted legends
(the digit row, and `: ; = > < ?` on the punctuation keys) are measured from the
running machine and agree with MAME's port names; the measurements are in
[verification.md](verification.md#frontend). `CONTROL` changes nothing about what
a digit, letter or punctuation key types.

**`Escape` is the reset and the only bare key the frontend keeps.** The
TO7/70's RESET is a large button at the top left of the machine, where `Escape`
sits on a modern keyboard: the one thing here mapped by position rather than by
meaning. It costs the Thomson's `STOP` its obvious host key, which moves to
`F3`. `ACC`, `STOP`, `EFF` and `INS` have no host equivalent; their keys are
choices, not findings, and the crate's `README.md` lists them. `RESERVED` is in
`keymap` and not in the binary because the constraint is the table's, and a test
can only check a list it can read; `main.rs` has a test that every reserved key
does something, since a key reserved and then given no command would be dead
without announcing it.

**The frontend's own shortcuts are on `Cmd` (the Windows key elsewhere).** The
TO7/70 has no counterpart to that modifier, so claiming it takes nothing from
the machine, and while it is held the whole key is the frontend's, whatever else
is down; that is what stops `Cmd`+`1` loading a slot *and* typing a `1`. Held
keys are released when it goes down, because nothing reaches the machine while
it is.

**Function keys were the first choice and were wrong.** macOS binds F11 to Show
Desktop and F12 to Notification Centre before an application sees them, and
F1 to F4 to brightness and Mission Control. A shortcut the window system eats is
a shortcut that does not exist, and the same wall decides several letters:
`U` is mute because `M` minimises the window; `B` is rewind because `W` closes
it, and `H`, `M` and `Q` are behind the same wall. **Saving a slot is
`Cmd`+`Option`+digit, not shift**, because macOS takes `Cmd`+`Shift`+`3`, `4`
and `5` for its screenshots, so three of the nine slots could not have been saved
from the keyboard. `Cmd`+`A` is About (a Mac's Select All, which this window has
no text for); the deck is on its initials (`R`ecord, `N`ew blank, `E`ject, `K`
for the `.k7` it writes); `C` ejects the cartridge. Only the way *out* of the
slot is on a key: putting a cartridge in needs a file dialog, which Linux has
none of, and `--cartridge` is its way in there. The slot digits are the digit
row only, since plenty of keyboards have no keypad.

**Shortcuts match where a key is, not what it produces.** A character is a
meaning and belongs to the layout, while a shortcut is a place on the keyboard,
and holding a modifier changes what a key produces on most layouts: on a French
Mac the letter under `S` stops being `s` the moment a modifier is down and the
digit row gives `&é"'` without shift.

**Repeats are dropped.** The host sends them because a text field wants them,
and a key already down cannot be pressed again in a matrix; passing them on
would release the key between repeats and give the monitor's scan a key that
flickers. A command fires on the way down only, or a reset would fire twice.
**Focus loss releases every key**, because the host stops sending events when
the window loses the focus and a key held across a window switch would still be
down when it came back.

**The key table does not depend on `winit`**, so that it is testable without a
window system; `main.rs` holds the translation, one line per name, and every
decision about what a key *means* is in `keymap`. A `Character` of more than one
`char` (a dead key resolving to a combining sequence) is not one of ours, since
the Thomson has no such key.

## The light pen

The pen's behaviour is `to7-core`'s; only the coordinate transform is the
frontend's (see [to7-core.md](to7-core.md#the-light-pen)). `scale` undoes
exactly what `fit` did, subtracting the letterbox and dividing by the factor, and
the machine gets a pixel of the picture or nothing. The mouse *is* the pen: the
window is created with a crosshair cursor for that reason, and the left button
is contact.

**Off the picture is `None`, not a clamped coordinate.** A cursor over the
letterbox is over the border, and a cursor outside the window is nowhere. MAME
clamps its pen to the screen, so its pen always pulses; a photodetector aimed at
nothing sees no flash. This is the one deliberate departure from the oracle in
the pen, recorded on the `to7-core` side. The cursor leaving the window and the
window losing focus both lift the pen entirely, since the host stops saying where
the mouse is and a pen left pointing at the last place it was seen would keep
pulsing there. After a reset or a loaded state the pen is aimed where the mouse
is now: the mouse is live input and the new machine knows nothing about it.

The window is asked for its size rather than the cached surface size, because a
cursor event can arrive before the first draw has recorded one.

## Sound

The machine renders samples at the rate it was asked for; the card is the
frontend's. The design of the rendering, and the paragraph on how the buffer
meets the card's clock, are in [to7-core.md](to7-core.md#sound). What follows is
the frontend's half.

**Two clocks never quite agree.** The machine is paced on the host's clock and
hands over its 958-odd samples a frame all at once; the card plays on a quartz of
its own, a few hundred samples at a time, whenever it is ready for more. The
rates are the same on paper and differ by some tens of parts per million in
fact: 50 ppm at 48 kHz is 2.4 samples a second, and 60 ms after twenty minutes.
`Buffer` is the reservoir between them. It decides what to do at both edges:

- **It runs dry** when the machine falls behind (a window dragged, a modal
  dialog, frames `pace` gave up). The last sample fades to silence over a few
  milliseconds and nothing new plays until a margin of three frames has built up
  again. Dropped to zero at once the last sample would click; held it would leave
  a standing level on the speaker for as long as the stall lasts, and click when
  the machine came back, because mid-note it can be a quarter of full scale. A
  five-millisecond fade (the time to fall to about a third; slow enough not to be
  a click, fast enough to leave no standing level) does neither. Without the
  margin a buffer refilled a frame at a time would run dry between every two
  frames.
- **It overflows** when the drift goes the other way. Past the ceiling, twice the
  margin, the oldest samples go, back down to the *margin* and not to the
  ceiling: one cut, then room for tens of minutes of drift, rather than a cut at
  every frame that follows.

**Both grow with the card's requests.** A card asks for what it asks for (512
samples on a Mac, several thousand on some others) and a margin smaller than one
request would run dry at every request however well the machine keeps up. So the
margin is three frames or the largest request seen plus a frame, whichever is
more, and the ceiling twice that. A frame in samples depends on the rate (880 at
44.1 kHz, 1917 at 96 kHz), so it is worked out from `pace::FRAME`. Between two
requests the buffer gains up to a request's worth on top of the margin, which
must not count as overflow.

**The high-pass filter is the coupling capacitor.** The machine's samples run
from 0 to 1 and at rest the buzzer is high (the monitor leaves `CP2` up), so a
silent machine sits at 0.5. On the real machine a capacitor between the board
and the amplifier passes the vibration and blocks the standing level. A one-pole
filter at 20 Hz, the bottom of human hearing (anything slower is an offset, not
a sound), is that capacitor. **The first sample is its own past**: the machine is
already at 0.5 when sound starts, at start-up and after a state is loaded, and a
filter assuming a past of 0 would see a step from silence and click every time.

**Mute keeps the filter running and pushes silence.** Skipping the filter would
leave it remembering the level from before the mute, and the first sample after
would be a step from there, a click. Silence is pushed rather than nothing so the
buffer stays primed and turning the sound back on waits for no margin. A mute
takes effect after the buffer's margin, some 60 ms, like everything else played.

**The card is opened at its own rate and sample format**, and the machine is
asked for that rate (`listen`) at every place a machine is built (start-up,
reset, a loaded state), since every machine starts silent. The stream gets two
seconds to start: long for a healthy device, short enough that a stuck one does
not hold up the window. Failing that the emulator runs silent rather than not at
all. One generic function fills the card's slice in whatever type it takes (`f32`
on a Mac, often `i16` or `i32` elsewhere; the conversion at the end is the only
difference). The card's slice is interleaved and the machine mono, so the buffer
is drained into a scratch `Vec` that lives in the closure and only grows: that
thread has to answer quickly, and nothing is allocated there once the card has
settled on a size. The lock is held for the drain alone; if it cannot be taken
the card gets its equilibrium (mid-scale for an unsigned format, not zero) rather
than whatever its slice held.

**A lost stream is rebuilt.** The default output device can change under a
running stream (a headset plugged in, a choice in the system's settings). CoreAudio
follows it, `cpal` rerouting the stream and reporting `DeviceChanged`, which is
news and not trouble. WASAPI does not: `cpal` reports `StreamInvalidated` and the
stream is dead until somebody builds another. The error arrives on the card's
thread, which can do nothing but raise a flag; the event loop reads it and opens
a new speaker on whatever the default now is. The old speaker goes first so its
device is released before the new one opens, and the mute state is kept. A busy
device or a refused real-time priority is no reason to throw a working stream
away.

**`RUSTO770_SOUND_STATS` says whose fault a run dry was.** It prints once a
second what the buffer went through: underruns mean it ran dry, waits count the requests
answered while the buffer was still building its margin (at start-up, and again
after a run dry), cut samples mean it overflowed, the largest request is how much the card asks for at
once. The machine's longest gap between two frames is measured on the event loop;
the card's longest between two requests is measured on its own thread with
atomics, so that measuring adds no lock to the thread that has to answer quickly.
It is how the stutter in a pair of USB earphones was found to be one 100 ms stall
of the event loop (see [verification.md](verification.md#frontend)).

## The cassette deck

**The progress is how much of the tape has run past the head, and nothing
more.** It is not how much of a program has loaded: the motor also turns over the
synchronisation leaders between blocks and over every other file on the tape that
`LOAD` skips on its way. On a tape of three programs, finishing the first leaves
the fraction around a third. Nothing in the machine's cassette says which program
the head is under, so the number is reported for what it is and the title labels
it `tape` and not `loading`. It is shown only while the motor turns, because a
percentage frozen at 37 % looks like a machine that has hung. The cursor becomes
the host's waiting one while the motor turns, and goes back to the crosshair
and not the arrow, since the mouse is the light pen. A `LOAD` at 900 baud takes
real seconds and used to say so only in a console line printed before the window
existed.

**A tape's name is shown only for a tape of one program.** A tape with three has
no single name, and nothing says which the head is under; showing the first's name
for all three would be a guess dressed up as a fact. The same rule picks the file
name `Save Cassette` opens on, and it opens on the program's name because a tape
is not a screenshot: what is on it is the point, and `to7-1788629107.k7` tells
nobody what it holds. The name of a recorded tape is left alone, as a question for
whoever can parse it.

**Percent is integer arithmetic.** A tape is tens of millions of cycles, past the
24 bits of an `f32`'s mantissa, so `position as f32 / duration as f32` would lose
digits on exactly the tapes this is for. It is rounded to the nearest percent, so
a head one cycle short of the end reads 100, and a head at or past the end is
100 because the two cycle counts each round down separately and can cross.

**Nothing is touched while the motor turns.** The machine would not mind
(`insert_cassette` can be called at any time), but a tape pulled out mid-`LOAD`
gives BASIC a reader that goes quiet in the middle of a block, and the error it
then reports is about the tape rather than the person who pulled it. The door of a
running deck does not open. It covers `Record` too, since lifting the head
mid-`SAVE` would cut the file short. A shortcut has nothing to grey, so it asks
the same rule (`transport::items`) the menu obeys, and the rule is one function
and not two copies.

**The deck holds the signal, a `Tape`, not the parsed `.k7`**, because a tape can
arrive from a save state as well as from a file and a save state carries the bits
and no blocks. It exists because a reset is a cold start that builds a fresh
machine, which has to be given the tape again; a deck that let the machine and the
host disagree about what was loaded would revert to the start-up tape at the next
reset. Loading a state adopts the snapshot's tape for the same reason. **Whether
the recording head is down is also the deck's**: REC is a button on the deck and a
reset of the computer does not pop it, and a frontend reading the head off the
machine would have nowhere to read it from between the old machine being dropped
and the new one built. `fit` arms the head *after* inserting the tape, never
before, since an empty reader has no head to put down.

**`take_back` closes the second door.** A `SAVE` writes on the machine's tape,
not the host's copy, so once one has run the host's copy is the older of the two.
Lifting the head writes out the burst under it, and that is the moment the
machine's tape stops being the deck's; without taking it back, a reset would put
the stale tape in and the recording would be gone. Saving the cassette stops the
recording first for the same reason: without it the last byte of the file can be
short of the stop bit that frames it. Putting the head down does not go through
`fit`, which re-inserts the tape and would rewind it. Rewinding is the machine's
(the deck holds a tape and no position), and is the only way to hear again what a
`SAVE` has just written, since the head ends up past it.

**A tape with no block on it is refused when saving**; writing a file BASIC could
never load would be worse than saying nothing. A defect in a tape is reported at
start-up and at an insertion alike: the names on stdout because a tape has no
directory and the names are the only way to know what to ask for, the defects on
stderr with every other complaint, and none stops anything.

## Save states and files

**Save states and screenshots go where the platform says user data goes**, asked
of `dirs`: `$XDG_DATA_HOME` or `~/.local/share` on Linux (a relative
`XDG_DATA_HOME` the spec says to ignore), `Application Support` on macOS and the
roaming `AppData` known folder on Windows, under `rusto770/saves`; screenshots in
the pictures directory under `rusto770`. Asking the platform is not this project's
subject and doing it by hand gets the edges wrong. **Data, not state**: the XDG
state directory is for what can be lost without much harm, histories and logs,
and a save state is something a person made on purpose and would copy to another
machine.

**Not the working directory**, which is where screenshots used to go. It is only
somewhere sensible when the program is started from a terminal: the macOS `.app`
starts in `/`, which is read-only, and the Windows Start menu shortcut starts in
the install directory under Program Files, which a user cannot write to, so the
screenshot failed on exactly the builds people install. With neither the flag nor
a platform directory there is nowhere, and the message names the flag; a save
written wherever the program happened to be started from is a save nobody finds
again. Nothing is created at start-up: the directory appears with the first save,
so running the emulator once leaves nothing behind. The directory is taken as an
argument so the rule is tested without the host's own.

**A slot belongs to a configuration.** The shelf's names come from
`to7-files::savestate` and the machine's fingerprint, so one directory holds
several ROM and cartridge pairs' slots side by side, and only the running
configuration's slots are offered (the others could not be loaded). Swapping the
cartridge rebuilds the shelf and loses nothing: the old pair's files are where
they were. Which slots are full is looked up at start-up and after every save,
not every frame: nine file-system calls fifty times a second buy nothing a greyed
menu entry needs, and loading a slot emptied behind the program's back says so
anyway. A slot is written whole before it takes the slot's name, so a failed write
leaves the old one there. A load rebuilds the machine from this session's ROMs and
cartridge and never from the file; `System::restore` refuses a fingerprint
mismatch and the running machine is left exactly as it was.

**A free name never overwrites.** Every screenshot and every cassette the frontend
names by itself goes through `free_path` (`stem.ext`, then `stem-2.ext`), because
nothing it names is worth overwriting something for; where a save dialog exists
the host asks about overwriting itself. A save-state slot is the exception: it is
written straight to its slot path and replaces the state there. There is no upper bound: there used to be one, at `stem-99`,
and the loop ended on that name without looking at it, so a hundredth file
replaced the ninety-ninth. A file with nothing of its own to be called after is
`to7-<seconds>`.

**A reset is a cold start**, not a model of the TO7/70's RESET button: what that
does to RAM has not been measured, and a frontend is not where that question gets
answered. It does exactly what starting the program does, a thing with no doubt in
it, *including rewinding the tape*, which a real reset would not do. Inserting or
ejecting a cartridge is a reset and not a hot swap for the same reason: the slot is
decoded as part of the memory map and nothing here knows what a cartridge pulled
under a running program does. A machine that had trapped runs again after a reset
or a load.

**The screenshot is the PNG the tools produce**, from the same encoder, which is
what turns "I saw something odd" into something the comparison machinery can pick
up and why the encoder is in `to7-files` and not in either caller. A failure goes
through a dialog where there is one: it used to be a line on stderr alone, and
the commonest failure, an installed build writing into a directory it cannot write
to, was invisible on exactly the builds that have no terminal.

## The menu and the dialogs

**The native menu bar and file dialog exist on macOS and Windows only.** `muda`'s
Linux backend attaches a menu to a *GTK* window and a `winit` window is not one
(`winit` talks to X11 and Wayland directly), so there is nothing to attach to.
Gating `muda` and `rfd` keeps `gtk3` and `libxdo` out of the build entirely, which
matters twice over: CI builds on Ubuntu, and an emulator that grew a GTK
dependency for a menu it cannot show would have acquired a second subject for
nothing. On Linux the About box becomes a paragraph on the terminal, the cassette
is saved under the name the tape suggests and the path is printed (as a screenshot
does), and a failure is a line on stderr. `choose_save_path` takes `self` and
never answers `None` on Linux because the other half of the platform split does
both: two shapes for one call site would be worse than an argument that goes
unread.

**The menu has no accelerators.** The frontend's shortcuts are `command` and
`shortcut` in `main.rs`; a second place where keys are bound is a second place to
check before adding one.

**macOS needs an application menu first.** The *first* submenu is the application
menu whatever it is called, so without one `Cassette` would become it and its
entries would sit under the application's own name; it also carries the Quit a
Mac application is expected to have. Windows keeps its way out under `File` and
its About under `Help`. A Mac gets `Enter Full Screen` from AppKit in any menu
called `View`, after whatever is appended there, which is why the separator comes
before `Fullscreen` and not after it, and why only Windows has a `Fullscreen`
entry. Automatic window tabbing is switched off before the bar goes up, because
nothing here has tabs and AppKit would put `Show Tab Bar` and `Show All Tabs` in
`View`. The bar is attached after the window exists, in `resumed`, since on macOS
it belongs to `NSApp`, which does not exist before the event loop has come up.

**The About box is the frontend's own**, not `PredefinedMenuItem::about`, which
would open the host's panel and be reachable from nowhere but the menu. The
keyboard has to reach the same box on every platform, Linux having no menu at
all.

**Entries are named for what they do.** An ellipsis promises a dialog, so
`Insert Cassette…` and `Insert Cartridge…` have one and `Take Screenshot` does
not: it writes a named file without asking. `Save Cassette` opens a save dialog
on a suggested name on macOS and Windows and its label carries no ellipsis. Slots are named by number and nothing else:
what is *in* a slot is not known without reading nine files.

**The menu is read, not blocked on.** `muda` delivers on a channel of its own and
not through `winit`'s, so the loop reads both. One `try_recv` a frame bounds the
delay between a click and its effect at one frame, 20 ms, and costs the pacing
nothing, because the loop is already called back every frame. Items are only
pushed to the window system when their state changed, so fifty frames a second do
not become fifty rounds of `set_enabled`; the tick on `Record`, `Play` and `Sound`
is put back from the machine every time, because a click toggles the box by itself
before the emulator has done anything and `Cmd`+`U` changes the sound without going
through the menu at all. A bar the platform refuses to build costs nothing the
keyboard and `--cassette` do not still provide.

**A dialog is also the way to report failure.** A key press whose only visible
effect is a line on a terminal that may not be on screen looks like a bug in the
emulator, so failures to read or write a file are said in a dialog too, and a file
the parser refuses is said at the moment of the click.

**Cheap caches.** The window title is recomputed every frame but only changes when
the percentage does, and `set_title` is a call into the window system fifty times
a second otherwise (on some platforms a title reset to the same string still makes
the bar flicker). The cursor is cached the same way. The title comes from
`transport`, which `resumed` and `feedback` both build on, so a window whose name
is written in two places does not end up with two names.

## Notifications

A screenshot raises a system notification that says where it went and opens it
when clicked. The on-screen font has no lower case, so the display cannot name the
file.

**One library per platform, each the native one, none on Linux.** On Linux it
would be D-Bus through `zbus` and some forty crates of async runtime for one toast.

- **macOS** uses `mac-usernotifications`, on `UNUserNotificationCenter`. The older
  `NSUserNotificationCenter` (`notify-rust`'s default there) was tried first and
  cannot do the job: its delegate does not implement `shouldPresentNotification`,
  so a notification from the application in front, which the emulator is whenever
  `Cmd`+`S` is pressed, goes into Notification Center with no banner. The crate is
  taken directly rather than through `notify-rust`'s `preview-macos-un`, whose
  4.18 keeps the call that waits for a click commented out until its 5.0, and it is
  what put the toolchain at Rust 1.90. The identity is the bundle's own, from
  `Info.plist`, so a process that is not a signed bundle (ad hoc is enough) raises
  nothing: `cargo run` shows none. Permission is asked once on a thread of its own,
  since the first time the system puts up a prompt and nothing should wait for the
  answer; a refusal is not tracked, because a notification sent without permission
  is dropped by the system.
- **Windows** uses `notify-rust` on WinRT toasts, without default features (the
  Linux backend and nothing else), under the `AppUserModelID` the installer puts
  on the Start menu shortcut (`installer/windows/aumid.nsh`), which is also the
  macOS `CFBundleIdentifier`; the three must agree. A toast under an ID no
  shortcut carries is dropped by the system, and without one it would say "Windows
  PowerShell", so a bare `.exe` raises nothing either. A click is reported while
  the toast is on screen; one in the Action Center afterwards would need a COM
  server registered with the shortcut, which the installer does not set up.

**The click is awaited on a thread per notification**, which ends when it is
clicked or goes away; the event loop never waits on one. Sending is another matter
on macOS, where it waits for the system to accept the request by running the main
run loop, so it happens on the event loop's thread, a pause for as long as the
system takes, which has not been long enough to notice. The file is opened with the
host's own command and the path as an argument, no shell in between, so nothing in
the path is ever interpreted. A failure to notify is a line on stderr: the
screenshot is written either way.

## About, the embedded ROMs and the binary's name

**The About text is one block with three routes**: the menu, the keyboard and
`--version`. It lives in the library because a dialog cannot be tested and a
string can, and it is a compile-time constant assembled with `concat!` because
`clap`'s `long_version` wants a `&'static str`, so a string built on demand
could not be the same text `--version` prints. It exists twice, `BODY` and
`TEXT`, the second the first with the name in front: `clap` prints the program's
name before whatever `--version` is given, so a `long_version` that carried one
would print two on a line. `-V` prints the version alone. A paragraph is one line
however long, with newlines only between paragraphs, because a dialog sizes
itself to its text and wraps it, and a hard wrap in the source would fight that;
the source splits a long paragraph across two literals with no `\n` between them,
and adding one is how a hard wrap gets back in. It is a macro because `concat!`
takes literals and not constants. The line about the ROMs is the answer to the
question somebody opening the box most likely has, whose they are and whether the
licence covers them; it does not (see `crates/to7-desktop/bundled/README.md`). The
dialog is titled as the menu entry that opened it.

**The ROMs are embedded** because a first launch that begins with "where is your
zip" is a first launch that ends there. They are `include_bytes!`d, so the compiler
checks the sizes: it yields a reference to an array of exactly the file's length.
`to7-core` is not involved. `--romset` still goes through `to7_files::romset::load`
and wins when given.

**The binary is `rusto770` and the package is `to7-desktop`.** On macOS that is not
cosmetic. A release ships the binary inside `rusto770.app`, whose `Info.plist` gives
the application menu its title through `CFBundleName`, but `cargo run` starts the
bare executable with no bundle around it, and AppKit then takes the title from the
process name, the executable's file name. `muda` puts `rusto770` in that first
submenu and macOS overwrites it; the only way to be heard is to be called that.
`clap` names itself from `CARGO_PKG_NAME`, the package, so it is told the name,
which makes `--version` and the About box agree word for word. `cargo run -p
to7-desktop` and every path in the tree are unchanged; only the file that comes out
of `target/` is renamed. The `Dockerfile`, `scripts/dist-macos.sh` and
`macos/Info.plist` name it too and have to agree.

## Windows

**The release build is a GUI program** (`windows_subsystem = "windows"`), because
as a console program every double-click opens a terminal window beside the
emulator. Debug builds keep the console so `cargo run` shows the diagnostics where
they are read. A GUI-subsystem executable has no console, so `--version`, `--help`
and the diagnostics would vanish when it is run from a terminal;
`attach_parent_console` calls `AttachConsole` to get the terminal back. With no
parent console, as after a double-click, the call fails and nothing is attached,
which is what is wanted. It is the second `unsafe` call in the workspace, after the
menu's `init_for_hwnd`: its argument is a process id, not a pointer or a handle,
so it cannot touch memory it does not own. `CLAUDE.md` records both exceptions;
neither is a precedent.

**The icon is a resource compiled in by `build.rs`.** Windows does not read an icon
from beside a program: Explorer takes it out of the `.exe`, where it is a section
the linker puts in alongside the code. `winresource` writes the resource script,
has `windres` compile it and tells Cargo to link the result. It does nothing for
any other target and nothing outside a release build: CI's Clippy step for Windows
runs the script too, and so would a developer checking the Windows code on a Mac;
neither has `windres` and neither produces an executable anybody runs. A release is
the build that ships, so there a missing `windres` fails the build rather than
producing an `.exe` without its icon and with nobody the wiser. The target is read
from `CARGO_CFG_TARGET_OS`, not `cfg!(windows)`, because the latter is the machine
running the script and the Windows release is cross-compiled from Linux. What to
install depends on the toolchain: `gnu` (the release, cross-compiled in the
`Dockerfile`) needs mingw's `windres` and `ar`, and `msvc` (`cargo build`'s default
on Windows) needs `rc.exe`. `FileDescription` is what the Task Manager and "Open
with" show; `winresource` would fill it from the package name, so it says
`rusto770`. The window's own small icon is the same resource (ID 1, `winresource`'s
default), so there is no second copy of the picture and nothing to decode; a debug
build, which has no resource, gets the generic icon. The `.ico` is built from the
SVG by `scripts/make-icons.sh` and committed, like the `.icns`.

**The crate carries a copy of the workspace lints.** Cargo cannot inherit a lint
table and override one entry of it, and `forbid` cannot be lifted from inside the
code at all, which is its point; so `unsafe_code` is `deny` here and the library
still says `#![forbid(unsafe_code)]`. A lint added to the workspace does not reach
this crate unless it is added to its `Cargo.toml` too.

## Dependencies

- **`winit` 0.30**, not the 0.31 betas: a frontend is the one place where a beta's
  churn buys nothing.
- **`pixels`**: see [Presentation](#presentation).
- **`dirs` 7**: its one break is `preference_dir` on Windows, which nothing here
  calls; `data_dir` is unchanged.
- **`cpal` 0.18** builds on the pinned 1.90. It is CoreAudio on macOS and WASAPI on
  Windows, and on Linux ALSA, which `alsa-sys` *links* rather than opens at run time
  the way `winit` opens the display stack, so CI and the Docker image install
  `libasound2-dev` and the Linux binaries need `libasound.so.2`. It is taken in the
  binary only, so the library and its tests stay free of a device.
- **`muda` and `rfd`**: macOS and Windows only; see
  [The menu and the dialogs](#the-menu-and-the-dialogs).
- **`mac-usernotifications` and `notify-rust`**: one per platform; see
  [Notifications](#notifications).
- **`winresource`** is a build dependency, without its default `toml` feature, which
  leaves it one crate of its own (`version_check`) against the five of
  `embed-resource`. It is not target-gated because a build script's dependencies
  follow the machine *running* the build and the Windows release is cross-compiled
  from Linux.
- **`clap`** reads the command line; the cassette is also the one thing that can be
  changed afterwards through the menu, and everything else is settled before the
  window opens.

## Known open questions

- **The pixels are square.** The real machine's are about 1.2 times taller than
  wide. Correcting it means independent horizontal and vertical factors; the
  default stays square.
- **The tape progress does not know which program the head is under.** A tracker in
  `to7-core`'s cassette would let the title say how much of the program being loaded
  has loaded; until then it says how much of the tape has run.
- **What the real RESET does to RAM has not been measured**, so a reset here is a cold
  start and rewinds the tape.
- **A cartridge swap is a reset.** What a cartridge pulled under a running program does
  on the real machine is not modelled.
- **A toast clicked in the Windows Action Center does nothing**; it would need a COM
  server registered with the shortcut.
- **Linux has no menu, no file dialog and no notification.** Everything is reachable
  from the keyboard and the command line, but a cassette cannot be inserted, nor a
  cartridge, once the program is running.
- **The macOS notification is sent on the event loop's thread** and waits for the system
  to accept it. The pause has not been noticeable.
- **Pacing on the sound card** instead of the host's clock is a defensible alternative
  that was not taken.
