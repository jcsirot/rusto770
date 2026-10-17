# Architecture

This document describes how the workspace is split and the decisions that shape
the code. The [README](../README.md#architecture) has the short version; how
each part was checked is in [verification.md](verification.md).

## Contents

1. [Layout](#layout)
2. [The machine and its clock](#the-machine-and-its-clock)
3. [Sound](#sound)
4. [The frontend](#the-frontend)
5. [Decisions in the CPU](#decisions-in-the-cpu)
6. [The assembler](#the-assembler)
7. [Undocumented behaviour](#undocumented-behaviour)

## Layout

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

The `m6809` crate is `no_std` by design: the `std` feature only serves the test
utilities. That keeps the door open to WebAssembly.

## The machine and its clock

Three things in `to7-core` move with time: the beam, the 50 Hz signal it puts
on the system PIA's `CA1` — 19 968 cycles a frame, so 50.08 Hz — and the
MC6846's timer, which counts, reloads and raises `IRQ`. They advance by
catch-up at instruction boundaries, driven by a single `step` on a `System`
that owns the CPU as well as the machine, so that nothing can advance one
without the other.

`to7-core` turns the two video pages into a 320 x 200 frame of palette indices,
computed on demand; `to7-dev-tools` renders it to a PNG.

## Sound

**`to7-core` renders sound to samples at the rate it is asked for, and stops
there** — the counterpart of the frame of palette indices. The machine reads
its two sources at every instruction boundary, as it reads the cassette's
lines: the buzzer on the MC6846's `CP2` and the 6-bit DAC on the game PIA's
port B, mixed equally. Nothing hooks the writes; each pin says where it *is*,
every tick. A change is therefore heard from the end of the instruction that
made it, a few microseconds late by the same rule for every change.

Each sample is that level averaged over its window — a box filter — and time
is counted in a unit where both a cycle and a sample are whole, the cassette's
trick, so that however the cycles are handed over nothing drifts. The rate is
a parameter: the frontend's opinion, as the pixels are.

**A machine makes no sound until it is asked to.** `Machine::enable_sound`
starts the speaker, and nothing else does: the tools and the comparators run
for millions of cycles and never take a sample, and a speaker that was always
on would fill memory with them. A save state does not carry the speaker; a
restored machine is a new one, and the frontend asks again.

**The frontend paces on the host's clock, and a buffer meets the sound card's.**
The two clocks differ by tens of parts per million. The buffer builds a margin
of three frames before it plays, holds its last sample when it runs dry, and
cuts back to that margin past six frames, so that the drift costs one cut every
few tens of minutes rather than one per frame. Frames that `pace` drops are
frames the machine never ran: they leave a short silence and nothing else, so
dropping them rather than catching up still holds with sound. A one-pole
high-pass filter at 20 Hz stands in for the board's coupling capacitor and
keeps the buzzer's resting level off the speaker. See
`to7-desktop/src/audio.rs`.

## The frontend

`to7-desktop` is a window, a keyboard and the machine running at its own speed:
19 968 cycles, present, wait for the frame's own deadline. Nothing in it decides
anything about the machine — if timing or a peripheral needs fixing it goes in
`to7-core`, where the instruments can reach it — so what is left is small
enough to test: the best-fit integer scaling and its centring, the pacing
arithmetic, and the key table.

The confirmations it writes over the picture — a state saved or loaded, a
screenshot taken — are drawn into the **window's** buffer, after the frame has
been scaled into it, and never into the machine's `Frame`. A frame is what the
machine produced, palette indices out of video RAM, and a frame with a message
in it is one the machine never made. The screenshot reads the frame again from
the machine, so the message cannot end up in the PNG, including the one saying
the PNG was written. `to7-desktop`'s `osd.rs` is the drawing and its tests;
the font is a private module of its own, so that it can be replaced as one
file.

## Decisions in the CPU

The CPU's design notes, its approximations and its open questions are in
[m6809.md](m6809.md).

## The assembler

**The assembler is a test tool, and it lives outside the CPU.** A program
written as `&[0xD6, 0x01, 0xDB, 0x03, ...]` and a comment saying what it means
are two independent claims with nothing confronting them, so `asm6809` exists
to let a CPU test be read:

```text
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
trap on. And it never guesses a size from a symbol — the widest form is the
default and `<` is the only thing that narrows it — which makes assembly a
single deterministic pass over sizes, with no convergence loop for a test to
depend on.

## Undocumented behaviour

How the CPU treats behaviour the datasheet leaves undefined, and the aliases it
runs, is in [m6809.md](m6809.md#undocumented-behaviour).
