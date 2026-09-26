# rusto770

A Thomson TO7/70 emulator written in Rust.

## Status

**The CPU is complete**: the instruction set, and the hardware interrupt lines
around it. Addressing-mode decoding, the whole regular 8-bit block — `LDA`/`LDB`, `STA`/`STB`, and `ADD`, `ADC`, `SUB`,
`SBC`, `CMP`, `AND`, `BIT`, `OR`, `EOR` on both accumulators in all four
addressing modes; every branch, short and long; the whole stack group —
`JMP`, `JSR`, `BSR`, `LBSR`, `RTS`, `PSHS`/`PULS`/`PSHU`/`PULU`, `RTI`,
`SWI`/`SWI2`/`SWI3`, `CWAI`, `SYNC`; the whole 16-bit block — `LDD`, `LDX`,
`LDY`, `LDU`, `LDS` and their stores, `ADDD`, `SUBD`, the five compares, and
`LEAX`/`LEAY`/`LEAS`/`LEAU`; the whole read-modify-write block — `NEG`,
`COM`, `LSR`, `ROR`, `ASR`, `ASL`, `ROL`, `DEC`, `INC`, `TST` and `CLR`, on
either accumulator and on memory; and the transfers and odds and ends —
`TFR`, `EXG`, `ANDCC`, `ORCC`, `ABX`, `MUL`, `SEX` and `DAA`. **268 opcodes**
across the three opcode pages, plus **eleven undocumented encodings that are
exact aliases** of instructions already in that list — the silicon ignores bit
0 of a `NEG` or an `LSR` opcode, and `$1B` is a second `NOP`. Everything else
is undocumented, and traps.

`NMI`, `FIRQ` and `IRQ` reach the CPU through the `Bus`, are sampled between
instructions, and carry their three different sequences: twelve bytes and E set
for `NMI` and `IRQ`, three bytes and E cleared for `FIRQ`. `NMI` is
edge-triggered and inhibited until the first `LDS`, `IRQ` sets `I` alone so a
`FIRQ` can preempt its handler, and both `CWAI` and `SYNC` wake the way the
datasheet describes — `CWAI` without stacking a second frame, `SYNC` resuming
at the next instruction when the interrupt is masked.

**The CPU is also under an independent oracle now.** `to7-tools` drives MAME's
`to770` driver and harvests a corpus of 7072 cases — every one of the 221
opcodes whose `PC` continues linearly, 32 cases each, with the machine state
before and after each instruction and the cycles it cost. Nothing in the corpus
is computed: MAME's trace records what the state actually was, so a bug in the
harness cannot manufacture a wrong expectation. Thirty-one cases disagreed, across three
behaviours; `corpus/DISAGREEMENTS.md` records each one with its evidence, the
decision taken, and what was done about it. One was a bug on our side and is
fixed — a 16-bit store through an auto-modifying postbyte writes the register
from *after* the modification. One is ours to keep, and `DAA`'s `V` is declared
as a known divergence narrow enough that a regression still fails. Two were
expected and turned out not to exist.

**And the boot is measured.** `to7-tools` runs the machine against a MAME trace
of the monitor actually booting and reports how many instructions the two
execute identically. That number is the progress meter for everything that
follows, a test keeps it from going backwards, and where it stops is what says
what to build next — no guessing about which peripheral matters first.

**`to7-core` has begun.** The memory map, the cartridge window, base and banked
RAM, the two video pages with the one bit of the MC6846 that selects between
them, and both MC6821 PIAs with their interrupt lines wired — the system PIA to
`FIRQ`, the game PIA to `IRQ`.

**The score went 31379 → 47335 → 312287**, and that last number is not a wall:
nothing diverges any more. What limits it is how much of MAME's trace was
captured, not the emulator — so captures are now **windows**, each one starting
from a save state where the last stopped, and the record is a high-water mark:
**verified from reset through cycle 1 536 009**.

**And the machine has a screen.** `to7-core` turns the two video pages into a
320 x 200 frame of palette indices — the colour encoding, the palette and the
border taken from MAME's `to_video.cpp` and `thomson_m.cpp` and cited where
they are used — and `to7-tools` renders it to a PNG and compares the bytes
behind it against MAME's own video RAM.

![the TO7/70 startup screen](docs/to770-boot-screen.png)

That is the monitor's startup screen, rendered from our video RAM at cycle
**2 048 011**, and **all 16 384 bytes of it match MAME's**, both pages, at that
cycle and at ten others out to cycle 8 192 010. The capture point is half a
million cycles past the instruction-by-instruction mark, so a stretch of
execution nobody had ever checked is now checked at its end state — 16 KB
instead of the hundreds of megabytes of trace the same ground would cost.

**And the slot has something in it.** A Memo7 cartridge is a raw dump, bank
*n* at offset *n* x 16 KB, behind a window whose bank moves two ways: a write
to `$0000-$1FFF`, and — this one is easy to miss — a **read** of
`$0000-$0003`, which returns the byte from the bank that was showing and
selects a new one. MAME installs that read handler for any loaded cartridge,
one bank or four, and the monitor's own presence test walks straight through
it: a checksum over `$0000-$0019` seeded with `$55` and checked against
`$001A`. With BASIC 1.0 in the slot it comes out right, and the monitor offers
it.

![the TO7/70 monitor offering BASIC 1.0](docs/to770-basic-menu.png)

That is our machine at cycle **2 048 009** with `basic.m7` in the slot, and
**all 16 384 bytes of it match MAME's** running the same cartridge. The boot
trace matches too: **311 963 instructions**, the whole capture, nothing
diverging. That number is *not* the empty slot's, and cannot be confused with
it — a cartridge boot is a different program, so each configuration keeps its
own capture, its own high-water mark and its own floor, and a comparison whose
capture came from the other machine is refused rather than scored.

Nobody has pressed `1` yet, so BASIC has not started: the monitor is going
round its key-scan delay loops at `$F1C3` and `$FBC1`, waiting for a keyboard
that does not exist yet. Nothing is stalled and nothing is waiting on a clock.

A window taken **past the menu** says so with evidence rather than by
inspection: 256 611 further instructions, cycles 1 177 007 to **2 201 007**,
nothing diverging. Over that whole stretch the monitor never reads the beam
counters, never arms the MC6846's timer, and writes the system PIA's `CRA`
exactly once — with `CA1`'s interrupt bit clear, and `F` and `I` masked
throughout. It is scanning the keyboard, and waiting.

**And now the machine has a clock.** Three things move with time: the beam,
the 50 Hz signal it puts on the system PIA's `CA1` — 19 968 cycles a frame,
so 50.08 Hz — and the MC6846's timer, which counts, reloads and raises `IRQ`.
They advance by catch-up at instruction boundaries, driven by a single `step`
on a `System` that owns the CPU as well as the machine, so that nothing can
advance one without the other.

The beam is the part that could be checked against the oracle, and was: MAME's
four gate-array registers, dumped at a known cycle, **agree with ours exactly**
— at three points, in both configurations. Lining them up turned up a
one-cycle phase difference between the two frame clocks, which is measured and
named rather than assumed away; `frame::MAME_PHASE` carries the three
measurements.

No interrupt fires during the boot even so. The frame signal arrives and the
PIA latches it — `CRA` reads `$BC`, flag and all — but the monitor never
enables it and never looks.

**And now we can ask the hardware a question of our own.** Until here the guest
has always been the monitor: we watch what it happens to do and infer what we
can. `to7-tools` now has a **probe facility** — a 6809 program of ours,
assembled by `asm6809`, loaded into both emulators, run, and its buffer
compared byte for byte. Both sides run the same instructions, so the comparison
is exact: any difference at all is a real difference in the machine.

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

**And the machine now answers when a key is pressed.** The 8 x 8 matrix
behind the system PIA — port B selects a row, port A reads it back — with
`Machine::set_key` naming keys rather than rows and bits, and the table itself
one greppable line per key.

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

**So BASIC starts.** Hold `1` from the reset, boot with the cartridge in the
slot, and the monitor hands over:

![BASIC 1.0 running on our machine](docs/to770-basic-started.png)

### What that last comparison is worth, exactly

Less than the ones before it, and the difference is worth writing down rather
than glossing.

Every comparison until here was exact because the machine was passive: same
ROMs, same cartridge, no input, so both sides ran the same instructions and a
cycle count meant the same thing on each. A held key breaks that. On MAME the
key goes down when a hand decides — in this run, over a million cycles after
ours — so the two machines are no longer doing the same thing at the same
cycle, and "identical" becomes "converged to the same state".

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

**And now it can be used.** `to7-desktop` is a window, a keyboard and the
machine running at its own speed: 19 968 cycles, present, wait for the frame's
own deadline. Nothing in it decides anything about the machine — if timing or a
peripheral needs fixing it goes in `to7-core`, where the instruments can reach
it — so what is left is small enough to test: the best-fit integer scaling and
its centring, the pacing arithmetic, and the key table.

Two things it settled that no still image could. **The cursor blinks**, and
**BASIC accepts a typed command**: `PRINT 2+3` gives `5`.

![PRINT 2+3 answered on our machine](docs/to770-basic-print.png)

The first attempt at typing found a real bug, and found it the way this project
prefers. `1` would not start BASIC — because on an AZERTY keyboard a digit is
typed *with* shift, the shift travelled to the machine alongside the digit, and
the TO7/70's digits are unshifted. Rather than guess, the question went to the
machine: held from reset, `1` starts BASIC and `1` with shift does not; at the
prompt, `PRINT` and shift-`PRINT` both give `PRINT`, and `* + - . , /` under
shift give `:;=><?`. That last row is a **cross-check**, not just a
measurement: those are exactly the shifted legends MAME's `INPUT_PORTS` give
for the same six keys, so two independent sources agree. The shift is now the
key table's business and not the host's, and no digit carries one.

Presentation had to be measured too. It started on `softbuffer`, the smaller
dependency and the right first choice, and that does not hold: its `present`
costs about 12.5 ns a pixel on macOS, so a Retina 4x window is 52 ms against a
19.968 ms frame — half the frames were being dropped. `pixels` carries the
buffer to the GPU instead; the scaling stays ours, and tested. Drops went from
699 in 1430 to 110 in 1020, all of them in the first two seconds.

**And the machine the TO7 is remembered for has its pen.** A light pen does not
measure a position, it measures an *instant*: the beam sweeps past the point it
is aimed at, the pen sees the flash, and the machine reads its beam counter.
That is what the counter at `$E7E4-$E7E7` is for, and it is why the clock had
to come first.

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

![the monitor's light pen calibration target](docs/to770-lightpen-target.png)

Point at the target and it returns to the menu, having written **17** at
`$60D2` — the same `TO7_LIGHTPEN_DECAL`, arrived at from the other side, by
code nobody here wrote. It moves one for one with the aim, which also confirms
the pixel-exact horizontal reading. `to7-tools pen` does that run and
`tests/lightpen_menu.rs` keeps it.

BASIC agrees too. `INPEN X,Y` with the pen on (248, 120) prints `248 120`, and
it prints `-1 -1` on the picture's first line and its last column — which are
**exactly** the two blind spots the sweep counts, derived from MAME's source
and never told to BASIC.

**And there is a tape in the reader.** A `.k7` file is not a recording — it is
the stream of bytes the BIOS routine would return — so loading one means the
opposite of parsing: the bytes go back into the **timed signal** a real tape
carried, and the ROM's own demodulation routine reads it off the pin, bit by
bit, exactly as it would from a magnetophone. Nothing here short-circuits that
routine, and a "fast load" that injected the bytes would be skipping the part
of the machine this milestone is about.

The part that is easy to get backwards: **the pin does not carry the tone.**
The demodulator is in the tape recorder, not in the software — two filters and
a comparator — so bit 7 of the MC6846's port carries a level, and what the ROM
measures is how long that level lasts. And the motor line matters as much as
the signal: `CA2` low is a *running* motor, and a `CA2` nobody has configured
is pulled up, which is a stopped one. Get that backwards and a tape inserted at
start-up has run for minutes before anything asks for it.

**And the tape can be written.** `SAVE` at BASIC's prompt records, and nothing
short-circuits that end either: the monitor asks the MC6846's timer to
interrupt it at every half-period, the timer's output pin toggles at each
expiry, and the emulator listens to that pin once per instruction. A recording
head measures the interval between its edges — short is a 1, long a 0 — sums
those intervals over a burst of one frequency and divides by the length of a
bit. **The sum is right where no single term is**: the level is only looked at
between instructions, so every edge is seen a few cycles late, and a late edge
shortens the next interval by as much.

The proof is a program saved and loaded back. BASIC writes a tape, the bits are
decoded, the blocks are parsed, and a second machine that has never seen the
program loads it — identical, to the byte. The tape's own bytes are checked
against the memory they came from halfway along, so two mistakes cancelling
each other have nowhere to hide.

`docs/cassette.md` is the whole of it: the format, the encoding, the
demodulation, the motor, the output pin, and where each piece lives.

**The mechanism is measured against MAME**, with a 6809 program that starts the
motor, waits out the synchronisation run at the head of the tape and then
samples the pin 256 times, eight to a bit — on both machines, from the first
edge, so that both runs are in phase with the *tape* rather than with each
other's clocks. **All 256 samples agree away from a transition.** Twelve
differ, every one within two samples — a quarter of a bit — of where MAME puts
an edge. The wide runs agree outright: 89 samples high, 8 low, 89 high, on both
machines, which is an `$FF` filler byte and a block's `$01` read twice by two
independent demodulators.

**And BASIC reads a tape we built.** Boot with the cartridge, insert a
synthetic `.k7`, type `LOAD`, and the monitor's routine demodulates it, BASIC's
block reader finds the marker, accepts the checksum, and the program lands
byte for byte where BASIC keeps it — `LIST` shows it and `RUN` runs it. The
layout of a saved program was read off a real `SAVE`, recorded as audio and
turned back into a `.k7` by `to7-tools wav-to-k7`.

**And a tape can be read as text.** `to7-tools k7-to-bas` lists the BASIC
programs on a `.k7` into `.bas` files, by the rules of BASIC 1.0's own `LIST`
routine; the two recorded programs list back into the text they were typed
from, byte for byte. Protected and ASCII-saved programs are refused.

**And a program can be written to a tape.** `to7-tools bas-to-k7` stores a
`.bas` the way typing it at BASIC's prompt would, and writes the image the
way `SAVE` does; the two recorded programs come out as their recordings, byte
for byte. The tokeniser is checked against BASIC's own routine, called on the
emulated machine: every keyword, fifty edge cases and three hundred random
lines give the same bytes.

Dumps of real tapes are read with their defects: bytes before the leader are
skipped, a leader byte with a bit or two wrong is still leader, and a block
whose checksum does not match goes on the tape as it is, for BASIC to report
as an I/O error — as it does, at the same line, on a damaged dump in MAME.

![LOAD reading a tape we built](docs/to770-cassette-load.png)

Two things about that picture are worth naming. The command is **`LOAD`, not
`CLOAD`** — BASIC 1.0 does not have the word, whatever other Microsoft BASICs
call it; its keyword table holds `LOAD`, `SAVE`, `SKIPF` and `MOTOR`. And the
checksum rule is **not MAME's**, because MAME never checks one on a TO7: it was
read out of BASIC's own block reader at `$3AA7`, which starts its sum at type
plus size and demands the byte on tape equal it. The same disassembly gave up
one more requirement, found by watching the machine hang on a tape that broke
it: a block needs **five consecutive `$FF` bytes** in front of it or the reader
never synchronises.

Still absent, and deliberately: sound and the extension I/O.

| Component | Status |
|---|---|
| Indexed addressing modes | ✅ decoded, evaluated, tested |
| Registers and CC | ✅ |
| 6809 instruction set | ✅ complete (268 opcodes) |
| Multi-page opcode decoding | ✅ all three pages |
| Interrupts | ✅ `SWI`/`RTI`, `NMI`/`FIRQ`/`IRQ`, `CWAI`/`SYNC` wake-up |
| Assembler (for tests) | ✅ every implemented opcode, two passes |
| MAME-harvested corpus | ✅ 7072 cases, 221 linear opcodes, replayed on every run; branches and control flow deferred |
| Boot trace comparator | ✅ verified from reset through cycle 1 536 009 empty, 2 201 007 with BASIC, no divergence left |
| Windowed capture | ✅ save-state anchored, alignment asserted, gaps refused |
| TO7/70 memory map | ✅ cartridge window, RAM banks, the two video pages |
| Cartridge slot | ✅ `.m7` images, 1 to 4 banks, both bank selects |
| MC6846 | ✅ the parallel port and the timer; four comparison modes unimplemented, as in MAME |
| System and game PIAs | ✅ MC6821, both instances, `FIRQ`/`IRQ` wired |
| Peripheral clock | ✅ instruction-level catch-up, one `step` on `System` |
| Disassembler | ⬜ |
| Video RAM vs MAME | ✅ 16 384 of 16 384 bytes, both pages, at cycle 2 048 011 — and again with BASIC 1.0 in the slot at 2 048 009 |
| Video output | ✅ 320 x 200 frame, computed on demand; PNG in the tool |
| Video timing | ✅ 19 968 cycles a frame, both `INIT` edges, `CA1` and the `FIRQ` behind it |
| Video gate array | ✅ `$E7E4-$E7E7`: beam position, matching MAME's at three cycles; bit 0 switches the counter to the pen |
| Probe facility | ✅ our own programs run on both emulators and compared byte for byte; the `INIT` edges, and the keyboard matrix |
| Keyboard | ✅ the 8 x 8 matrix; four keys measured against MAME, the rest transcribed and marked so |
| Light pen | ✅ four pulses a frame on `CB1` → `FIRQ`, the counter it takes over, the button on the MC6846's port; **transcribed from MAME, not compared against it** |
| Cassette | ✅ `.k7` in, the signal rebuilt and demodulated as MAME does, the motor on `CA2`; **256 of 256 samples agree with MAME away from a transition**, and BASIC's `LOAD` reads a tape we built. And out: a recording head decodes the square wave the monitor's writer clocks onto the MC6846's `CTO`, and **a program BASIC saved loads back into a second machine, byte for byte** |
| Cassette tools | ✅ `wav-to-k7`: an audio recording into a `.k7`; `k7-to-bas`: tokenised BASIC programs into `.bas` text; `bas-to-k7`: `.bas` text into a `.k7`, as `SAVE` writes it |
| Sound | ⬜ |
| Frontend | ✅ `to7-desktop`: window, keyboard, the mouse as the light pen, reset, fullscreen, screenshot; a cassette in at start-up or swapped from a native `Cassette` menu (macOS and Windows — `muda` needs a GTK window on Linux), with the motor shown on the cursor and the tape's progress in the title; a blank tape, a recording head, a rewind and a `.k7` written out, all four on keys because Linux has no menu; nine save state slots on the keyboard and in a `State` menu; no sound |
| Save states | ✅ the whole machine — CPU, RAM, every chip, held keys, the light pen, the tape and where its head is — in a `.sav` of about 131 KB, plus about 1.4 bytes per byte of tape; ROMs and cartridge named by fingerprint and never copied, and a mismatch refused. A resumed machine steps identically to one never interrupted. Kept in the platform's user data directory |

## Layout

```
crates/
  m6809/      the CPU alone, knows nothing about the TO7/70
  asm6809/    a small 6809 assembler, so tests can be read
  to7-core/   the machine around the CPU: memory map and peripherals
  to7-desktop/ the window, the event pump and the machine at its own speed
  to7-files/  romsets, cartridge and cassette images in, screenshots out
  to7-tools/  the corpus pipeline, the boot trace comparator and the probes
corpus/       the harvested cases, one file per mnemonic
scripts/      the macOS half of a release build, run where the SDK is
```

Coming: sound (`cpal`).

The `m6809` crate is `no_std` by design: the `std` feature only serves the test
utilities. That keeps the door open to WebAssembly.

## Building a release

Two commands, and the second one only on a Mac:

```sh
docker buildx build --output type=local,dest=dist .
./scripts/dist-macos.sh
```

Together they produce all four platforms, in one directory:

```
dist/
  linux-x86_64/rusto770
  linux-aarch64/rusto770
  windows-x86_64/rusto770.exe
  macos-x86_64/rusto770
  macos-aarch64/rusto770
```

**The binary is `rusto770` and the crate is `to7-desktop`.** On macOS that is
not a preference: with no `.app` bundle to read a `CFBundleName` out of, AppKit
titles the application menu with the process name, which is the executable's
file name. See `crates/to7-desktop/Cargo.toml`.

The first command needs Docker with buildx and nothing else — no Rust
toolchain on the host, no development packages. The second needs Xcode's
command line tools, because it is the one that cannot be containerised.

Only the frontend is shipped. `to7-tools` is instrumentation for this
repository's own measurements, and `asm6809` is a library with no binary
target at all. ROMs are neither built nor bundled: they are not
redistributable, `.dockerignore` keeps `roms/` out of the build context
entirely, and the binary reads a romset zip at run time.

### The container, and what it decides

The last stage of the `Dockerfile` is a `scratch` image holding nothing but the
binaries, which is why the build is driven with `--output` rather than
`docker run`: it writes them straight onto the host and leaves no container
behind.

The builder is pinned to `linux/amd64`, not inherited from the host. Without
that, the stage named `linux-amd64` quietly emits an arm64 binary on an Apple
Silicon machine — a stage that lies about what it produced. Everything is a
cross-build from one fixed builder instead, so the same three artifacts come
out anywhere; the price is emulation on an arm64 host, which Docker Desktop's
Rosetta backend makes cheap enough.

Neither Linux stage installs a single development package, and that is not an
oversight. winit reaches X11 through `x11-dl` and Wayland through
`wayland-sys`, both of which `dlopen` their library at run time rather than
linking it, and wgpu reaches Vulkan the same way through `ash`. So the build
needs a libc and nothing more, and the binary picks up whatever display stack
the machine running it actually has.

Windows is built for the **GNU ABI** rather than MSVC. mingw-w64 is a Debian
package and needs nothing downloaded from Microsoft at build time, which is
what keeps the image reproducible and free of a click-through licence; the ABI
difference matters to someone linking C++ against us and to nobody running an
emulator. `+crt-static` links the runtime in, and the resulting `.exe` was
checked to import only system DLLs — it travels alone.

### Why macOS is not in the image

Cross-compiling for macOS needs Apple's SDK, which is not redistributable and
whose licence ties it to Apple hardware; on top of that `pixels` reaches the
GPU through Metal, whose frameworks live in that same SDK. An image claiming
to build for macOS would either ship something it has no right to ship or
produce a binary that has never seen a Metal header.

So macOS is built where the SDK already is. `scripts/dist-macos.sh` does both
targets — the arm64 one natively, the x86_64 one as a cross-build the Xcode
toolchain supports out of the box — and writes them into the same `dist/` the
container does. It refuses to run anywhere but macOS, rather than letting
`rustup target add` succeed and the link fail in a pile of missing frameworks.

### In CI

`.github/workflows/release.yml` runs the same two things: the image, and this
same script on a `macos-14` runner. The script is called rather than inlined,
so a release built on a runner and one built on a desk are the same build.

A third job collects the five artifacts, makes one archive per platform —
`.tar.gz`, or `.zip` for Windows — writes a `SHA256SUMS` beside them, and on a
`v*` tag publishes them as a release. It also runs on `workflow_dispatch`,
where the archives are named after the short SHA instead of a version and no
release is created.

## Architecture decisions

**The CPU talks to the world only through the `Bus` trait.** It is generic over
it, hence monomorphized, hence the indirection costs nothing at runtime.
`Bus::read` takes `&mut self`: reading a PIA register acknowledges an
interrupt, reads have side effects and the type ought to say so.

**Indexed decoding is pure and separate from evaluation.** `indexed::decode`
turns a postbyte into an `IndexMode` without touching the CPU; `Cpu::eval_indexed`
then applies the side effects. The disassembler will consume the same decoder as
execution, which keeps the two from diverging.

**The ALU is pure and tested against an independent reference.** `alu::add8`
and `alu::sub8` take values and return values; their unit tests re-derive every
flag from its definition (does the exact result fit in an `i8`? did the unsigned
sum exceed 255?) and compare over all 131072 input combinations. The fast
implementation is opaque; the reference is obviously correct; agreement over the
whole space is the proof. The eleven read-modify-write operations get the same
treatment for free, being functions of a single byte. The 16-bit pair cannot be
swept exhaustively — 2³² pairs is too many — so it is swept structurally
instead: every one of the 65536 operand values against the nine where the sign
and carry boundaries live, both ways round, plus those nine against each other.
Deterministic, no PRNG.

**Some instructions are defined by an access, not by a result.** `CLR` on
memory *reads* the location before overwriting it, and on a TO7/70 that read is
what acknowledges a PIA interrupt — which is why `Bus::read` takes `&mut self`.
An emulator that treats `CLR` as a pure write passes every value-based test
there is and then hangs on real software. `tests/common`'s `TracingBus` records
the sequence of accesses so the tests can assert it, and the same bus holds the
three interrupt lines: an `IRQ` a handler forgets to acknowledge re-enters for
ever, and only a bus that drops a line *because it was read* can show it.

**Everything counts its cycles from the start**, even though the main loop does
nothing with them yet. TO7 sound comes out of a 1-bit DAC toggled by hand by the
CPU: without cycle timestamps on the writes, no correct waveform reconstruction
is possible.

**Branch conditions are tested against what a comparison means**, not against a
second copy of the flag formula. Every signed branch is run over all 65536
operand pairs and checked against Rust's own `i8` ordering; the unsigned ones
against `u8` ordering. That catches both a wrong flag and a condition reading
the right flag the wrong way round.

**The assembler is a test tool, and it lives outside the CPU.** A program
written as `&[0xD6, 0x01, 0xDB, 0x03, ...]` and a comment saying what it means
are two independent claims with nothing confronting them, so `asm6809` exists
to let a CPU test be read:

```
        org   $1000
        lda   #$00
        ldb   #$04
loop:   adda  ,x+
        subb  #$01
        bne   loop
done:
```

It is a separate crate because `m6809` keeps zero dependencies and stays
`no_std`, while the assembler uses `logos` for its lexer. `m6809` dev-depends
on it in turn — a cycle Cargo allows, because dev-dependencies are not part of
the normal build graph.

Opcode selection is a **reverse lookup of the same opcode table the dispatcher
uses**, so the assembler can only emit instructions the emulator implements: a
mnemonic the dispatcher lacks is an unknown word rather than bytes that trap at
run time. The register pairs go further — `tfr a,x` mixes an 8-bit register
with a 16-bit one, which the datasheet leaves undefined, so the assembler
refuses it at the exact column rather than emitting a postbyte the CPU would
trap on. And it never guesses a size from a symbol — the widest form is the default and
`<` is the only thing that narrows it — which makes assembly a single
deterministic pass over sizes, with no convergence loop for a test to depend
on.

**Undocumented behaviour traps rather than being approximated.** `TFR A,X`
does *something* on real silicon, and the 6809Decoder notes describe what; it
is still undocumented, so `m6809` returns a trap of its own — distinct from an
illegal opcode, because `$1F` is a perfectly legal opcode and it is the
postbyte we refuse. Two flags go the other way, and for the same reason: the
datasheet calls V undefined after `DAA` and cleared after `SEX`, and both are
implemented as the silicon computes them, because there the notes say what the
hardware does. Where nobody knows, we refuse; where somebody measured, we
follow.

**An alias is not a behaviour, and the eleven of them run.** `$01` is `NEG`
direct because the decoder never looks at bit 0 of a `NEG` opcode, and there
is nothing to approximate: it is the same instruction reached by a second
encoding. `m6809::opcodes::ALIASES` lists them with the argument, and
`crates/m6809/tests/aliases.rs` proves each one leaves the machine exactly as
its documented twin does, over every operand byte and every condition code.
Refusing them was not free — commercial cassettes sprinkle them through their
loaders as cheap protection against an emulator that decodes only the
datasheet, and *Les Passagers du Vent* trapped on the first instruction of
its own.

**A round-trip test cannot check a stacking order.** `PSHS` and `PULS` share a
register order, and so do the interrupt sequence and `RTI`: two mistakes that
match cancel out and every round-trip still passes. So one test puts a
distinguishable value in every register and reads the twelve raw bytes back off
the stack. It is the only thing standing between us and a symmetric bug.

## Design records

- [Building a 6809 test corpus from MAME](docs/corpus-from-mame.md) — why the
  corpus is harvested rather than predicted, how a case is shaped, what the
  memory map costs, and the four things that went wrong on the way.
- [The cassette](docs/cassette.md) — technical reference: the signal
  encoding, the demodulated input pin, the motor line, the `.k7` block format
  and checksum, and the ROM routines that read a tape.
- [Save states](docs/savestate.md) — technical reference: what a save state
  holds and leaves out, the file layout byte for byte, every refusal, the
  versioning rule, and how slots are named and where they are kept.

## References

- Motorola MC6809 / MC6809E datasheet — the documented semantics.
- [Undocumented 6809 behaviours](https://github.com/hoglet67/6809Decoder/wiki/Undocumented-6809-Behaviours)
  (David Banks) — what the silicon actually does. Established by logic-analyzer
  capture.
- [Motorola 6809 and Hitachi 6309 Programmer's Reference](https://colorcomputerarchive.com/repo/Documents/Books/Motorola%206809%20and%20Hitachi%206309%20Programming%20Reference%20(Darren%20Atkinson).pdf)
  (Darren Atkinson) — per-instruction prose and cycle counts, clearer than the
  datasheet on `CWAI` and `SYNC`. Secondary to the datasheet where they differ.
- [DCMOTO](http://dcmoto.free.fr/) — the reference Thomson emulator, and its
  debugger, for trace comparison.
- [6809.uk](https://6809.uk/) — online assembler and single-stepper, handy for
  building test cases. To be cross-checked against the datasheet: it documents
  neither cycles nor undefined opcodes.
- [raybellis/usim](https://github.com/raybellis/usim) — a 6809 core in C++ under
  MPL-2.0, a candidate oracle for differential testing.

There is **no** `SingleStepTests`-style JSON test suite for the 6809, nor any
equivalent to ZEXALL. This project's test suite is built by hand, from the
datasheet.

## License

Apache License 2.0. The full text is in [LICENSE](LICENSE).

Copyright 2026 Jean-Christophe Sirot.

It applies to every crate in the workspace, the emulator and the two reusable
pieces alike — `m6809`, a 6809 with no dependencies and no `std`, and
`asm6809`, its assembler. Permissive rather than copyleft for those two above
all: a CPU core is a brick somebody builds with, and a licence that decides
what the rest of their program has to be is a brick most people put back down.

**No Thomson ROM is covered by any of this**, because none is here. The ROMs
and the `.k7` and `.m7` images are not redistributable and are not in this
repository; see `crates/to7-desktop/README.md` for where they are expected.

MAME and `usim` are used as oracles and no line of either is in this tree. What
the corpus holds is register states before and after an instruction — facts
about an MC6809E, harvested by a sampler that is this project's own, which is
the reason `rand` was refused.
