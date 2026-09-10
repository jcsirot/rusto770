# The cassette

How a `.k7` file becomes a signal, how the machine hears it, and where each
piece of that lives. Read this before changing anything under
`to7-core/src/cassette.rs` or `to7-files/src/k7.rs`.

## There is no file on a real machine

A TO7/70 has no disk, no counter and no directory. It has a tape recorder
with a jack in the back, and a strip of magnetic tape carrying an
audio-frequency signal — the same kind of signal a person whistling would
make. The monitor ROM reads it by *measuring pulse widths in a busy loop*.

So "load a `.k7`" is not "hand the ROM some bytes". It is: take the decoded
bytes, turn them back into the timed signal a real tape would have carried,
and put that signal on the pin the ROM is watching, cycle by cycle. The ROM
routine then runs for real. Nothing in this emulator short-circuits it, and
nothing should: the demodulation routine is part of the machine being
emulated.

## The chain, end to end

```
 a .k7 file            to7-files::k7          to7-core::cassette         to7-core::machine
┌──────────────┐      ┌───────────────┐      ┌──────────────────┐      ┌───────────────────┐
│ $FF $FF ...  │      │ blocks:       │      │ Tape: 4561 bits  │      │ MC6846 port bit 7 │
│ $01 $3C type │ ───▶ │  start (name) │ ───▶ │ Cassette:        │ ───▶ │ system PIA CA2    │
│ size data crc│      │  data         │      │  head, motor,    │      │  = the motor      │
│ $FF $FF ...  │      │  end          │      │  demodulator     │      │                   │
└──────────────┘      └───────────────┘      └──────────────────┘      └───────────────────┘
   parsing only          no signal,             no files,                 the wiring, and
   no timing             no timing              no blocks                 nothing else
```

Each arrow is a crate boundary, and each boundary is the same one the
cartridge already had: **`to7-core` opens no files**, and **`to7-files` knows
nothing about time**. A frontend reads the file, hands the machine a `Tape`,
and stops there — `to7-desktop --cassette` is nine lines and knows nothing
about a pulse.

## The signal

Three layers, all of them from MAME's `src/lib/formats/thom_cas.cpp` and
`src/mame/thomson/thomson_m.cpp`.

**A byte is eleven bits.** One start bit at 0, eight data bits *low bit
first*, two stop bits at 1 — `K7_PUT_BYTE`. The same framing as a UART
character, and for the same reason: the reader has to find the start of a
byte in a stream with no clock.

**A bit is a burst of tone.** A 0 is five periods at 4.5 kHz; a 1 is seven
periods at 6.3 kHz — `K7_PUT_BIT`. Note what those numbers do:

```
5 / 4500 Hz = 1/900 s        7 / 6300 Hz = 1/900 s
```

Both bursts last **exactly the same 1/900 s**, so every bit occupies the same
length of tape whatever its value, and "which bit is under the head" is a
plain division. The `TO7_BIT_LENGTH` of 0.001114 s that appears in both MAME
files is *not* that period — it is 0.3% longer and is used only to index
MAME's speed-hack array and to print a tape's running time. Taking it for the
bit period would make the signal drift against itself.

**The pin does not carry that wave.** This is the part that is easy to get
backwards. The demodulator is in the *tape recorder*, not in the software —
MAME says so in a comment above `to7_get_cassette`: "the input is demodulated
by the cassette-reader before being sent to the computer: we got 0 when the
signal is around 4.5 kHz and 1 when the signal is around 6.3 kHz". Two
frequency filters and a comparator. So bit 7 of the MC6846's port carries a
**level**, not a tone, and what the ROM measures is how long that level
lasts.

`to7_get_cassette` demodulates by counting: take `TO7_BIT_LENGTH * 15/14` of
signal — a window slightly wider than a bit — count the transitions in it,
and answer 1 if there are at least 13. A window of 6.3 kHz holds 15
transitions and a window of 4.5 kHz holds 10 or 11, so the threshold has two
transitions of margin either side. `Cassette::level_at` is that, transcribed.

### Everything is an integer

Every duration in `cassette.rs` is counted in units of **1/63 000 000 s**,
because that unit is divided exactly by all of them:

| what | seconds | units |
|---|---|---|
| a 6.3 kHz half-period | 1/12 600 | 5 000 |
| a 4.5 kHz half-period | 1/9 000 | 7 000 |
| one bit | 1/900 | 70 000 |
| one CPU cycle | 1/1 000 000 | 63 |
| the demodulation window | 0.001114 × 15/14 | 75 195 |

No floats, no accumulated rounding, and a tape an hour long is as exact as
one bit. Note the one that does *not* divide: a bit is **1111.1 CPU cycles**,
not a whole number, which is exactly why the head's position is kept in these
units rather than in cycles.

### The edges are lopsided, and that is correct

The window looks *forward* from the head. So the demodulated level goes high
before the high bit it belongs to starts, and comes down before the low one
does — the two edges do not move by the same amount, and the effect is that
high runs come back a couple of samples long and low runs a couple short.
MAME's are lopsided the same way. Sampling a bit at its own boundary is
reliable; sampling at its **middle is not**, which is the trap a UART-shaped
reader falls into. `cassette.rs`' tests measure that margin rather than
assuming it.

## The motor

The tape must not move when the motor is off. A `.k7` inserted at start-up
would otherwise have run for minutes by the time a program asked for it, and
every test that depended on timing would be measuring nothing.

The line is the system PIA's `CA2` — `ca2_handler().set(FUNC(
thomson_state::to7_set_cassette_motor))` in `thomson.cpp` — and **two
inversions decide everything**:

1. `to7_set_cassette_motor` is `state ? DISABLED : ENABLED`, so a **low**
   `CA2` is a *running* motor.
2. A `CA2` left as an input is pulled up — MAME's `ca2_output_z` is
   `m_out_ca2 | c2_input` — so a PIA out of reset holds the line high and the
   tape still. That is the state MAME's machine configuration starts its
   cassette in.

`Machine::tick` reads the line every tick rather than being driven by the
write that changed it: a motor is a level, and nothing has to remember to
announce it.

Three states the pin can be in, and all three are MAME's:

| reader | pin |
|---|---|
| nothing in it | **0** (`to7_get_cassette` returns 0 when the cassette does not exist) |
| tape in, motor off | **1** (a stopped tape is not silence) |
| tape in, motor on | whatever the tape says |

## The file

A `.k7` is not a recording. It is, in MAME's words, "the stream of bytes
returned by the BIOS cassette routine" — the tape already demodulated and
de-framed, which is why every Thomson emulator can trade them.

```
$FF $FF $FF ... $01 $3C <type> <size> <size bytes of data> <checksum>
```

| type | what |
|---|---|
| `$00` | start of a program: the data is its name |
| `$01` | a chunk of the program |
| `$FF` | end of a program |

The start block's data carries the only catalogue a tape has:

| data offset | what |
|---|---|
| 0-7 | the name, eight characters, space-padded |
| 8-10 | the extension, three characters |
| 11 | the type: `$00` BASIC, `$01` data, `$02` binary |
| 12 | the mode: `$00` ASCII, `$FF` binary |

There is no directory and no seek, so `LOAD"NAME"` and `SKIPF"NAME"` read
block after block and compare each start block's name with the one asked
for. That is why `k7::parse` returns blocks with their names rather than a
flat byte stream: a flat stream would leave nothing to compare against.

### The checksum, and where it came from

**MAME never checks it on a TO7.** Its loader is deliberately laxist — it
plays a shelf of hand-hacked dumps for a living — and the MO5 rule sitting
next to it in the same file is a *different* rule. So this one was read out
of the program that really does refuse a bad block: BASIC 1.0's block reader
at `$3AA7`, disassembled from `basic.m7`.

```
3ABE: BSR  $3AEE      ; read a byte
3AC0: CMPA #$3C       ; the second marker byte
3AC4: BSR  $3AEE      ; the type
3AC9: BSR  $3AEE      ; the size
3ACE: TFR  A,B        ; B counts the data bytes
3AD0: ADDA $62A9      ; the running sum starts at type + size
3AD8: BSR  $3AEE      ; each data byte
3ADC: ADDA ,S         ; added to the sum
3AE3: BSR  $3AEE      ; the checksum byte
3AE5: SUBA ,S         ; must equal the sum
3AE7: BNE  $3B1A      ; or it is an I/O error
```

**The checksum is the low byte of `type + size + every data byte`**, compared
for equality — not a sum to zero, which is the MO5's rule and the tempting
one to carry over.

### Five fillers, not four

The same routine, a little earlier:

```
3AAB: LDB  #$05       ; five
3AAD: BSR  $3AEE      ; read a byte
3AAF: COMA
3AB0: BNE  $3AAB      ; not $FF? start counting again
3AB2: DECB
3AB3: BNE  $3AAD      ; five consecutive $FF bytes, or nothing happens
```

**A block needs at least five `$FF` bytes of filler in front of it.** A tape
with four never synchronises and the machine waits in the ROM's byte reader
for ever, staring at a block it will not look at. That was found here by
watching it happen, and it is why the synthetic tapes in the tests use ten.

### Where this is stricter than MAME, and where it is not

MAME accepts nearly anything: a byte with five bits set counts as filler, a
malformed block ends the block loop and the rest of the file is dumped to
tape raw, and the checksum is never looked at. That suits an emulator whose
job is to play what people have. It does not suit a parser whose job is to
say whether a file is what it claims to be:

* filler is `$FF` and nothing else;
* a block that does not parse is an error naming its offset and its reason;
* the checksum is checked.

And tolerant where dumps really are careless: bytes past the last end block
are counted, not interpreted. An image is the end of a tape, and a tape has
whatever was on it before.

## What was measured, and against what

**The block parser** stands on its own: synthetic files with a known payload,
and a bad checksum, a truncated block, a bad marker, an unknown type and a
missing end block each refused with a message rather than half-accepted.

**The signal** was round-tripped with no machine and no ROM at all: all 256
byte values recorded, then read back through a reader that knows nothing but
the pin's level — including one that joins mid-synchronisation, as a motor
started late does.

**The mechanism was compared against MAME.** `cargo run -p to7-tools --
probe-script --probe cassette-bits` writes a synthetic `.k7` and a debugger
script; the runner it names plays that tape in MAME with `-cass`. A 6809
program starts the motor, waits out the synchronisation run and samples the
pin 256 times, eight to a bit — on both machines, from the first edge, so
that both runs are in phase with the *tape* rather than with each other's
clocks.

**All 256 samples agree with MAME away from a transition.** Twelve differ,
every one within two samples — a quarter of a bit — of where MAME puts an
edge. The wide runs agree outright: 89 samples high, 8 low, 89 high, on both
machines. That is the framing of an `$FF` filler byte followed by a block's
`$01`, read twice by two independent demodulators.

The comparison is per sample rather than per byte, and its guard is drawn
around **MAME's** transitions only — never around ours, because one of our
samples flipped in the middle of a run makes two edges of its own, and a
guard that counted them would excuse the very thing it is looking for.

**And BASIC reads it.** `crates/to7-tools/tests/cassette_load.rs` boots with
the BASIC cartridge, inserts a synthetic tape, types `LOAD` on the keyboard
and waits: the monitor's routine demodulates the signal, BASIC's block reader
finds the marker, accepts the checksum, and every byte of the payload arrives
in its buffer at `$62B2`. The loader finishes and gives the prompt back.

![LOAD reading a tape we built](to770-cassette-load.png)

## Two things the milestone's own wording got wrong

**It is `LOAD`, not `CLOAD`.** `CLOAD` is what Microsoft BASIC calls it
elsewhere; BASIC 1.0 on a TO7/70 does not have the word at all. Its keyword
table holds `LOAD`, `SAVE`, `SKIPF` and `MOTOR`, and `CLOAD` at the prompt is
a syntax error. There is a test that searches the cartridge for both.

**The MC6846's timer is not what *reads* the tape.** The milestone said it
was. The monitor's byte reader at `$F15C` counts iterations of a delay loop
between transitions of the pin — `INCB` while the level holds, and a
`DECB`/`BNE` pause before each sample — and never looks at the counter.

The timer is not idle, though, which is probably where the claim came from.
The same BIOS call at `$F07C` programs it when the cassette is opened: it
saves `$E7C5` and `$E7C6`, writes `$004E` into the counter and `$92` into the
control register, and the *write* path at `$F116` then waits on the timer's
flag in the status register for every bit it sends. So the timer measures the
tape being **written**, and a delay loop measures it being read. Writing is a
later milestone; the setup is already there to be checked against when it
arrives.

## What is not built

* **Writing.** No `CSAVE`/`SAVE` to tape: the MC6846's `CTO` pin computes the
  cassette output correctly and still nothing reads it.
* **`.wav`.** MAME can play raw audio of a real tape; this takes decoded
  `.k7` only.
* **The buzzer.** `CP2` on the MC6846 goes to a 1-bit speaker sharing this
  wiring. It is not cassette and it is not built.

And one thing that will never be built: a "fast load" that injects decoded
bytes into the ROM's variables and skips the demodulation. That is not this
machine's behaviour, and the routine running for real is the whole point.

## Files

| file | what |
|---|---|
| `crates/to7-core/src/cassette.rs` | the tape, the encoding, the demodulator, the motor |
| `crates/to7-core/src/machine.rs` | the wiring: `CA2`, the port's bit 7, the tick |
| `crates/to7-core/src/pia.rs` | `ca2_line`, and the datasheet's second meaning for two control bits |
| `crates/to7-core/tests/cassette.rs` | the wiring, driven through the register addresses |
| `crates/to7-files/src/k7.rs` | the file format, its errors, and the tape it builds |
| `crates/to7-tools/probes/cassette-bits.asm` | the probe MAME runs too |
| `crates/to7-tools/tests/cassette_load.rs` | BASIC reading a tape we built |
| `crates/to7-desktop/src/main.rs` | `--cassette`, which reads the file and hands it over |
