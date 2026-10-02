# The MAME corpus tests: an overview

A map of how the MAME-derived corpus works, what it tests, and which code does
what. For the *why* behind each design decision and what went wrong on the way,
read [`corpus-from-mame.md`](corpus-from-mame.md); for the commands to rebuild
the corpus, [`crates/to7-tools/README.md`](../crates/to7-tools/README.md); for
where `m6809` and MAME differ, [`corpus/DISAGREEMENTS.md`](../corpus/DISAGREEMENTS.md).

## The idea in one paragraph

There is no ready-made 6809 test suite, so every other test in this repository
was written by hand from the datasheet, and a misreading of the datasheet would
produce both the implementation and its test. MAME has a `to770` driver with an
independent 6809 core and a debugger that dumps one line per instruction with
the full register set and a cumulative cycle counter. We drive it, **harvest**
what comes out, and freeze the result as a corpus that the test suite replays
against `m6809` with no MAME, no ROM and no network.

**The corpus is harvested, not predicted.** Nothing in the pipeline computes an
expected 6809 result. The generator decides where an instruction *could* go; the
trace says where it *did*. A bug in the generator can therefore only mean that a
state nobody intended was tested, which degrades coverage and cannot corrupt a
result.

## The pipeline

```
generate  ──►  MAME  ──►  harvest  ──►  replay
to7-tools      to770 +    to7-tools     crates/m6809/
               debug       (writes       tests/corpus.rs
               script       corpus/)
```

| Stage | What runs | What it does |
|---|---|---|
| Generate | `to7-tools generate` | Writes, per batch, an assembly program (`.asm`), a MAME debugger script (`.dbg`) and a manifest (`.manifest.json`). |
| Run MAME | `work/run-mame.sh` | Runs MAME once per `.dbg` and keeps its `.trace`. About six minutes per batch, nearly all of it spent poking the program into memory one byte at a time. |
| Harvest | `to7-tools harvest` | Pairs consecutive trace lines with the manifest and writes `corpus/<group>/<mnemonic>.json`. |
| Replay | `crates/m6809/tests/corpus.rs` | For each case, loads the "before" state, runs **one** instruction on `m6809`, and compares everything with MAME's "after". |

`work/` (programs, scripts, traces) is gitignored; `corpus/` is committed. The
committed JSON is what the test suite consumes, which is why regeneration is a
deliberate act and not something CI does.

## Which code does what

All of it is in `crates/to7-tools/src/` unless stated otherwise.

| File | Role |
|---|---|
| [`catalog.rs`](../crates/to7-tools/src/catalog.rs) | Decides which opcodes are covered, from `m6809`'s own opcode tables, so the sweep cannot drift from the dispatcher. Defines the groups (`Group`), what each instruction does to memory (`shape`), and three lists: `linear_opcodes()` (221), `control_opcodes()` (41) and `swept_opcodes()` (262). |
| [`case.rs`](../crates/to7-tools/src/case.rs) | Builds **one case**: the starting register frame, the instruction text and the complete set of addresses it reads or writes. Addresses are computed constructively (pick the target, derive the register and offset that reach it). Holds the 20 indexed forms, the prologues and the `Fixup`s. |
| [`control.rs`](../crates/to7-tools/src/control.rs) | The control sweep: block layout, landing placement, two-pass assembly and the manifest with its set of landings. |
| [`batch.rs`](../crates/to7-tools/src/batch.rs) | Packs cases into batches, assembles with `asm6809`, checks the assembler agreed with the planned layout, writes the debugger script and the manifest, and clears stale batches (`remove_stale`). |
| [`layout.rs`](../crates/to7-tools/src/layout.rs) | The memory map and its constants. |
| [`rng.rs`](../crates/to7-tools/src/rng.rs) | `SplitMix64` and a Fisher-Yates shuffle, written by hand: a corpus has to be reproducible in five years, so the sampling algorithm is owned rather than taken from `rand`. |
| [`trace.rs`](../crates/to7-tools/src/trace.rs) | Parses one MAME trace line (registers, cycles, the 16-byte window). |
| [`harvest.rs`](../crates/to7-tools/src/harvest.rs) | Pairs a case's two trace lines with its manifest entry. It is also **the only interrupt detector**: a `PC` that lands outside the planned set is a *discard*, and a discard fails the run. |
| [`corpus.rs`](../crates/to7-tools/src/corpus.rs) | The JSON schema (`Case`, `State`, `Route`), the line-per-state writer, `index.json` and `write_tree`. |
| [`coverage.rs`](../crates/to7-tools/src/coverage.rs) | Measures how *rich* the corpus is rather than whether it is correct: zero share, distinct values, zero drift across a batch, and that every conditional branch was taken and not taken at least four times. |
| [`main.rs`](../crates/to7-tools/src/main.rs) | The command line: `generate --sweep all\|linear\|control` and `harvest`. |
| [`crates/m6809/tests/corpus.rs`](../crates/m6809/tests/corpus.rs) | The replay test. Its reader deliberately shares no code with the writer. |

## How a case is built

Every case is an instruction followed by a trampoline:

```
case_N:   <instruction under test>
tramp_N:  lds   #frame_{N+1}    ; S points at the next twelve-byte frame
          rti                   ; RTI pulls CC A B DP X Y U PC in one go
```

Two instructions set the entire machine, which buys two traced lines per case
instead of seven and no set-up code whose correctness matters: if the set-up
were wrong, the trace would say so, and the case would remain valid, merely
testing a state nobody intended.

Two variations exist because something would otherwise derail the run:

- **A prologue.** `S` is the one register a frame cannot choose. `PSHS`, `PULS`
  and calls get an `lds` first that puts it inside the window.
- **A guard.** `PULS CC` takes its new `CC` from the window; an `orcc #$D0`
  after it keeps `E` set so the trampoline's `RTI` still pulls twelve bytes.

### The memory map

```
$6000-$6FFF  program: cases and their trampolines
$7000-$700B  operands          the only memory the trace records
$700C-$700D  carrier           written by a prologue only, never by a case
$700E-$700F  fixed pointer     for the indirect indexed modes, never written
$7010-$9FFC  interrupt frames
$9FFD        halt
```

The window is sixteen bytes because MAME's `tracelog` takes seventeen
arguments: nine go to `totalcycles` and the eight registers, which leaves eight
`w@` words. The consequence that matters is a **silent** failure: an instruction
that writes outside the window changes memory the corpus cannot see, so a real
difference would go undetected. That is why every case carries the complete set
of addresses it touches and the tests assert they are all inside the window.

## Control flow

41 opcodes move `PC`: 16 short branches, 16 long branches, `BSR`, `LBSR`,
`JSR`×3, `JMP`×3 and `RTS`. They form the `control` group, in batches of their
own (`control-NN`) generated from their own seed stream, so the first sweep's
files are untouched.

**Several landings instead of one.** A case's manifest entry carries a *set* of
allowed landings, and every landing is a trampoline in its own right:

```
case_N:   beq   land_N
tramp_N:  lds   #frame_{N+1}    ; landing if not taken
          rti
          ...                   ; other cases' code
land_N:   lds   #frame_{N+1}    ; landing if taken
          rti
```

**Offsets come from placement, not filler.** A batch is a sequence of blocks and
each landing goes a random number of blocks before or after its case; the offset
is simply where it ended up. A short branch must stay within −128..+127, and one
that drifted out is moved next to its case. That repair terminates: a landing
next to its case is settled, and nothing is ever inserted between the two.
After `BRA`, `LBRA` and `JMP` the trampoline is dead code for a correct CPU; it
stays so the fall-through address is occupied, a target can never *be* the
fall-through, and a CPU that falls through lands somewhere unplanned.

**The condition is recorded, not chosen.** `CC` is drawn as for every other
case. Which way a branch went is read from the trace and written to the corpus
as `"path": "taken"` or `"not taken"`.

**Calls are chained to `RTS`.** The target of every call is an `RTS` case that
returns to the call's trampoline, so the return address it pops is the one the
call just pushed, and the trace recorded both. The `RTS` has no frame of its
own, which is why it has one case per call (160) instead of 32.

**`JMP` and `JSR` have to land on a landing.** The address is only known after
assembly and the assembler has no expressions, so a batch is assembled twice.
Frames live in a separate `org`, so changing their content moves no code: the
first pass uses placeholders, the symbols are read, the frames are filled in
(`Fixup`: a register becomes the landing plus a delta, or `DP` becomes its high
byte), and the second pass is checked to have every symbol where it was and
every code byte as it was, bar the operand of a direct `JMP`/`JSR`, which *is*
the landing's low byte. The eight-bit `n,PCR` form is covered here for the first
time, because the landing is in the code and within reach.

**Indirect forms use a carrier.** The fixed pointer cannot serve an indirect
`JMP` or `JSR`, because the landing differs in every case. The frame puts the
landing in a spare register and a prologue (`sty <$0C`, or `stu`) stores it at
`$700C-$700D`; the postbyte points there. The carrier is `Y`, or `U` when `Y` is
the index register, and **never the index register itself**.

This bends an old rule, narrowly: *the instruction under test* never writes
above `$700B`; *a prologue* may write `$700C-$700D` and nothing else;
`$700E-$700F` is touched by nothing. The prologue's `STY` sets `N`, `Z` and `V`,
which is harmless: a case's "before" state is the trace line taken after the
prologue.

**Left out on purpose:** `RTI`, `SWI`, `SWI2`, `SWI3`, `CWAI` and `SYNC`. They
are the interrupt machinery, and this corpus tests nothing about interrupts: the
harness guarantees none is ever raised, and the discard check depends on it.
`SWI` vectors into the monitor ROM, `CWAI` and `SYNC` wait for a line nothing
will assert, and `stack.rs` and `interrupts.rs` already cover all six.

## What is tested

### The replay: `crates/m6809/tests/corpus.rs`

For each case it loads the instruction's bytes at `PC` and the 16-byte window,
sets `A B X Y U S DP CC PC` to the "before" state, runs one `Cpu::step`, and
compares with MAME's "after": the eight registers, `PC` (so a jump is checked),
the cycle count, `CC` bit by bit, and the window (so a write, such as a `JSR`'s
push, is checked). Failures are grouped by behaviour (instruction and field)
before individual cases are shown.

`corpus/index.json` lists every file and its case count, and the test fails on
any file that is absent or the wrong size; without it a missing file would
simply stop being replayed.

**Known divergences.** The twenty `DAA` cases are declared in
`KNOWN_DIVERGENCES`. An entry is not a pass: it names one flag, redirects it to
the rule we claim to follow, and still checks every other field against MAME. A
test breaks one field at a time to prove the assertion is that strong, and an
exemption that no case uses any more fails the test.

### What the corpus found

- **31 of the first 7072 cases disagreed**, in three behaviours: a 16-bit store
  through an auto-modifying postbyte (a bug on our side, fixed), `DAA`'s `V`
  (ours kept, per the source hierarchy in `CLAUDE.md`), and two expected
  disagreements that did not exist.
- **The 1440 control-flow cases disagreed nowhere** and none was discarded.
- **756 distinct (opcode, cycle-count) pairs** (685 for the first 221 opcodes,
  71 for the control sweep) and not one contradicts MAME. The cycle tables were
  transcribed from the datasheet by hand and nothing independent had looked at
  them before.

### What the pipeline checks about itself

- Every address a case touches is inside the window, and every address the
  instruction *writes* is inside the operand range. A prologue writes the
  carrier word and nothing else, and nothing reaches the fixed pointer.
- The assembler agrees with the layout: lengths, opcodes and, for the control
  sweep, predicted addresses against the assembled symbols.
- A control batch's second assembly agrees with the first.
- A branch's target, read back from its own bytes, is a planned landing and never
  the fall-through.
- No generated `CC` can clear `E`, and no register postbyte names `PC` where it
  would jump.
- Regeneration is deterministic, and the first sweep's thirteen batches
  regenerate byte for byte after the control sweep was added.
- Every literal in a debugger script carries its `0x`: a bare `CC` is the
  register of that name and `0B` reads as zero, both silently.
- The JSON writer round-trips, `path` included.
- The harvest fails if the corpus is thin: zero share, distinct values and zero
  drift must stay within bands, and **every conditional branch must be taken and
  not taken at least four times**.
- `generate` clears the previous run's files for the sweeps it regenerates, and
  `harvest` refuses to write the corpus when some swept opcode has no case, so a
  partial `work/` can neither mix in stale batches nor delete the other sweep's
  corpus.

Unit tests next to this code cover the catalog counts (262 opcodes, the six
excluded ones absent), the control-case invariants, the layout, the harvest on
synthetic traces (taken, not taken, an unplanned landing, an `RTS` pair) and the
branch-richness check.

## What is not covered

- The six interrupt instructions, above.
- **`PULS CC` / `PULU CC`**: generated, but the `CC` they pull comes from the
  window and cannot be chosen.
- **`TFR` / `EXG`** never name `PC`, and never let anything but an accumulator
  flow into `CC`.
- **Eight-bit `n,PCR`** for instructions that touch the window, which is four
  kilobytes from the program. `JMP` and `JSR` cover it.
- **The `NMI` latch** was copied from MAME, so agreement there would prove
  nothing. It does not arise in this corpus.
- Long-branch offsets stop around ±3900, because the code region is 4 KB.

The branch conditions already have a better oracle than MAME in `branches.rs`,
which checks all 65536 operand pairs against Rust's own `i8` and `u8` ordering.
What the corpus adds there is MAME's opinion of the whole instruction: the
offset arithmetic, the cycle count and what `PC` really does.

## Regenerating

```sh
cargo run -p to7-tools -- generate --out-dir work --sweep control   # or all / linear
MAME=/opt/local/bin/mame MAME_HOME=~/Games/mame work/run-mame.sh
cargo run -p to7-tools -- harvest --work-dir work --corpus-dir corpus
```

About 90 minutes for the first sweep and 30 more for the control sweep, which
is why it does not run in CI. After a control-only run `harvest` still reads all
eighteen batches, because the first sweep's traces are still in `work/`.
