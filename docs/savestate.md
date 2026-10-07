# Save states

A technical reference for the save state file this emulator writes: what it
holds, its layout byte for byte, what makes one be refused, how its version
moves, and where the frontend keeps them.

## Overview

A save state is an exact snapshot of a running machine — the CPU, all of RAM,
every chip, the input devices and the cassette — written so that loading it
and carrying on is indistinguishable from never having stopped. The ROMs and
the cartridge image are **not** in it: they are named by fingerprint, and a
save state only loads into a machine built from the same ones.

```
 to7-core::snapshot          to7-files::savestate            to7-desktop::states
┌────────────────────┐      ┌───────────────────────┐      ┌─────────────────────────┐
│ Snapshot:          │      │ header: magic,        │      │ slots 1-9, named after  │
│  CPU, RAM, chips,  │ ───▶ │  version, length,     │ ───▶ │  the configuration, in  │
│  keys, pen, tape,  │      │  checksum             │      │  the user's data        │
│  ROM fingerprints  │      │ payload: postcard     │      │  directory              │
└────────────────────┘      └───────────────────────┘      └─────────────────────────┘
   what is saved               what the bytes are             where the file goes
   (serde derives, no format)  (the only format crate)        (the only path logic)
```

`to7-core` decides what a snapshot holds and derives `Serialize` on it; it
takes no serialization format. `to7-files` decides what the bytes look like.
`to7-desktop` decides which file is which slot and where it lives. None of the
three knows the others' subject — the same division as the cassette, where the
machine has never heard of a `.k7` block.

## What a save state holds

| part | what | notes |
|---|---|---|
| CPU | every register, `CC`, the cycle counter, `Running`/`Waiting`/`Synced`, and the three `NMI` fields | the `NMI` line, latch and RESET inhibit are private to `m6809` and included all the same |
| RAM | all 128 KB: both video pages, base RAM, the six banks | as MAME lays it out |
| MC6846 | every register, the timer's countdown, its single-shot, `CTO` and the acknowledgement flag | |
| system and game PIAs | both halves of each: `DDR`, output, control, both flags, the last `C1`/`C2` levels | |
| frame clock | the cycle within the frame and the `CA1` level | |
| keyboard | the eight matrix rows | a key held when the state was saved is held when it loads |
| light pen | where it is aimed, contact, armed, the last pulse step, the frame's schedule | |
| latches | the cartridge bank latch and the RAM bank | |
| cassette | the tape's bits, the head position, the motor, a recording in progress | a state saved mid-`LOAD` resumes mid-`LOAD`, and mid-`SAVE` mid-`SAVE` |
| fingerprint | hashes of the monitor ROM, the MC6846 ROM and the cartridge, if any | see [Identity](#identity) |
| tape label | the name the frontend was showing for the tape, if any | frontend information, outside the snapshot |

**Not in it**, deliberately:

- **The ROMs and the cartridge image.** They are not redistributable and they
  arrive as bytes at construction; a save state must not become a second place
  they are copied.
- **Which video page the CPU's window shows.** It is not independent state: it
  is bit 0 of the MC6846's port, and it is recomputed from the port on load, so
  a file cannot hold a page and a port that disagree.
- **Anything cached.** There is none to leave out: the picture is computed from
  video RAM on demand and the beam is two plain fields.

## File layout

All multi-byte header fields are **little-endian**. The extension is `.sav`.

| offset | size | field | value |
|---|---|---|---|
| 0 | 8 | magic | `TO770SAV` — `54 4F 37 37 30 53 41 56` |
| 8 | 2 | version | `3` — `03 00` |
| 10 | 8 | payload length | bytes after the header |
| 18 | 8 | checksum | 64-bit FNV-1a of the payload |
| 26 | *length* | payload | see [Payload](#payload) |

The file ends exactly where the payload does.

The first 48 bytes of a real one — BASIC 1.0 in the slot, saved part-way
through `LOAD"ESSAI"`, 132 397 bytes in all:

```
00000000  54 4f 37 37 30 53 41 56  03 00 13 05 02 00 00 00  |TO770SAV........|
00000010  00 00 9b 19 31 a9 01 03  87 0c 01 09 45 53 53 41  |....1.......ESSA|
00000020  49 2e 42 41 53 f1 e1 a6  a9 82 96 c8 bc ce 01 f1  |I.BAS...........|
```

| bytes | what |
|---|---|
| `54 4f … 56` | the magic |
| `03 00` | version 3 |
| `13 05 02 00 00 00 00 00` | the payload is `0x20513` = 132 371 bytes, which is the file less its 26-byte header |
| `9b 19 … 87 0c` | the payload's checksum |
| `01 09 45 … 53` | the tape label: present, 9 bytes, `ESSAI.BAS` |
| `f1 e1 … ce 01` | the snapshot begins: the monitor ROM's fingerprint, a `u64` taking ten varint bytes |

**The checksum** is FNV-1a over the payload bytes: offset basis
`0xCBF29CE484222325`, prime `0x100000001B3`, each byte XORed in and then
multiplied, wrapping. It is the same function the ROM fingerprints use. It is
there because the payload encoding is not self-describing: a flipped byte of
RAM decodes perfectly well — as a different machine.

## Refusals

A file is checked in the order its header is laid out, and gets the first
refusal it earns. Nothing a file contains can make the reader panic.

| check | refusal | what it means |
|---|---|---|
| the file is empty, or does not start with the magic | `NotASaveState` | some other file — a `.k7`, a PNG, another program's `.sav` |
| it ends inside the magic or the version | `Truncated` | |
| the version is above `3` | `FutureVersion` | written by a newer rusto770; nothing after the version is read, so a future layout is recognised as one |
| the version is not `3` | `UnknownVersion` | a format this version never had or no longer reads |
| it ends inside the header, or the payload is shorter than its length | `Truncated` | |
| the payload is longer than its length | `TrailingBytes` | |
| the checksum does not match | `Corrupted` | damaged after it was written |
| the payload does not decode, or leaves bytes over | `Malformed` | written wrongly; the checksum matched |

A file that passes all of these is then handed to `System::restore`, which
refuses it again if it does not fit the machine — see [Identity](#identity)
and [Consistency](#consistency). A load that fails at any point leaves the
running machine untouched.

## Payload

The payload is encoded with [postcard](https://postcard.jamesmunns.com/wire-format)
1.x. Its wire format is not self-describing: fields are written in declaration
order with no names, no tags and no lengths except where a type has a variable
length. The primitives this file uses:

| type | encoding |
|---|---|
| `u8` | one byte |
| `u16`, `u32`, `u64` | unsigned LEB128 varint: seven bits a byte, low bits first, high bit set on every byte but the last |
| `bool` | one byte, `00` or `01` |
| `Option<T>` | `00` for none; `01` then `T` |
| `Vec<u8>`, `String` | varint length, then the bytes (UTF-8 for a string) |
| `[u8; N]` | `N` bytes, no length |
| unit enum | the variant's index, as a varint |
| struct, tuple | its fields in order, nothing between them |

### Top level

| field | type |
|---|---|
| tape label | `Option<String>` |
| snapshot | `Snapshot` |

### `Snapshot`

| field | type | notes |
|---|---|---|
| fingerprint | `Fingerprint` | |
| cpu | `Cpu` | |
| ram | `Vec<u8>` | always `0x20000` bytes; its length is `80 80 08` |
| mc6846 | `Mc6846` | |
| timing | `Timing` | |
| sys_pia | `Pia` | the system PIA: keyboard, cassette motor, RAM bank, `FIRQ` |
| keyboard | `Keyboard` | |
| light_pen | `LightPen` | |
| game_pia | `Pia` | the game PIA: joysticks, sound, `IRQ` |
| cart_bank | `u8` | as latched, unreduced |
| ram_bank | `u8` | `0` to `5` |
| cassette | `Option<Cassette>` | none for an empty reader |

RAM is laid out as MAME's 128 KB device: video RAM at `$00000` (the *forme*
page, then the *couleur* page), base RAM at `$04000`, and the six 16 KB banks
from `$08000`.

### `Fingerprint`

| field | type |
|---|---|
| monitor | `u64` — FNV-1a of the 4 KB monitor ROM |
| mc6846_rom | `u64` — FNV-1a of the 2 KB MC6846 ROM |
| cartridge | `Option<u64>` — none for an empty slot |

The cartridge hash is taken over the bank count, as a little-endian `u64`,
followed by the whole 64 KB region the machine sees — the image padded with
`$39` — rather than over the file. Two images differing only in trailing
filler are the same cartridge to the CPU.

### `Cpu`

| field | type |
|---|---|
| a, b | `u8`, `u8` |
| x, y, u, s, pc | `u16` each |
| dp | `u8` |
| cc | `u8` — `EFHINZVC`, bit 7 first |
| cycles | `u64` — since power-on |
| state | enum: `0` running, `1` waiting (`CWAI`), `2` synced (`SYNC`) |
| nmi_line | `bool` — the `NMI` level last sampled |
| nmi_latched | `bool` — an edge seen and not yet serviced |
| nmi_armed | `bool` — whether `LDS` has lifted RESET's inhibit |

### `Mc6846`

| field | type |
|---|---|
| csr | `u8` — status; bit 7 is derived and not stored |
| pcr | `u8` |
| ddr | `u8` |
| pdr | `u8` |
| tcr | `u8` |
| cp2 | `bool` — the level `CP2` drives, the buzzer |
| latch | `u16` |
| preset | `u16` |
| time_msb | `u8` — a counter write's high byte, waiting for the low one |
| remaining | `u32` — clocks left in the interval |
| started | `bool` |
| one_shot | `Option<u32>` — clocks until `CTO` rises in single-shot mode |
| cto | `bool` |
| status_seen | `bool` — a status read has armed the flag's clearing |
| unimplemented_mode | `bool` |

### `Timing`

| field | type |
|---|---|
| cycle | `u32` — cycles since the frame's origin; below 19 968 |
| init | `bool` — the level on the system PIA's `CA1` |

### `Pia`

Two halves, port A then port B, each:

| field | type |
|---|---|
| ddr | `u8` |
| out | `u8` |
| ctl | `u8` — the control register without its two flags |
| irq1 | `bool` |
| irq2 | `bool` |
| c1 | `bool` — last level seen on `C1` |
| c2 | `bool` — last level seen on `C2` |

### `Keyboard`

`[u8; 8]`: one byte per matrix row, as the row drives port A — a key down is
its bit **clear**, so an idle row is `FF`.

### `LightPen`

| field | type |
|---|---|
| aim | `Option<Point>` — none when aimed off the picture |
| contact | `bool` |
| armed | `bool` — bit 0 of the last write to `$E7E4` |
| step | `u8` — the last of the frame's pulses to fire |
| scheduled | `Option<Point>` — where the pen was at the frame's start |

A `Point` is `x: u16` then `y: u16`, a pixel of the 320 x 200 picture.

### `Cassette`

| field | type |
|---|---|
| tape | `Tape` |
| position | `u64` — the head, in 1/63 000 000 s from the tape's start |
| motor | `bool` |
| record | `Option<Recorder>` — none unless a recording head is down |

A `Tape` is packed eight bits to a byte:

| field | type |
|---|---|
| bits | `u64` — how many bits the tape holds |
| bytes | `Vec<u8>` — bit *i* is bit *i* mod 8 of byte *i* / 8 |

The tape is the bit stream the head passes over — eleven bits for each byte of
the program, and the synchronisation runs between blocks — not the `.k7` it
was built from. See [The cassette](cassette.md) for what those bits are and
what the position's unit is.

A `Recorder` is a recording in progress, as `to7-core` decodes it off the
MC6846's `CTO` pin:

| field | type |
|---|---|
| cursor | `u64` — the bit the next decoded bit goes to |
| level | `bool` — what `CTO` was at the last look |
| held | `Option<u64>` — how long it has held that level |
| burst | `Option<Burst>` — `bit: bool`, then `units: u64` |

## Identity

The snapshot's fingerprint is compared with the ROMs and the cartridge the
machine is being rebuilt from, before anything is loaded. Each disagreement
has its own refusal: a different monitor ROM, a different MC6846 ROM, a
cartridge missing, a cartridge that was not there, or a different cartridge.
None of them is resumed on a best-effort basis.

## Consistency

A decoded snapshot is refused if it holds what no machine could:

- a light pen `Point` outside the picture;
- a frame clock cycle at or past the frame's 19 968;
- a tape whose bit count does not match its bytes — too few bytes, or a whole
  byte unused;
- RAM that is not exactly 128 KB;
- a RAM bank past the sixth.

Only a damaged or hand-made file can get here: the checksum has already
matched, so these guard against a file written wrongly, and they keep a bad
file from reaching code that assumes these hold.

## Versioning

Because postcard is not self-describing, **any** change to any type in the
payload — a field added, removed, reordered or widened in `to7-core`, `m6809`
or here — silently changes what an existing file means. The layout is therefore
pinned by a test, `the_payload_layout_is_pinned_to_its_version` in
`crates/to7-files/src/savestate.rs`, which hashes the encoding of a known
snapshot.

When that test fails:

1. **bump `VERSION` first**, so that files in the old layout are refused as
   `UnknownVersion` rather than misread;
2. update this document's tables and the version in the header table;
3. only then update the hash in the test.

A second test, `the_documented_layout_reads_a_save_state_to_its_last_byte`,
walks a real save state field by field as this document describes it, so the
tables above cannot drift from the code either.

## Slots

The desktop frontend keeps nine slots per **configuration** — a set of ROMs
and a cartridge, or no cartridge.

```
<configuration>-<slot>.sav

basic-3fa2c91e-1.sav        BASIC 1.0 in the slot, slot 1
nocart-8d04b7a1-4.sav       no cartridge, slot 4
```

The configuration is the cartridge image's file name without its extension —
anything but ASCII letters, digits, `-` and `_` replaced by `_`, cut to 32
characters — or `nocart`, then `-` and eight lowercase hex digits: the low 32
bits of a hash of the three fingerprints. Only the running configuration's
slots are offered, so a slot is never shown for a machine it cannot load into.
The cassette is not part of the name: it goes in and out during a session and
travels inside the save state.

A slot is written to `<name>.sav.partial` and then renamed over `<name>.sav`,
so a failed write leaves the previous save in that slot intact.

### Where they are kept

In the user's data directory, as each platform defines it, or wherever
`--save-dir` says:

| platform | directory |
|---|---|
| Linux and the BSDs | `$XDG_DATA_HOME/rusto770/saves`, or `~/.local/share/rusto770/saves` when that is unset or not absolute |
| macOS | `~/Library/Application Support/rusto770/saves` |
| Windows | `%APPDATA%\rusto770\saves` — the roaming profile's known folder |

This is XDG's *data* directory rather than its *state* directory: a save state
is something a person made on purpose and would copy to another machine. If the
platform reports no data directory and no `--save-dir` is given, saving is
refused with a message; nothing is written to the working directory. The
directory is created by the first save.

## Sizes

| in the reader | file |
|---|---|
| nothing | 131 209 bytes |
| `essai.k7`, written by BASIC 1.0's own `SAVE` | 132 369 bytes |
| a 32 KB tape | 176 401 bytes |

Almost all of an empty-reader save state is RAM. A tape adds about 1.4 bytes
per byte of program: eleven bits a byte on the tape, packed eight to a byte in
the file.

## Code

| what | where |
|---|---|
| what a snapshot holds, identity and consistency checks | `crates/to7-core/src/snapshot.rs`, and `Machine::capture`/`apply` in `machine.rs` |
| the tape's packed encoding | `Packed` in `crates/to7-core/src/cassette.rs` |
| the file: header, refusals, slot names, writing | `crates/to7-files/src/savestate.rs` |
| the directory, occupied slots | `crates/to7-desktop/src/states.rs` |
| keys, menu, loading into the running window | `crates/to7-desktop/src/main.rs` |
