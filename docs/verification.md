# Verification

How each part of the emulator was checked, and how strong each check is. The
[README](../README.md#verification) has the summary table; this document has
the evidence behind it, subsystem by subsystem.

## Contents

1. [Levels of evidence](#levels-of-evidence)
2. [CPU](#cpu)
3. [Boot trace](#boot-trace)
4. [Memory map and video RAM](#memory-map-and-video-ram)
5. [Cartridge](#cartridge)
6. [Clock and beam](#clock-and-beam)
7. [Probe facility](#probe-facility)
8. [Keyboard](#keyboard)
9. [BASIC, and the anchored comparison](#basic-and-the-anchored-comparison)
10. [Frontend](#frontend)
11. [Light pen](#light-pen)
12. [Cassette](#cassette)
13. [Sound](#sound)
14. [Save states](#save-states)
15. [Not implemented](#not-implemented)

## Levels of evidence

Not every check is worth the same, and the claims below are kept apart
accordingly:

| Level | Meaning | Where it applies |
|---|---|---|
| Harvested from MAME | MAME records the state after an instruction; `m6809` replays it | the CPU corpus |
| Compared with MAME, instruction by instruction | both emulators run the same program and every executed instruction is compared | the boot trace |
| Compared with MAME, byte for byte | a dump of the same state on both sides | video RAM, the beam registers |
| Measured with a probe | a 6809 program of ours runs on both emulators and its buffer is compared | the `INIT` edges, `FIRQ`, the keyboard matrix, the cassette input pin |
| Compared with MAME, anchored | both sides dump the same distance past the same event, not at the same absolute cycle | the screen after BASIC starts |
| Checked by the Thomson ROMs | the machine's own code accepts or computes a value nobody here gave it | the cartridge checksum, the light pen calibration, `INPEN`, `LOAD` |
| Transcribed from MAME | taken from MAME's source and cited, not compared | every key but the four measured, the light pen mechanism, the sound's wiring |
| Self-consistency | the implementation agrees with itself, over the whole input space | the light pen geometry, the sound's resampling |
| Round trip | what the machine writes is read back and compared | `SAVE` to tape (a second machine loads it), save states (a resumed machine steps identically) |
| By ear | the frontend played it and it sounded right; nothing was measured | the sound |

## CPU

The instruction set and the hardware interrupt lines around it are complete.

Addressing-mode decoding, the whole regular 8-bit block — `LDA`/`LDB`,
`STA`/`STB`, and `ADD`, `ADC`, `SUB`, `SBC`, `CMP`, `AND`, `BIT`, `OR`, `EOR`
on both accumulators in all four addressing modes; every branch, short and
long; the whole stack group — `JMP`, `JSR`, `BSR`, `LBSR`, `RTS`,
`PSHS`/`PULS`/`PSHU`/`PULU`, `RTI`, `SWI`/`SWI2`/`SWI3`, `CWAI`, `SYNC`; the
whole 16-bit block — `LDD`, `LDX`, `LDY`, `LDU`, `LDS` and their stores,
`ADDD`, `SUBD`, the five compares, and `LEAX`/`LEAY`/`LEAS`/`LEAU`; the whole
read-modify-write block — `NEG`, `COM`, `LSR`, `ROR`, `ASR`, `ASL`, `ROL`,
`DEC`, `INC`, `TST` and `CLR`, on either accumulator and on memory; and the
transfers and odds and ends — `TFR`, `EXG`, `ANDCC`, `ORCC`, `ABX`, `MUL`,
`SEX` and `DAA`. **268 opcodes** across the three opcode pages, plus **eleven
undocumented encodings that are exact aliases** of instructions already in that
list — the silicon ignores bit 0 of a `NEG` or an `LSR` opcode, and `$1B` is a
second `NOP`. Everything else is undocumented, and traps.

`NMI`, `FIRQ` and `IRQ` reach the CPU through the `Bus`, are sampled between
instructions, and carry their three different sequences: twelve bytes and E set
for `NMI` and `IRQ`, three bytes and E cleared for `FIRQ`. `NMI` is
edge-triggered and inhibited until the first `LDS`, `IRQ` sets `I` alone so a
`FIRQ` can preempt its handler, and both `CWAI` and `SYNC` wake the way the
datasheet describes — `CWAI` without stacking a second frame, `SYNC` resuming
at the next instruction when the interrupt is masked.

The MAME-harvested corpus holds 8512 cases over 262 opcodes, branches, jumps
and calls included, and is replayed on every run; only the six interrupt
instructions are out. How it was built and what it found is
[corpus-from-mame.md](corpus-from-mame.md). The unit-test strategy — exhaustive
sweeps against independent references, access traces, raw stack bytes — is in
[m6809.md](m6809.md).

## Boot trace

`to7-dev-tools` runs the machine against a MAME trace of the monitor actually
booting and reports how many instructions the two execute identically. That
number is the progress meter for everything that follows, a test keeps it from
going backwards, and where it stops is what says what to build next — no
guessing about which peripheral matters first.

**The score went 31379 → 47335 → 312287**, and that last number is not a wall:
nothing diverges any more. What limits it is how much of MAME's trace was
captured, not the emulator — so captures are **windows**, each one starting
from a save state where the last stopped, and the record is a high-water mark:
**verified from reset through cycle 1 536 009**.

The early scores stopped where the machine was missing something: 31 379 on the
stand-in of flat RAM, where the monitor flipped the video page through the
MC6846's port and read back a byte the other page held; 47 335 with both video
pages, on a read of `$E7C8`, the system PIA, scanning the keyboard. The 312 287
capture averages 4.10 cycles per instruction and ends inside a delay loop at
`$F1C3` with 262 iterations still to run, which is as much as the evidence
supports.

Windowed captures are save-state anchored, their alignment is asserted, and
gaps are refused.

With BASIC 1.0 in the slot the boot trace matches too: **311 963
instructions**, the whole capture, nothing diverging. That number is *not* the
empty slot's, and cannot be confused with it — a cartridge boot is a different
program, so each configuration keeps its own capture, its own high-water mark
and its own floor, and a comparison whose capture came from the other machine
is refused rather than scored.

A window taken **past the menu** extends that with evidence rather than by
inspection: 256 611 further instructions, cycles 1 177 007 to **2 201 007**,
nothing diverging. Over that whole stretch the monitor never reads the beam
counters, never arms the MC6846's timer, and writes the system PIA's `CRA`
exactly once — with `CA1`'s interrupt bit clear, and `F` and `I` masked
throughout. It is scanning the keyboard, and waiting.

## Memory map and video RAM

`to7-core` implements the memory map, the cartridge window, base and banked
RAM, the two video pages with the one bit of the MC6846 that selects between
them, and both MC6821 PIAs with their interrupt lines wired — the system PIA to
`FIRQ`, the game PIA to `IRQ`.

`to7-core` turns the two video pages into a 320 x 200 frame of palette indices
— the colour encoding, the palette and the border taken from MAME's
`to_video.cpp` and `thomson_m.cpp` and cited where they are used — and
`to7-dev-tools` renders it to a PNG and compares the bytes behind it against
MAME's own video RAM.

![the TO7/70 startup screen](to770-boot-screen.png)

That is the monitor's startup screen, rendered from our video RAM at cycle
**2 048 011**, and **all 16 384 bytes of it match MAME's**, both pages, at that
cycle and at ten others out to cycle 8 192 010. The capture point is half a
million cycles past the instruction-by-instruction mark, so a stretch of
execution nobody had ever checked is checked at its end state — 16 KB instead
of the hundreds of megabytes of trace the same ground would cost.

## Cartridge

A Memo7 cartridge is a raw dump, bank *n* at offset *n* x 16 KB, behind a
window whose bank moves two ways: a write to `$0000-$1FFF`, and — this one is
easy to miss — a **read** of `$0000-$0003`, which returns the byte from the
bank that was showing and selects a new one. MAME installs that read handler
for any loaded cartridge, one bank or four, and the monitor's own presence test
walks straight through it: a checksum over `$0000-$0019` seeded with `$55` and
checked against `$001A`. With BASIC 1.0 in the slot it comes out right (the sum
is `$60` and `$001A` holds `$60`), and the monitor offers it. With an empty slot
the 26 bytes are all `$39`, the sum is `$1F`, `$001A` reads `$39`, and the
monitor draws the trolley. Both numbers are the ones MAME's own traces carry at
`$FA29` in the two configurations.

![the TO7/70 monitor offering BASIC 1.0](to770-basic-menu.png)

That is our machine at cycle **2 048 009** with `basic.m7` in the slot, and
**all 16 384 bytes of it match MAME's** running the same cartridge.

In that capture nobody has pressed `1`, so BASIC has not started: the monitor
is going round its key-scan delay loops at `$F1C3` and `$FBC1`. Nothing is
stalled and nothing is waiting on a clock.

## Clock and beam

Several things move with time (see [to7-core.md](to7-core.md#the-clock)). This
section covers three of them: the beam, the 50 Hz signal it puts on the system
PIA's `CA1` — 19 968 cycles a frame, so 50.08 Hz — and the MC6846's timer,
which counts, reloads and raises `IRQ`. They advance by catch-up at instruction
boundaries. The light pen, the tape and the speaker have their own sections.

The beam is the part that could be checked against the oracle, and was: MAME's
four gate-array registers, dumped at a known cycle, **agree with ours exactly**
— at three points, in both configurations. Lining them up turned up a
one-cycle phase difference between the two frame clocks, which is measured and
named rather than assumed away. MAME's beam was ahead of ours by one cycle
each time, so `frame::MAME_PHASE` is 1; the two clocks run at the same rate, so
it is a phase and not a drift. Applying it puts all four registers in agreement
at the three points, and moves the two `INIT` edges by the same cycle. The
mechanism is not known: MAME charges four cycles for the reset before the first
instruction, not one. `to7-dev-tools`' `video` command re-measures it on every
capture.

| configuration | at cycle | how far MAME's beam was ahead |
|---|---|---|
| BASIC 1.0 | 1 536 010 | 1 cycle |
| BASIC 1.0 | 2 048 009 | 1 cycle |
| empty slot | 2 048 011 | 1 cycle |

No interrupt fires during the boot even so. The frame signal arrives and the
PIA latches it — `CRA` reads `$BC`, flag and all — but the monitor never
enables it and never looks.

## Probe facility

When the guest is the monitor, all that can be done is watch what it happens to
do and infer what we can. `to7-dev-tools` has a **probe facility** — a 6809
program of ours, assembled by `asm6809`, loaded into both emulators, run, and
its buffer compared byte for byte. Both sides run the same instructions, so the
comparison is exact: any difference at all is a real difference in the
machine.

The first probe polls `INIT` and records the beam at every transition over six
frames; **all 36 bytes are identical to MAME's**. The second arms `CA1` on the
system PIA, clears `F`, and takes **twelve `FIRQ`s end to end** — the wire, the
flag, the vector through the monitor's RAM indirection at `$6023`, and a
three-byte frame the handler rewrites to leave its spin — alternating the edge
selection each time. Its status bytes and beam high halves match MAME's; its
twelve low halves are each exactly five cycles behind, uniformly, which is the
instruction-boundary catch-up and not a misplaced edge. That is recorded as a
**declared divergence** with the shape it must keep, and **no constant in
`frame.rs` was moved to absorb it**.

The facility is the point rather than any one measurement: the keyboard matrix
below was measured with it, and the MC6846's timer modes and the cassette are
measurable the same way instead of taken on trust from MAME's source.

## Keyboard

The 8 x 8 matrix behind the system PIA — port B selects a row, port A reads it
back — with `Machine::set_key` naming keys rather than rows and bits, and the
table itself one greppable line per key.

Three things about that matrix could not be taken on trust: whether an
unpressed row reads `$FF` or `$00`, whether the row select is inverted, and
which bit is which key. None of them can be seen on an idle machine, because
with nothing pressed every row reads the same byte. So a **third probe** puts a
key down and scans: it throws away every scan while the eight rows agree with
each other, and the moment one differs it records four scans and stops. On
MAME a human holds the key and the program waits; on ours the key is held from
the reset and the wait ends at once — **so both buffers hold the same thing and
the comparison is byte for byte again.** The waiting is outside the recorded
data, which is what makes the thing measurable at all.

Four keys, in four different rows, and all four are exact — **32 of 32 bytes
identical to MAME's** each time:

| key | selection driven | port A | row | bit | polarity |
|---|---|---|---|---|---|
| `1` | 5 | `$7F` | `keyboard.2` | 7 | idle `$FF`, active low |
| `E` | 3 | `$DF` | `keyboard.4` | 5 | idle `$FF`, active low |
| `N` | 0 | `$FE` | `keyboard.7` | 0 | idle `$FF`, active low |
| `Shift` | 7 | `$FE` | `keyboard.0` | 0 | idle `$FF`, active low |

All four agree with MAME's `INPUT_PORTS`, and `N` and `Shift` sit at opposite
ends of the matrix, which is what pins the inversion: transcribed backwards,
those two swap. The other 53 keys are transcribed from MAME and **marked
`Transcribed`** in the table, against `Measured` for these four — a
transcription is only safe because the thing that interprets it has been
measured, and the two claims are not allowed to look alike.

## BASIC, and the anchored comparison

Hold `1` from the reset, boot with the cartridge in the slot, and the monitor
hands over:

![BASIC 1.0 running on our machine](to770-basic-started.png)

That comparison is worth less than the ones before it, and the difference is
worth writing down rather than glossing.

Every comparison above is exact because the machine was passive: same ROMs,
same cartridge, no input, so both sides ran the same instructions and a cycle
count meant the same thing on each. A held key breaks that. On MAME the key
goes down when a hand decides — in this run, over a million cycles after ours —
so the two machines are no longer doing the same thing at the same cycle, and
"identical" becomes "converged to the same state".

So **no boot score was taken with a key held, and no existing mark was
overwritten**; `boot` and `window` have no `--hold` at all. What was compared
is the **screen**, and not at an absolute cycle either: the capture is
**anchored**. MAME breaks at `$3832` — BASIC's cold start, an address the
machine only reaches once the key has been seen — records the cycle it got
there, and runs a fixed 848 004 cycles further before dumping. Our machine
runs to the same address and the same distance past it. Whenever the human
pressed the key, both sides dump the same distance past the same event, and
the human's own waiting is outside the measurement, exactly as it is in the
probe.

On that footing, **all 16 384 bytes match** — MAME reached the anchor at cycle
2 683 901 and we reached it at 1 164 604, and the two screens are identical.
The beam and the MC6846's timer are *not* compared there, and the tool says so
rather than reporting a difference: both count from the reset, and an anchored
pair is at two different absolute cycles on purpose.

## Frontend

Two things the window settled that no still image could. **The cursor
blinks**, and **BASIC accepts a typed command**: `PRINT 2+3` gives `5`.

![PRINT 2+3 answered on our machine](to770-basic-print.png)

The first attempt at typing found a real bug. `1` would not start BASIC —
because on an AZERTY keyboard a digit is typed *with* shift, the shift
travelled to the machine alongside the digit, and the TO7/70's digits are
unshifted. Rather than guess, the question went to the machine: held from
reset, `1` starts BASIC and `1` with shift does not; at the prompt, `PRINT` and
shift-`PRINT` both give `PRINT`, and `* + - . , /` under shift give `:;=><?`.
That last row is a **cross-check**, not just a measurement: those are exactly
the shifted legends MAME's `INPUT_PORTS` give for the same six keys, so two
independent sources agree. The digit row was measured the same way: shift and
`1` to `9` give `!"#$%&'()` at the BASIC prompt, which is where `"`, `(` and
`)` come from since the TO7/70 has no key of its own for them, and shift and `0`
gives a blank, so nothing is mapped to it. `CONTROL` held with a digit, a letter
or a punctuation key changes nothing about what appears. The shift is the key
table's business and not the host's, and no digit carries one.

Presentation had to be measured too. It started on `softbuffer`, the smaller
dependency and the right first choice, and that does not hold: its `present`
costs about 12.5 ns a pixel on macOS, so a Retina 4x window is 52 ms against a
19.968 ms frame — half the frames were being dropped. `pixels` carries the
buffer to the GPU instead; the scaling stays ours, and tested. Drops went from
699 in 1430 to 110 in 1020, all of them in the first two seconds.

Two more measurements came out of the same window. Drawing the picture called
`to7_core::video::palette()` once per pixel, which computes the colours rather
than reading a table: 24 million `powf` calls and 850 ms a frame, which is why the
table is built once. And a stutter in a pair of USB earphones was diagnosed with
`RUSTO770_SOUND_STATS`, which times the machine's side of the sound buffer and the
card's side separately: it was one 100 ms stall of the event loop, and the rest of
it the machine's own key click.

## Light pen

A light pen does not measure a position, it measures an *instant*: the beam
sweeps past the point it is aimed at, the pen sees the flash, and the machine
reads its beam counter. That is what the counter at `$E7E4-$E7E7` is for, and
it is why the clock had to come first.

It is also the first thing on this machine that happens at a particular cycle
**inside** a tick — the beam crosses the aimed-at point at cycle N, and a
catch-up tick steps over N in one lump. So the pen asks which pulse cycles the
tick *crossed*, using the same mechanism `INIT` already had rather than a
second one.

Three things about it were looked up in MAME's source rather than assumed, and
all three came back different from the obvious guess.

**There is no latch.** `gatearray_r` does not report where the beam was when
the pen fired; it recomputes where the pen is *pointing*, at the moment of the
read. The three terms collapse to `count = (y + step - 1) * 320 + x + 17`, so
the pen reads pixel-exact horizontally where the beam counter reads to the
nearest eight. The 17 is `TO7_LIGHTPEN_DECAL`, which `thomson.cpp` calls a
horizontal shift "stored in `$60D2`" — a calibration constant the monitor knows
about, not an emulator's fudge.

**The system PIA's port A is not involved.** `to7_sys_porta_in` returns the
pen's position instead of the keyboard, and it is the **TO7**, not the TO7/70:
`to770` wires the keyboard and only the keyboard, and its `CB2` is the video
overlay. Here the position is read through the gate array and nowhere else.
Transcribing that path would have built a thing the machine does not have.

**`set_lightpen_steps(3)` means four pulses, not three.** The timer re-arms
while `step < 3`, so steps 0 to 3 all fire, one scan line apart — and because
the step number is the vertical offset the reading is computed with, **the four
interrupts of one frame report four different lines.** A real photodetector
responds over more than one line, and that is how it is modelled.

### The geometry, swept

`Position::at` maps a cycle to a place; the pen needs the other direction, and
`Point::cycle` is it. The round trip is checked over **every cycle of a frame**,
all 19 968, and it says something worth knowing. It is the identity inside the
picture — 8 000 cycles — and it is *not* outside it, by exactly 24: a line is 64
cycles and only 40 carry pixels, so `count` runs past the end of its line and
collides with the start of the next. Line 0 column 40 and line 1 column 0 are
both 320. That aliasing is pinned by the test rather than disclaimed in a
comment, because an off-by-one here is what would put the pen a character cell
to the left and nothing else would notice.

### What was compared, and what was not

**Nothing about the pen was compared against MAME.** No probe was run and no
byte-for-byte comparison exists: the mechanism above is transcribed from MAME's
source, cited where it is used, and checked for self-consistency — 256 000
aim-and-step combinations whose reading inverts back to the point aimed at, with
the 2 100 that report zero counted by cause. That is a weaker claim than the
keyboard's or the beam's, and it is made deliberately.

What *is* stronger than self-consistency is that the machine's own ROMs agree.
Point the pen at the menu's second entry — the one with a light pen drawn
beside it, waiting since the cartridge landed — and the monitor clears the
screen and draws a calibration target at the middle of it:

![the monitor's light pen calibration target](to770-lightpen-target.png)

Point at the target and it returns to the menu, having written **17** at
`$60D2` — the same `TO7_LIGHTPEN_DECAL`, arrived at from the other side, by
code nobody here wrote. It moves one for one with the aim, which also confirms
the pixel-exact horizontal reading. `to7-dev-tools pen` does that run and
`tests/lightpen_menu.rs` keeps it.

BASIC agrees too. `INPEN X,Y` with the pen on (248, 120) prints `248 120`, and
it prints `-1 -1` on the picture's first line and its last column — which are
**exactly** the two blind spots the sweep counts, derived from MAME's source
and never told to BASIC.

## Cassette

[cassette.md](cassette.md) is the whole of it: the format, the encoding, the
demodulation, the motor, the output pin, and where each piece lives. What
follows is what was checked.

### Reading

A `.k7` file is not a recording — it is the stream of bytes the BIOS routine
would return — so loading one means the opposite of parsing: the bytes go back
into the **timed signal** a real tape carried, and the ROM's own demodulation
routine reads it off the pin, bit by bit, exactly as it would from a
magnetophone. Nothing here short-circuits that routine, and a "fast load" that
injected the bytes would be skipping the part of the machine under test.

The part that is easy to get backwards: **the pin does not carry the tone.**
The demodulator is in the tape recorder, not in the software — two filters and
a comparator — so bit 7 of the MC6846's port carries a level, and what the ROM
measures is how long that level lasts. And the motor line matters as much as
the signal: `CA2` low is a *running* motor, and a `CA2` nobody has configured
is pulled up, which is a stopped one. Get that backwards and a tape inserted at
start-up has run for minutes before anything asks for it.

**The mechanism is measured against MAME**, with a 6809 program that starts the
motor, waits out the synchronisation run at the head of the tape and then
samples the pin 256 times, eight to a bit — on both machines, from the first
edge, so that both runs are in phase with the *tape* rather than with each
other's clocks. **All 256 samples agree away from a transition.** Twelve
differ, every one within two samples — a quarter of a bit — of where MAME puts
an edge. The wide runs agree outright: 89 samples high, 8 low, 89 high, on both
machines, which is an `$FF` filler byte and a block's `$01` read twice by two
independent demodulators.

**BASIC reads a tape we built.** Boot with the cartridge, insert a synthetic
`.k7`, type `LOAD`, and the monitor's routine demodulates it, BASIC's block
reader finds the marker, accepts the checksum, and the program lands byte for
byte where BASIC keeps it — `LIST` shows it and `RUN` runs it. The layout of a
saved program was read off a real `SAVE`, recorded as audio and turned back
into a `.k7` by `to7-tools wav-to-k7`.

![LOAD reading a tape we built](to770-cassette-load.png)

One thing about that picture is worth naming: the checksum rule is **not
MAME's**, because MAME never checks one on a TO7. It was read out of BASIC's
own block reader at `$3AA7`, which starts its sum at type plus size and
demands the byte on tape equal it. The same disassembly gave up one more
requirement, found by watching the machine hang on a tape that broke it: a
block needs **five consecutive `$FF` bytes** in front of it or the reader never
synchronises.

Dumps of real tapes are read with their defects: bytes before the leader are
skipped, a leader byte with a bit or two wrong is still leader, and a block
whose checksum does not match goes on the tape as it is, for BASIC to report
as an I/O error — as it does, at the same line, on a damaged dump in MAME.

### Writing

`SAVE` at BASIC's prompt records, and nothing short-circuits that end either:
the monitor asks the MC6846's timer to interrupt it at every half-period, the
timer's output pin, `CTO`, toggles at each expiry, and the emulator listens to that pin
once per instruction. A recording head measures the interval between its edges
— short is a 1, long a 0 — sums those intervals over a burst of one frequency
and divides by the length of a bit. **The sum is right where no single term
is**: the level is only looked at between instructions, so every edge is seen a
few cycles late, and a late edge shortens the next interval by as much.

The proof is a program saved and loaded back. BASIC writes a tape, the bits are
decoded, the blocks are parsed, and a second machine that has never seen the
program loads it — identical, to the byte. The tape's own bytes are checked
against the memory they came from halfway along, so two mistakes cancelling
each other have nowhere to hide.

### Converters

`to7-tools k7-to-bas` lists the BASIC programs on a `.k7` into `.bas` files, by
the rules of BASIC 1.0's own `LIST` routine; the two recorded programs list
back into the text they were typed from, byte for byte. Protected and
ASCII-saved programs are refused.

`to7-tools bas-to-k7` stores a `.bas` the way typing it at BASIC's prompt
would, and writes the image the way `SAVE` does; the two recorded programs come
out as their recordings, byte for byte. The tokeniser is checked against
BASIC's own routine, called on the emulated machine: every keyword, fifty edge
cases and three hundred random lines give the same bytes.

The keyword tables in `to7_files::basic` are **transcribed from the
cartridge** — statements and operators from offset `$0092` (86 entries, as the
descriptor at `$38A9` says), functions from `$01CF` (39 entries) — and
**checked by the ROM**: `crates/to7-files/tests/basic_tables.rs` compares them
with `roms/basic.m7` whenever it is present and skips, saying so, when it is
not. The binary file layout `binary::save` writes was read out of BASIC 1.0's
`SAVEM` at `$2D68` and checked against `LOADM` at `$2F8A`; that is
self-consistency of the ROM's two routines, not a comparison with a recording.

`to7-tools wav-to-k7` decodes synthetic recordings of the monitor's writer
back into the bytes that were written. The sampling point of each byte,
`START_OFFSET`, was **measured**: decoding every byte value and a whole program
at 22.05, 44.1 and 48 kHz succeeds for every offset from 22 to 54 hundredths of
a bit and fails outside it, and 38 is the middle, sixteen hundredths from either
end. A test keeps a margin of twelve either side, so a change that narrows it
fails rather than working by luck.

`to7-tools img-to-k7` writes its loader at `$6800`, above `$65FB`, the highest
byte BASIC and the ROM were **measured** to use for themselves while `LOADM`
runs (RAM filled with a marker, a tape loaded over it). A picture drawn from
the tape is checked on the emulated machine: video RAM after `LOADM` and
`EXEC` equals the pages the encoder produced.

## Sound

Two sources, mixed equally into one speaker: the buzzer, on the MC6846's
`CP2`, and a 6-bit DAC on the game PIA's port B. The machine reads both pins
at every instruction boundary and averages the mix into samples at whatever
rate the frontend asks for; the frontend filters out the standing level, as
the coupling capacitor on the board does, and plays them through `cpal`.

**The wiring is transcribed from MAME, not compared against it.**
`thomson.cpp` routes the MC6846's `cp2` to a one-bit DAC and the game PIA's
port B to a 6-bit R-2R DAC, both at a volume of 0.5; `mc6846.cpp` drives `CP2`
at the level of `PCR` bit 3 when bits 5 and 4 are both set, after its port
reset block rather than inside it; `to7_game_portb_out` keeps the low six bits.
The TO7/70 has no mute: MAME's comes from the TO8's MC6846. Each of these is
tested over its whole input space — every `PCR` value from either level, every
DAC byte with the buzzer up and down — against the rule written by bit number
rather than against the masks the code uses.

**The resampling is checked by self-consistency.** Each sample is the level
averaged over its window, counted in a unit where a cycle and a sample are
both whole, and the tests hold it to that: ten seconds of irregular
instructions at 22.05, 44.1, 48 and 96 kHz give exactly as many samples as the
duration times the rate; the same program handed over an instruction at a time
or a cycle at a time gives the same samples to the bit; an edge inside a window
weighs by the time on each side of it. End to end, programs in assembly drive
the real chips: a buzzer loop of 497 cycles a half-period plays 1 006 Hz to
within 0.1 Hz, the DAC at full scale is exactly half the mix, and a port B left
as inputs drives nothing.

**And it was listened to.** The key click, `BEEP` and `PLAY"DOREMIFASO"` in
BASIC 1.0 sound right. That is the whole of the evidence that the result is
what a TO7/70 sounds like.

What was deliberately not done is a comparison with MAME at the cycle. The
instants of the writes are already compared — they are the CPU's, and the boot
trace and the corpus cover them — and what turns a write into a level is the
three-line transcription above. Past that the two resamplers are different
code, and comparing them would prove nothing about the machine. A comparison
would also diverge by design: MAME dates a write to the cycle it happens on,
and this machine to the end of the instruction that made it, a few
microseconds later by the same rule every time — see `to7-core/src/clock.rs`.
A sound that is heard to be wrong is what would make the comparison worth
building.

## Save states

A save state is the whole machine — CPU, RAM, every chip, held keys, the light
pen, the tape and where its head is — in a `.sav` of about 131 KB, plus about
1.4 bytes per byte of tape; ROMs and cartridge named by fingerprint and never
copied, and a mismatch refused. A resumed machine steps identically to one
never interrupted. The format is [savestate.md](savestate.md).

## Not implemented

Still absent, and deliberately: the extension I/O. There is no
disassembler yet. The MC6846 has four comparison modes unimplemented,
as in MAME.
