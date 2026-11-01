# rusto770

A Thomson TO7/70 emulator written in Rust.

rusto770 emulates the TO7/70: its Motorola 6809 CPU, memory map, cartridge
slot, video, keyboard, light pen and cassette, behind a desktop frontend. The
goal is a machine whose behaviour is established by evidence rather than
assumed: instruction results harvested from MAME, boot traces compared
instruction by instruction, video RAM compared byte for byte, and the
machine's own ROMs used as a check. Each claim in this repository says which
kind of evidence backs it.

![BASIC 1.0 answering PRINT 2+3 on rusto770](docs/to770-basic-print.png)

## Contents

- [Status](#status)
- [Verification](#verification)
- [Features](#features)
- [Quick start](#quick-start)
- [Building a release](#building-a-release)
- [Architecture](#architecture)
- [Testing](#testing)
- [Documentation](#documentation)
- [References](#references)
- [License](#license)

## Status

| Component | Status | Verification |
|---|---|---|
| 6809 instruction set | ✅ 268 opcodes across three pages, plus eleven exact aliases | MAME-harvested corpus for 262 opcodes; the six interrupt instructions by unit tests; the aliases against their documented twins |
| Indexed addressing modes | ✅ decoded, evaluated, tested | unit tests; twenty forms in the MAME-harvested corpus |
| Interrupts | ✅ `SWI`/`RTI`, `NMI`/`FIRQ`/`IRQ`, `CWAI`/`SYNC` wake-up | unit tests; outside the corpus |
| Disassembler | ⬜ | — |
| TO7/70 memory map | ✅ cartridge window, RAM banks, the two video pages | boot trace vs MAME |
| Cartridge slot | ✅ `.m7` images, 1 to 4 banks, both bank selects | boot trace and video RAM vs MAME, with BASIC 1.0 |
| MC6846 | ✅ the parallel port, the timer and `CP2`; four comparison modes unimplemented, as in MAME | no direct comparison |
| System and game PIAs | ✅ MC6821, both instances, `FIRQ`/`IRQ` wired | system PIA: probes vs MAME |
| Peripheral clock | ✅ instruction-level catch-up, one `step` on `System` | beam registers vs MAME |
| Video | ✅ 320 x 200 frame, 19 968 cycles a frame, gate array at `$E7E4-$E7E7` | video RAM and beam vs MAME |
| Keyboard | ✅ the 8 x 8 matrix | four keys measured vs MAME, the rest transcribed from MAME |
| Light pen | ✅ four pulses a frame on `CB1` → `FIRQ`, the counter, the button | transcribed from MAME, **not compared against it**; self-consistency; the ROMs agree |
| Cassette | ✅ `.k7` in and out, through the ROM's own routines | probe vs MAME; `SAVE` → `LOAD` round trip |
| Cassette tools | ✅ `wav-to-k7`, `k7-to-bas`, `bas-to-k7`, `img-to-k7` | `k7-to-bas` and `bas-to-k7` byte for byte against recorded programs; tokeniser against BASIC's own routine |
| Save states | ✅ the whole machine | a resumed machine steps identically |
| Desktop frontend | ✅ `to7-desktop` | — |
| Sound | ✅ the buzzer on `CP2` and the game PIA's 6-bit DAC, mixed and resampled at the host's rate | wiring transcribed from MAME, **not compared against it**; self-consistency; by ear |
| Extension I/O | ⬜ | — |

The extension I/O is absent, deliberately.

## Verification

The emulator is checked against independent sources, and the level of each
check is stated rather than implied. A comparison with MAME, a transcription
from MAME's source and a self-consistency check are different claims, and they
are kept apart.

| Area | Evidence | Level |
|---|---|---|
| 6809 CPU | 8512 cases over 262 opcodes, harvested from MAME and replayed on every run; only the six interrupt instructions are out | harvested from MAME |
| Boot, empty slot | no divergence from reset through cycle 1 536 009 | compared with MAME, instruction by instruction |
| Boot, BASIC 1.0 | 311 963 instructions, then a window to cycle 2 201 007, no divergence | compared with MAME, instruction by instruction |
| Video RAM | 16 384 of 16 384 bytes, both pages, at cycle 2 048 011 and ten others out to 8 192 010; again with BASIC 1.0 at 2 048 009 | compared with MAME, byte for byte |
| Beam | MAME's four gate-array registers agree at three points, in both configurations | compared with MAME, byte for byte |
| `INIT` and `FIRQ` | 36 of 36 bytes; twelve `FIRQ`s whose beam low halves are five cycles behind | probe; **declared divergence** |
| Keyboard | four keys, 32 of 32 bytes each; the other 53 marked `Transcribed` | probe; transcribed from MAME |
| BASIC start | 16 384 of 16 384 bytes, 848 004 cycles past BASIC's cold start | compared with MAME, anchored |
| Light pen | no comparison with MAME exists; 256 000 aim-and-step combinations invert; the monitor's calibration writes 17 at `$60D2` | self-consistency; Thomson ROMs |
| Cassette in | 256 of 256 samples agree with MAME away from a transition; BASIC's `LOAD` reads a synthetic tape | probe; Thomson ROMs |
| Cassette out | a program BASIC saved loads back into a second machine, byte for byte | round trip |
| Sound | the two sources and their mix transcribed from MAME; no sample gained or lost over ten seconds at four rates; a buzzer loop plays the pitch its cycles count out; `BEEP`, `PLAY` and the key click listened to | transcribed from MAME; self-consistency; by ear |

![the TO7/70 startup screen, rendered from video RAM matching MAME's](docs/to770-boot-screen.png)

The boot trace comparator is the progress meter: `to7-dev-tools` runs the
machine against a MAME trace of the monitor booting and reports how many
instructions match. Captures are windows chained by save states, and a
comparison whose capture came from the other configuration is refused rather
than scored.

The full evidence, including what was **not** compared, is in
[docs/verification.md](docs/verification.md).

## Features

### CPU (`m6809`)

- The complete documented MC6809 instruction set, on all three opcode pages
- All addressing modes, with indexed decoding kept pure
- `NMI`, `FIRQ` and `IRQ`, with `CWAI` and `SYNC`
- Cycle counting on every instruction
- Undocumented opcodes trap, except for exact aliases
- `no_std`, with no dependencies by default

### Machine (`to7-core`)

- Memory map, base and banked RAM, two video pages
- Memo7 cartridge slot, 1 to 4 banks
- MC6846 (parallel port and timer) and two MC6821 PIAs
- Video: frame of palette indices, beam, 50 Hz frame signal
- 8 x 8 keyboard matrix
- Light pen through the gate array
- Cassette: reading through the ROM's demodulation routine, writing through
  its timer-driven writer
- Sound: the buzzer and the 6-bit DAC, mixed and averaged into samples at
  whatever rate the host asks for
- Save states

### Frontend (`to7-desktop`)

- A window at the machine's own speed, with integer scaling
- Symbolic keyboard mapping
- The mouse as the light pen
- Reset, fullscreen, screenshots
- A cassette given at start-up or swapped from a native `Cassette` menu, with
  the motor shown on the cursor and the tape's progress in the title
- A blank tape, an eject, a recording head, a rewind and a `.k7` written out,
  all five on keys because Linux has no menu
- Nine save state slots, on the keyboard and in a `Machine` menu
- Menus on macOS and Windows only: `muda` needs a GTK window on Linux
- Sound through `cpal`, off and on with `Cmd`+`U`, the `Machine` menu or
  `--mute`

### Tools (`to7-tools`)

- `wav-to-k7`: an audio recording into a `.k7`
- `k7-to-bas`: tokenised BASIC programs into `.bas` text
- `bas-to-k7`: `.bas` text into a `.k7`, as `SAVE` writes it
- `img-to-k7`: a PNG, JPEG or WebP picture into a `.k7` that draws it

## Quick start

**The ROMs are built in.** The monitor and the MC6846's internal ROM are
committed under `crates/to7-desktop/bundled/`, and are **not** this project's
work or under its licence: see that directory's
[README](crates/to7-desktop/bundled/README.md). A MAME `to770` romset zip can
still be given with `--romset` and then wins. A BASIC 1.0 cartridge image
(`.m7`) is optional and is not included.

The Rust toolchain is pinned by `rust-toolchain.toml`. Then:

```sh
cargo run --release -p to7-desktop -- --cartridge roms/basic.m7
```

Use `--release`: a debug build is too slow to keep a frame and the window
stays empty long enough to look broken. On Linux, the sound needs ALSA's
development files to build — `libasound2-dev` on Debian and Ubuntu. Without a cartridge the machine boots
to the monitor. A cassette goes in with `--cassette <IMAGE>`.

On macOS and Windows there is a menu bar; on Linux there is not. There, a
cassette goes in only at start-up with `--cassette`, and the blank tape,
eject, recording head, rewind, `.k7` export and save states are on keys. Keys, options, save state
locations and the light pen are documented in
[crates/to7-desktop/README.md](crates/to7-desktop/README.md).

## Building a release

```sh
docker buildx build --output type=local,dest=dist .
./scripts/dist-macos.sh
```

The first command needs only Docker with buildx and produces Linux x86_64,
Linux aarch64 and Windows x86_64. The second runs on macOS with Xcode's
command line tools and produces macOS x86_64 and aarch64. Two programs are
shipped: the emulator, `rusto770` — on macOS also as a `rusto770.app` bundle
that carries its icon — and the converters, `to7-tools`. The emulator
embeds the monitor and the MC6846's ROM, from `bundled/`.

`.github/workflows/release.yml` runs the same two steps and publishes archives
on a `v*` tag; `installers.yml` builds the Windows and macOS installers when
started by hand; `pr.yml` and `main.yml` run formatting, Clippy (also for
Windows), the tests and the `no_std` check.

Details, including why macOS is built outside the container, are in
[docs/build.md](docs/build.md).

## Architecture

```text
crates/
  m6809/         the CPU alone, knows nothing about the TO7/70
  asm6809/       a small 6809 assembler, so tests can be read
  to7-core/      the machine around the CPU: memory map and peripherals
  to7-desktop/   the window, the event pump and the machine at its own speed
  to7-files/     romsets, cartridge and cassette images in, screenshots out
  to7-tools/     the converters: `.wav`, `.k7`, `.bas` and pictures
  to7-dev-tools/ the corpus pipeline, the boot trace comparator and the probes
corpus/          the harvested cases, one file per mnemonic
scripts/         the macOS half of a release build, run where the SDK is
```

Key decisions:

- **`Bus` is the CPU's only interface.** `m6809` is generic over it, so the
  indirection costs nothing. `Bus::read` takes `&mut self` because reading a
  PIA register acknowledges an interrupt.
- **`m6809` is `no_std`**, with the `std` feature serving only test utilities.
- **Indexed decoding is pure**: `indexed::decode` produces an `Indexed`, and
  `Cpu::eval_indexed` applies side effects.
- **The ALU is pure**, so it can be tested against an independent reference.
- **Everything counts cycles**, because sound is a 1-bit DAC toggled by the CPU.
- **One `step` on `System`** drives both the CPU and the peripherals, by
  catch-up at instruction boundaries.
- **The frontend holds no machine behaviour**; timing and peripherals live in
  `to7-core`.
- **Undocumented behaviour traps** rather than being approximated, except for
  exact aliases.

The reasoning behind each is in [docs/architecture.md](docs/architecture.md).

## Testing

There is no `SingleStepTests`-style JSON test suite for the 6809, nor any
equivalent to ZEXALL. This project's test suite is built by hand, from the
datasheet.

- **Independent references, swept exhaustively.** ALU flags are re-derived from
  their definitions over all 131072 input combinations; every signed and
  unsigned branch is checked over all 65536 operand pairs against Rust's own
  `i8` and `u8` ordering.
- **Accesses, not only values.** `TracingBus` records every read and write, so
  `CLR` reading before it writes is asserted.
- **Stacking order from raw bytes**, because a `PSHS`/`PULS` round trip cannot
  catch a symmetric bug.
- **Aliases against their twins**, over every operand byte and condition code
  (`crates/m6809/tests/aliases.rs`).
- **Tests written in assembly** with `asm6809`, whose opcode lookup is the
  dispatcher's own table.

> The corpus is harvested, not predicted.

The generator picks machine states and instructions, MAME records the result,
and `m6809` replays those observations; the generator never computes an
expected CPU result itself. See [docs/corpus-from-mame.md](docs/corpus-from-mame.md).

## Documentation

- [Architecture](docs/architecture.md) — crate layout and design decisions
- [Verification](docs/verification.md) — the evidence behind each component
- [MAME corpus](docs/corpus-from-mame.md) — how the CPU corpus was built and what it found
- [Cassette](docs/cassette.md) — signal encoding, the input pin, the motor line, the `.k7` format and checksum, and the ROM routines that read a tape
- [Save states](docs/savestate.md) — what a save state holds, the file layout byte for byte, refusals, versioning and slots
- [Building a release](docs/build.md) — Docker, macOS and CI
- [`to7-desktop`](crates/to7-desktop/README.md) — running the frontend
- [`to7-tools`](crates/to7-tools/README.md) — the converters
- [`to7-dev-tools`](crates/to7-dev-tools/README.md) — the corpus, the comparator and the probes

## References

### Primary source

- Motorola MC6809 / MC6809E datasheet — the documented semantics.

### Hardware measurements

- [Undocumented 6809 behaviours](https://github.com/hoglet67/6809Decoder/wiki/Undocumented-6809-Behaviours)
  (David Banks) — what the silicon actually does. Established by logic-analyzer
  capture.

### Secondary documentation

- [Motorola 6809 and Hitachi 6309 Programmer's Reference](https://colorcomputerarchive.com/repo/Documents/Books/Motorola%206809%20and%20Hitachi%206309%20Programming%20Reference%20(Darren%20Atkinson).pdf)
  (Darren Atkinson) — per-instruction prose and cycle counts, clearer than the
  datasheet on `CWAI` and `SYNC`. Secondary to the datasheet where they differ.
- [6809.uk](https://6809.uk/) — online assembler and single-stepper, handy for
  building test cases. To be cross-checked against the datasheet: it documents
  neither cycles nor undefined opcodes.

### Emulators

- [MAME](https://www.mamedev.org/) ([source](https://github.com/mamedev/mame))
  — the oracle. Its MC6809E produces the [harvested corpus](docs/corpus-from-mame.md),
  and its TO7/70 driver is what the boot traces, video RAM and probes are
  compared against. Where a behaviour is transcribed from its source rather
  than compared, [verification.md](docs/verification.md) says so.
- [DCMOTO](http://dcmoto.free.fr/) — the reference emulator for Thomson
  computers. Cited as such; this project does not use it.
- [raybellis/usim](https://github.com/raybellis/usim) — a 6809 core in C++ under
  MPL-2.0, a candidate oracle for differential testing.

## License

Apache License 2.0. The full text is in [LICENSE](LICENSE).

Copyright 2026 Jean-Christophe Sirot.

It applies to every crate in the workspace, the emulator and the two reusable
pieces alike — `m6809`, a 6809 with no dependencies and no `std`, and
`asm6809`, its assembler. Permissive rather than copyleft for those two above
all: a CPU core is a brick somebody builds with, and a licence that decides
what the rest of their program has to be is a brick most people put back down.

**No Thomson ROM is covered by any of this.** The two ROMs under
[`crates/to7-desktop/bundled/`](crates/to7-desktop/bundled/README.md) are not
the author's work and are redistributed without any licence, on tolerance; that
directory's README says so. The `.k7` and `.m7` images are not in the
repository; see [`crates/to7-desktop/README.md`](crates/to7-desktop/README.md)
for where they are expected.

MAME is used as an oracle and no line of it is in this tree. What
the corpus holds is register states before and after an instruction — facts
about an MC6809E, harvested by a sampler that is this project's own, which is
the reason `rand` was refused.
