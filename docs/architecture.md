# Architecture

This document describes how the workspace is split and the decisions that shape
the code. The [README](../README.md#architecture) has the short version; how
each part was checked is in [verification.md](verification.md).

## Contents

1. [Layout](#layout)
2. [The machine and its clock](#the-machine-and-its-clock)
3. [The frontend](#the-frontend)
4. [Files](#files)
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

How the machine advances with the CPU, and how the picture and the sound are
rendered, is in [to7-core.md](to7-core.md): [the clock](to7-core.md#the-clock),
[video](to7-core.md#video-and-the-beam) and [sound](to7-core.md#sound).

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

## Files

The file readers and writers — romset, cartridge, `.k7`, BASIC programs,
screenshots, save states — and the decisions behind them are in
[to7-files.md](to7-files.md).

## Decisions in the CPU

The CPU's design notes, its approximations and its open questions are in
[m6809.md](m6809.md).

## The assembler

The assembler's purpose, syntax rules and design decisions are in
[asm6809.md](asm6809.md).

## Undocumented behaviour

How the CPU treats behaviour the datasheet leaves undefined, and the aliases it
runs, is in [m6809.md](m6809.md#undocumented-behaviour).
