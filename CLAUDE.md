# CLAUDE.md

Guidance for agents working in this repository. Read `README.md` for what the
project is; this file is about how to work in it.

## Language

**Everything committed to this repo is written in English** — code, comments,
doc comments, commit messages, Markdown, and **test function names**. No
exceptions, including in `tests/` directories, which are easy to miss when
sweeping the tree.

The user converses in French. That does not change what goes in the files.

## Commands

```sh
cargo test --all                              # 964 tests today, all must pass
cargo clippy --all-targets --all-features     # must be warning-free
cargo fmt --all                               # must be clean
cargo check -p m6809 --no-default-features    # no_std must keep building
cargo doc --no-deps                           # must be warning-free too
```

Run all five before declaring a change done. Two of them are the ones people
forget.

`cargo check -p m6809 --no-default-features`: `m6809` is `no_std` and it stays
that way.

`cargo doc --no-deps`: **the other four do not check doc comments**, and this
codebase puts its reasoning in them. It catches what nothing else does — an
intra-doc link left dangling by a refactor that moved the item it named, and a
link into a private item, which resolves for a maintainer reading the source
and not for anyone reading the docs. Both happened; both were invisible to the
other four.

Two things about it are worth knowing before it wastes an afternoon.
**rustdoc's freshness tracking is weaker than rustc's**, so it will happily
reuse a stale `.rmeta` for a path dependency and report errors against an API
that no longer exists — an unresolved import of an item that is plainly
exported, or a struct field on what it insists is a `u8`. If `cargo doc`
disagrees with `cargo check` about what a crate contains, believe `cargo check`
and run `cargo clean -p <the dependency>` first. And a warning can hide behind
an up-to-date crate, so a run that looks clean after an edit may only be a run
that did nothing: clean the crate before trusting a clean sheet.

## Invariants — do not break these without discussing it first

**`to7-core` takes its ROMs as bytes and opens no files.** A machine that
could only be built from a path could not be tested at all. The tool reads the
romset zip, or `to7-desktop` hands over the ones it embeds, and either way the
bytes are all `to7-core` sees.

**The two ROMs `to7-desktop` embeds are committed, and they are not ours.**
`crates/to7-desktop/bundled/` holds the monitor and the MC6846's internal ROM,
which belong to their original rights holders and are redistributed on the
tolerance every emulator of this machine relies on, not under any licence. The
directory's `README.md` says so and must keep saying so; the project's
Apache-2.0 does not cover those files, and nothing should suggest it does. That
is a decision taken knowingly by the author. **Do not widen it without asking**:
the BASIC cartridge, a cassette image or any other Thomson software does not go
in the repository on the strength of it, and `roms/` stays gitignored.

**`m6809` knows nothing about the TO7/70.** No machine-specific address, no
peripheral, no `to7` import. It talks to the world only through `Bus`.

**`Bus::read` takes `&mut self`.** Reading a PIA register acknowledges an
interrupt; reads have side effects. Do not "simplify" this to `&self`.

**`m6809` is `no_std`.** No `std`, no `alloc` outside the `std` feature gate.
`FlatBus` is the only `std`-gated item and it is a test utility.

**`unsafe` is forbidden** at the workspace level. There is no reason for a
6809 emulator to need it.

**One call is the exception, and it is not the emulator's.** On Windows,
attaching the menu bar to a window is `muda::Menu::init_for_hwnd`, which is
`unsafe` in every version of `muda` — a window handle is a number it cannot
check. So `to7-desktop` carries its own copy of the workspace lints with
`unsafe_code` at `deny` rather than `forbid`, its library still says
`#![forbid(unsafe_code)]`, and `main.rs` makes that one call inside an
`#[allow(unsafe_code)]` with a `SAFETY` comment. Every other crate is
untouched. A second `unsafe` anywhere is a discussion, not a precedent.

That discussion has happened once. The Windows release build is a GUI program
(`windows_subsystem = "windows"` in `to7-desktop`'s `main.rs`), so it has no
console, and `attach_parent_console` calls `AttachConsole` to get back the
terminal it was started from, which `--version` and `--help` need. It is the
second `unsafe` call, the author accepted it knowingly, and it is `#[cfg]`'d to
the Windows release build alone. It is still not a precedent for a third.

**`to7-core` takes its cartridge as bytes too.** A `.m7` image is a raw dump
and the crate opens no file to get one: `Cartridge::load` takes a slice, and
the tool reads the file. Same rule as the ROMs, same reason — the image is not
redistributable, so a machine that could only be built from a path could not be
tested. The synthetic multi-bank images in `crates/to7-core/tests/cartridge.rs`
are what the slot is actually tested against.

**`to7-core` takes its cassette as a `Tape`, not as a file and not as
blocks.** Same rule as the ROMs and the cartridge, with one more line drawn:
`to7-files::k7` parses the `.k7` and builds the tape, `to7-core::cassette`
turns it into a timed signal, and neither knows the other's subject — the
machine has never heard of a block, and the parser has never heard of a
microsecond. **Do not inject decoded bytes past the ROM's demodulation
routine**, even as a "fast load": that routine running for real is the point.
`docs/cassette.md` is the whole design, including the checksum rule, which is
BASIC 1.0's and not MAME's — MAME never checks one on a TO7.

**The same line holds in the other direction, and so does the same
prohibition.** `to7-core`'s recording head decodes the square wave the
monitor's writer clocks onto the MC6846's `CTO` pin, and hands back a `Tape`;
`to7-files::k7::tape_bytes` undoes the framing and `trimmed_to_first_block`
finds the file in it. **Do not assemble blocks from memory and call it a
`SAVE`**: the ROM's writer running for real is the point at that end too.
`crates/to7-tools/tests/cassette_save.rs` is what holds the whole chain to it —
BASIC writes, the tape is decoded and parsed, and a second machine loads it
back.

**A score belongs to a configuration.** A cartridge boot is a different
program, so the empty slot's numbers and BASIC's are separate records in
`boot::RECORDS`, with separate captures. `config::Fingerprint` writes a sidecar
beside every capture naming the image it came from; a comparison whose two
halves disagree is refused with a message, never scored. Do not merge the two,
and do not raise one from a run of the other.

**Nothing steps the CPU without ticking the machine.** `to7-core::System`
owns both and exposes one `step`; the CPU is reachable only by shared
reference, so a caller can read it and cannot advance it. A tool that needs to
interpose on the bus implements `Clocked` on its wrapper and passes the cycles
through — `to7-dev-tools`' `Watched` is the example. Do not add a second path that
drives `Cpu::step` against a `Machine` directly: an interface with a
synchronisation step to remember is one that will be forgotten, which is the
same argument `bus.rs` makes about the interrupt lines.

**The light pen's behaviour is `to7-core`'s; only the coordinate transform is
the frontend's.** `Machine::set_light_pen` takes a `frame::Point` — a pixel of
the picture, which cannot hold anything else — and a contact flag, and
everything after that is the machine's. `to7-desktop` undoes its own scaling
and letterboxing and hands one over; it does not know what a pulse is, when one
fires, or what the counter reads. **Off the picture is `None`, not a clamped
coordinate**: MAME clamps its pen to the screen, so its pen always pulses, and
a photodetector aimed at nothing sees no flash. That is a deliberate departure
from the oracle and the only one in `lightpen.rs`.

**`to7-core` renders to palette indices and stops there.** A frame is 320 x
200 indices plus the border's, computed from video RAM on demand — no beam, no
`tick`, no scheduler, because nothing in the boot waits for the screen. Turning
that into an image file is the tools' job: the core crate takes no image
dependency, and it will be linked into a frontend that has its own opinion
about pixels.

**`to7-core` renders sound to samples and stops there.** The machine reads
the buzzer on the MC6846's `CP2` and the DAC on the game PIA's port B as
levels every tick, mixes them, and averages the mix into `f32` samples at the
rate `Machine::enable_sound` was given — the frontend's opinion, as the pixels
are. No audio dependency, no device, no buffer for a sound card: those are
`to7-desktop`'s. **The speaker is off until a frontend turns it on**, because
the tools and comparators never drain it and would fill memory with samples
nobody takes; and a save state does not carry it, so a frontend turns it on
again after `System::restore`. `docs/architecture.md` has the design.

**Indexed decoding stays pure.** `indexed::decode` takes a postbyte plus two
operand bytes and returns an `Indexed` — an `IndexMode` and the indirection
flag. It touches neither CPU nor bus. `Cpu::eval_indexed` is where side
effects live. Execution and the disassembler — not written yet, and coming —
must consume the same decoder so they cannot diverge.

**Everything counts its cycles**, even where nothing consumes them yet. The
sound is what this was for, and it bore it out: the buzzer is a 1-bit DAC
toggled by the CPU, and its waveform is nothing but the cycles between the
writes.

**No dependencies without asking.** `m6809` has zero by default, and that is a
feature.
`asm6809` has exactly one outside the workspace, `logos`, for its lexer,
beside `m6809` itself; `m6809` dev-depends on it in turn, which is a cycle
Cargo allows and which is what keeps `m6809` itself clean.

`to7-dev-tools` depends on `m6809` itself: the corpus sweep is driven by the
opcode table rather than by a second copy of it, so it covers exactly the
opcodes the dispatcher implements and cannot drift from them. That decides
*what* is tested; every expectation still comes from MAME's trace.

`m6809` dev-depends on `serde_json`, for `tests/corpus.rs` alone. That is an
exception rather than an erosion: dev-dependencies are not in the library's
build graph, so `m6809` itself still has none and
`cargo check -p m6809 --no-default-features` is unaffected. The rule was not
quietly abandoned — it was applied to the one place where the corpus has to be
read back.

`m6809` has an optional `serde` feature, for save states alone: it derives
`Serialize`/`Deserialize` on `Cpu`, `CpuState` and `Ccr`, and nothing else.
That is the asterisk on "zero", and it is recorded here rather than left to be
discovered. It is **not in `default`**, and serde is taken without its own
`std`, so `cargo check -p m6809 --no-default-features` still proves the core
builds with no dependency at all — which is the property the rule protects.
The derive lives in `m6809` rather than in a mirror struct elsewhere because
three of `Cpu`'s fields are `pub(crate)`, and a save state that could not see
the `NMI` latch would resume a different CPU.

`to7-core` depends on `m6809` and **`serde`**, and nothing else. It is the
machine, and it will be linked into a frontend one day: it stays as light as
the CPU crate. `serde` arrived with save states, with its `derive` feature and
for the derives alone: every piece of machine state is serialized by the type
that owns it, private fields included, which no crate outside could do.
**It takes no serialization *format*** — no `postcard`, no `bincode` — and
must not: what a save file's bytes look like is `to7-files`' `savestate`, the
same line that keeps the `.k7` layout out of `cassette.rs`. The ROMs and the
cartridge image are never in a snapshot either; it names them by fingerprint,
and `System::restore` takes them as bytes like construction does.

`to7-files` is where the file handling lives, and it exists because two callers
now need it: the boot comparator reads its ROMs out of a MAME romset zip, and
so does the frontend, along with the same `.m7` images and the same PNG. It
depends on `to7-core` — the sizes and the legality checks are the machine's —
plus `zip` with `flate2` behind it, because a romset's entries are deflated and
hand-writing an inflate here would be absurd, and `png`. `zip` is on 9.x:
every 7.x was yanked, and 9 wants Rust 1.88.

It also takes `postcard`, for save states: the format `to7-core` deliberately
does not have. `savestate` puts a header in front of it — magic, version,
length, FNV-1a checksum — because `postcard` is not self-describing and would
decode a damaged or older file as a different machine rather than fail. The
payload's layout is pinned by a test hashing a known encoding; **when that test
fails, bump `savestate::VERSION` before updating the hash**, so that files in
the old layout are refused rather than misread. `docs/savestate.md` documents
the layout field by field, and a second test walks a real save state by those
tables, so a layout change means updating that document too.

**The reader must not be duplicated and must not move into `to7-core`**, whose
purity — `m6809` and nothing else — has survived every milestone. Reading files
is neither the machine's job nor a tool's speciality.

`to7-tools` and `to7-dev-tools` are tool crates, not `no_std`, and they take
dependencies more freely than the machine does. `to7-dev-tools` is not shipped
at all. `to7-tools` is, beside the emulator, so a dependency there ends up in a
user's download: still not held to the core crates' rule, but weighed as
something people install. `to7-tools` is for people who use
the emulator — the `.wav`, `.k7`, `.bas` and picture converters — and takes
`clap`, `hound`, `image`, `asm6809`, `to7-core` and `to7-files`, which does
everything that touches a path. `to7-dev-tools` is for the project's
developers — the MAME corpus, the boot comparator, the video and probe
captures — and takes `serde`, `serde_json`, `clap`, `m6809`, `asm6809`,
`to7-core` and `to7-files`. Neither depends on the other: a converter that
needed the comparator would drag MAME's oracle into a user's build, and the
comparator has no business with a tape's file name.

`to7-desktop` is the frontend, so its dependencies are the window system's:
`winit`, `pixels`, `clap`, `dirs` — which asks the platform where user
data goes, so save states land in `$XDG_DATA_HOME`, `Application Support` or
`AppData` rather than wherever the program was started; see `src/states.rs` —
and `cpal` for the sound card, plus `to7-core` and `to7-files`. `cpal` is
CoreAudio on macOS and WASAPI on Windows, and on Linux it is ALSA, which
`alsa-sys` **links** rather than opens at run time the way `winit` opens the
display stack: CI and the Docker image install `libasound2-dev` for it, and
the Linux binaries need `libasound.so.2`. It is taken in the binary only —
`src/speaker.rs` — so the library and its tests stay free of a device; the
buffer in front of the card is the library's, `src/audio.rs`, and tested.
Version 0.18 builds on the pinned 1.90. Two of them are
**gated to macOS and Windows** — `muda` for the menu bar and `rfd` for the file
dialog — because `muda`'s Linux backend attaches a menu to a GTK window and a
`winit` window is not one. Gating them rather than carrying them keeps `gtk3`
and `libxdo` out of a build that cannot use them, and out of CI, which runs on
Ubuntu.
Whatever the menu offers stays reachable from the command line and the keyboard
on every platform; that is the condition on anything going in it.

The screenshot notification takes **one library per platform**, each gated to
it, and none on Linux, where it would be D-Bus through `zbus` and some forty
crates of async runtime for one toast: `mac-usernotifications` on macOS, for
`UNUserNotificationCenter`, and `notify-rust` without default features on
Windows. Both are the binary's, in `src/notify.rs`. The macOS one is taken
directly rather than through `notify-rust`, whose `NSUserNotificationCenter`
default never shows a banner for the application in front, and whose 4.18
cannot wait for a click on the other backend; it is also what put the toolchain
at 1.90. Neither sends anything under an identity it does not have: macOS
reads it from the bundle, so `cargo run` raises nothing, and Windows from the
shortcut the installer gives an `AppUserModelID` (`installer/windows/aumid.nsh`).

`winresource` is a **build dependency** of `to7-desktop`, without its default
`toml` feature, which leaves it one crate of its own, `version_check`. It
compiles the Windows icon and properties into the `.exe` from `build.rs`, at
compile time, and none of it is in the program. It is not target-gated because
a build script's dependencies follow the machine running the build, and the
Windows release is cross-compiled from Linux; `build.rs` checks the target, and
does nothing outside a Windows release build.

`png` is there for the same reason as `zip`, and it replaced sixty lines that
did the job. **An emulator is complicated enough on its own**: a file format
that has nothing to do with a 6809 does not belong next to one, however small
the subset needed. "It is only eighty lines" is how a codebase acquires a
second subject.

It does **not** take `rand` — the corpus must be reproducible in five years and
that means owning the sampling algorithm rather than depending on a crate's
staying the same. That is not the same argument: a sampling algorithm decides
what the corpus *is*, and a PNG writer decides nothing at all.

## Source of truth for 6809 behaviour

When an instruction's semantics or flag behaviour is in question, consult in
this order and say which one you used:

1. **Motorola MC6809 / MC6809E datasheet** — documented semantics and the
   cycle tables.
2. **[hoglet67/6809Decoder wiki](https://github.com/hoglet67/6809Decoder/wiki/Undocumented-6809-Behaviours)**
   — what the silicon actually does where the datasheet is silent or wrong.
   Notably: `H` is left *unchanged* by `ASL`, `ASR`, `CMP`, `NEG`, `SBC` and
   `SUB` even though the datasheet calls it undefined; `SEX` leaves `V` alone.
3. **MAME's `m6809`** — the oracle for differential testing, not an
   authority. The corpus is harvested from it: see `docs/corpus-from-mame.md`.
   [raybellis/usim](https://github.com/raybellis/usim) (C++, MPL-2.0) is a
   candidate second oracle and is not used today.
4. **[6809.uk](https://6809.uk/)** — an online assembler and single-stepper.
   Useful for building test cases fast. It is a workbench, not an oracle: it
   documents neither cycles nor undefined opcodes, so cross-check anything
   touching flags against the datasheet.

Never invent flag behaviour from what seems reasonable. If you cannot find it,
say so rather than guessing.

**Where every source is silent, the corpus is the tiebreaker, and it says so
out loud.** A 16-bit store whose indexed postbyte auto-modifies the very
register being stored writes the value from *after* the modification —
`STX ,X++` stores the bumped `X`. The datasheet gives no cycle-level ordering
and the 6809Decoder notes do not cover it; MAME decided it across eleven cases
covering `,R+`, `,R++`, `,-R` and `,--R` in both direct and indirect postbytes.
So this rests on **one oracle plus a plausible mechanism** — the address
calculation writes the register file back before the store's data phase reads
it — rather than on the two authorities above. A divergence in a real program
trace would be grounds to look again. See `corpus/DISAGREEMENTS.md` entry 1.

## Testing

There is **no ready-made 6809 test suite** — no `SingleStepTests` JSON set, no
ZEXALL equivalent. Everything here is built by hand from the datasheet, so the
tests are the only safety net. Treat them accordingly.

- Unit tests live in a `mod tests` next to the code; cross-module behaviour
  goes in `crates/m6809/tests/`.
- Program-shaped tests are written in assembly, with `asm6809`, not in hex.
  Hex and a comment saying what it means are two claims that never meet. What
  keeps its bytes is a test whose subject *is* a byte — an opcode, a postbyte,
  an illegal encoding — because rewriting `&[0x86, 0x42]` as `lda #$42` hides
  the very thing under test behind the assembler's own opcode lookup. In
  doubt: if the test would still make sense with a different opcode of the
  same behaviour, it belongs in assembly. `asm6809`'s own suite keeps the
  programs that were migrated honest, by checking that assembling them
  reproduces the known-good bytes exactly.
- Shared test helpers live in `crates/m6809/tests/common/mod.rs`:
  `load_hex`, `load_asm`, `load_asm_tracing`, `step`, `run_until` and
  `read_bytes`. They leave every register at zero except `PC` — `stack.rs`
  sets `S` and `U` itself.
- `TracingBus`, in the same module, records every `(Read | Write, address)`.
  Use it for anything whose correctness *is* an access rather than a value —
  `CLR` reads before it writes, `TST` never writes, and the interrupt
  sequence fetches its vector. A `FlatBus` cannot tell any of that apart.
- Name a test after the behaviour it pins down, not the function it calls.
- Every new instruction needs flag tests, including the boundary cases
  (`$7F`/`$80` for `V`, zero results, carry in and out).
- Exhaustive loops over all 256 opcodes or postbytes are cheap and have already
  caught real bugs. Prefer them to hand-picked samples where possible.
- A cycle count copied from the datasheet belongs in a test, with the table
  reference in a comment.
- For anything computing flags, write the test's expectation as an independent
  *definition* rather than a second copy of the implementation — e.g. signed
  overflow is "the exact result does not fit in an `i8`", not a repeat of the
  XOR expression. Then run it over the whole input space. See `alu`'s tests.

## Documentation

`README.md` is the entry page: what the project is, a status table, a summary
of the evidence, and how to run it. It is not a development log. The detail
lives in `docs/`: `verification.md` holds the evidence for each subsystem,
`architecture.md` the workspace-level design decisions, one `<crate>.md` per
crate for that crate's own design notes and open questions (`m6809.md`, `asm6809.md`,
`to7-core.md`, `to7-files.md`, `to7-tools.md`, `to7-dev-tools.md`,
`to7-desktop.md`), `build.md` the release build, and
`corpus-from-mame.md`, `cassette.md` and `savestate.md` their own subjects.

Every claim says what backs it, and the words are not interchangeable:
*harvested from MAME*, *compared with MAME*, *measured with a probe*,
*transcribed from MAME*, *checked by the ROMs*, *self-consistency*. A change
that adds or strengthens evidence updates `docs/verification.md` and the
README's two tables together. Never let a summary say more than the evidence
under it — a transcription is not a comparison, and a declared divergence is
not a bug.

### Comments in code versus design documents

**A comment in the code says what the code does, and nothing else.** That
covers `//!` and `///` doc comments as much as `//` ones: a doc comment states
what an item is, what it takes, what it returns, what it leaves untouched, and
which panics or traps it can produce. It does not say why the project chose it
over another way.

**The reasoning goes in `docs/`.** Why a design was picked, which alternatives
were weighed and rejected, where we depart from MAME or the datasheet and on
what evidence, what an approximation costs, what is left open: that is design
documentation, one file per crate (`docs/<crate>.md`, or per subject, like
`cassette.md`), with `architecture.md` as the index. The crate's `lib.rs`
module documentation names its file. When a decision is made, it is written there
and nowhere in the source.

What stays in the source, because it describes the code:

- the behaviour itself, stated as a fact: "H is left unchanged", "CLR reads
  before it writes", "the postbyte's bit 3 is the register width";
- a one-line reference to the authority that fixes a behaviour (datasheet table,
  6809Decoder notes), so the reader can check it;
- the arithmetic or layout a non-obvious expression implements.

What goes out of the source:

- "deliberately", "on purpose", "we chose", "rather than", "was weighed and
  rejected", "originally this did";
- the history of a change, and notes addressed to a future maintainer
  ("revisit if a trace diverges");
- status that goes stale: lists of what is implemented, "not written yet", "once
  the disassembler exists";
- the same reasoning repeated at several call sites. Say it once in `docs/`.

A source comment may point to the design document for the reasoning (by file
name, not by a link that can dangle), and `cargo doc --no-deps` must stay clean.

## Conventions

- Instruction dispatch is an explicit `match` over all 256 opcodes per page,
  each arm one line delegating to a helper. **Do not** generate it with a macro
  or a build script: being able to grep for `0x6E` is worth more than the
  saved typing.
- A parallel `OpInfo` table per page feeds the assembler and the corpus
  sweep, and will feed the disassembler once it is written. It is checked
  against the `match` by the two `the_table_and_the_dispatcher_agree_*` tests. Adding an instruction means one
  line in the table and one arm in the dispatcher; forget either and they fail.
- There are three opcode pages. `$10` escapes to page 2, `$11` to page 3.
  Cycle counts on pages 2 and 3 include the prefix fetch, so the prefix itself
  must charge nothing.
- Where an instruction and its inverse share an order — `PSHS`/`PULS`, the
  interrupt sequence and `RTI` — a round-trip test proves nothing, because two
  matching mistakes cancel. Always add one test that reads the raw bytes off
  the stack with every register holding a distinguishable value.
- Undocumented opcodes are not implemented. Trap and log them. **The one
  exception is an exact alias**: eleven encodings that the silicon decodes as
  an instruction the CPU already has, because it does not look at bit 0 of a
  `NEG` or an `LSR` opcode, and because `$1B` is a second `NOP`. Those run,
  and `m6809::opcodes::ALIASES` is the list, the argument and what the tests
  walk. The bar for adding to it is that the 6809Decoder notes call the
  encoding an alias and nothing more: an opcode with behaviour of its own —
  `$x2`, `$xB`, `$4E`, the store-immediates — is a separate decision and stays
  refused. Commercial tapes lean on the aliases as cheap anti-emulator
  protection, which is what brought this up.
- An alias has no spelling. `asm6809` skips them when it reads the table
  backwards, so the assembler emits the documented encoding and only that; the
  disassembler, once written, reads `$01` back as `NEG` from the same table. The MAME sweep skips them too,
  and `crates/m6809/tests/aliases.rs` says why: an alias is right exactly when
  it matches its twin, the twin is already in the corpus, and that test
  compares the two over the whole input space.
- The two ROMs the emulator embeds live in `crates/to7-desktop/bundled/` and
  are committed (see the invariant above). Everything else — the full romset,
  cartridges, tapes — goes in `roms/`, which is gitignored.

## Known open questions

Open questions live in the design document of the crate they concern, under a
"Known open questions" heading: [`docs/m6809.md`](docs/m6809.md) for the CPU,
[`docs/to7-core.md`](docs/to7-core.md) for the machine,
[`docs/to7-files.md`](docs/to7-files.md) for the file handling,
[`docs/to7-tools.md`](docs/to7-tools.md) for the converters,
[`docs/to7-dev-tools.md`](docs/to7-dev-tools.md) for the developer tools,
[`docs/to7-desktop.md`](docs/to7-desktop.md) for the frontend.
When a question is settled, move the answer into the same document's design
notes and delete the question. Do not leave one in source comments.
