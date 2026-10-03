# Building a 6809 test corpus from MAME

This design record explains how the 6809 differential test corpus was built from MAME, why it is structured the way it is, what it actually validates, and what the work uncovered.

The corpus is **harvested, not predicted**: the generator chooses machine states and instructions, MAME records the resulting state, and the committed corpus replays those observations against `m6809`. The generator never computes the expected CPU result itself.

## TL;DR

| Metric | Result |
|---|---:|
| Implemented opcodes | **268** |
| Covered opcodes | **262** |
| Linear cases | **7,072** |
| Control-flow cases | **1,440** |
| Total cases | **8,512** |
| Disagreements found | **31** |
| Control-flow disagreements | **0** |
| Discards | **0** |
| Distinct `(opcode, cycle-count)` pairs checked | **756** |

The 31 disagreements occurred in the first 7,072 cases and fell into two actual disagreement behaviours. Eleven exposed an implementation bug in 16-bit stores through auto-modifying postbytes; twenty concerned `DAA` and `V`, where the implementation deliberately follows logic-analyzer captures rather than MAME. Two other behaviours that had been expected to disagree did not. See [Results](#results) for the decisions.

The six implemented opcodes deliberately outside the corpus are `RTI`, `SWI`, `SWI2`, `SWI3`, `CWAI` and `SYNC`; their mechanics are covered elsewhere.

For rebuilding the corpus, see [`crates/to7-dev-tools/README.md`](../crates/to7-dev-tools/README.md). For where `m6809` and MAME differ, see [`corpus/DISAGREEMENTS.md`](../corpus/DISAGREEMENTS.md).

## Contents

1. [Why build this corpus?](#why-build-this-corpus)
2. [Design principles](#design-principles)
3. [Pipeline](#pipeline)
4. [Code map](#code-map)
5. [Test-case architecture](#test-case-architecture)
6. [Memory layout](#memory-layout)
7. [Coverage](#coverage)
8. [Replay and comparison](#replay-and-comparison)
9. [Results](#results)
10. [Self-checks and coverage quality](#self-checks-and-coverage-quality)
11. [Engineering lessons](#engineering-lessons)
12. [Cost and reproducibility](#cost-and-reproducibility)
13. [Dependencies](#dependencies)
14. [Open work](#open-work)

## Why build this corpus?

`CLAUDE.md` has said since day one that there is **no ready-made 6809 test
suite** — no `SingleStepTests` JSON set, no ZEXALL equivalent. Every test in
this repository was written by hand from the datasheet, which makes the tests
the only safety net and makes a systematic mistake in reading the datasheet
invisible: the same misreading produces both the implementation and the test.

MAME has a `to770` driver with an `MC6809E` at 1 MHz, a 6809 core written by
other people from the same documents, and a debugger that dumps one line per
instruction with the full register set and a cumulative cycle counter. That is
an independent implementation with a machine-readable output. This work drives
it, harvests what comes out, and freezes the result as a corpus the test suite
replays with no MAME, no ROM and no network.

## Design principles

**The corpus is harvested, not predicted.**

Nothing in the pipeline computes an expected 6809 result. The generator puts
the CPU into many different states and runs many different instructions;
MAME's trace records what the state actually was before and after each one.

The consequence is worth stating plainly, because it is what makes the whole
thing trustworthy: **a bug in the generator cannot manufacture a wrong
expectation.** It can only mean a state was tested that nobody intended to
test — harmless, because the trace says which state it really was. Every class
of harness bug degrades coverage rather than corrupting it.

There is one exception by construction, and it is the reason so much of the
design is about addresses: a case that *writes* somewhere the trace does not
record produces a corpus that cannot see the write. That failure is silent. It
is why the generator computes the complete set of addresses each instruction
will touch, constructively, and asserts they are all inside the logged window
before anything is assembled.

## Pipeline

Four stages.

```
generate  ──►  run MAME  ──►  harvest  ──►  replay
 to7-dev-tools     to770 +        to7-dev-tools     m6809's
               debugscript    (writes       test suite
                               corpus/)
```

| Stage | What runs | What it does |
|---|---|---|
| Generate | `to7-dev-tools generate` | Writes, per batch, an assembly program (`.asm`), a MAME debugger script (`.dbg`) and a manifest (`.manifest.json`). |
| Run MAME | `work/run-mame.sh` | Runs MAME once per `.dbg` and keeps its `.trace`. |
| Harvest | `to7-dev-tools harvest` | Pairs consecutive trace lines with the manifest and writes `corpus/<group>/<mnemonic>.json`. |
| Replay | `crates/m6809/tests/corpus.rs` | Loads each case's "before" state, runs **one** instruction on `m6809`, and compares everything with MAME's "after". |

`work/` (programs, scripts, traces) is gitignored; `corpus/` is committed. The
committed JSON is what the test suite consumes.

The pipeline was built in three passes. **The first** built all four stages at forty cases
on `ADDA`/`ADDB` — small enough that every field of the resulting JSON could be
read by hand before anything was scaled up, and the place where the design was
confirmed. **The second** widened it to every opcode whose `PC` continues
linearly and produced the disagreement report. **The third** brought in the 41
opcodes that move `PC`, as a group of their own with its own batches, and left
the first two passes' files exactly as they were.

## Code map

All of it is in `crates/to7-dev-tools/src/` unless stated otherwise.

| File | Role |
|---|---|
| [`catalog.rs`](../crates/to7-dev-tools/src/catalog.rs) | Decides which opcodes are covered, from `m6809`'s own opcode tables, so the sweep cannot drift from the dispatcher. Defines the groups (`Group`), what each instruction does to memory (`shape`), and three lists: `linear_opcodes()` (221), `control_opcodes()` (41) and `swept_opcodes()` (262). |
| [`case.rs`](../crates/to7-dev-tools/src/case.rs) | Builds **one case**: the starting register frame, the instruction text and the complete set of addresses it reads or writes, computed constructively (pick the target, derive the register and offset that reach it). Holds the indexed forms, the prologues and the `Fixup`s. |
| [`control.rs`](../crates/to7-dev-tools/src/control.rs) | The control sweep: block layout, landing placement, two-pass assembly, and the manifest with its set of landings. |
| [`batch.rs`](../crates/to7-dev-tools/src/batch.rs) | Packs cases into batches, assembles with `asm6809`, checks the assembler agreed with the planned layout, writes the debugger script and the manifest, and clears stale batches (`remove_stale`). |
| [`layout.rs`](../crates/to7-dev-tools/src/layout.rs) | The memory map and its constants. |
| [`rng.rs`](../crates/to7-dev-tools/src/rng.rs) | `SplitMix64` and a Fisher-Yates shuffle. |
| [`trace.rs`](../crates/to7-dev-tools/src/trace.rs) | Parses one MAME trace line (registers, cycles, the 16-byte window). |
| [`harvest.rs`](../crates/to7-dev-tools/src/harvest.rs) | Pairs a case's two trace lines with its manifest entry. It is also **the only interrupt detector**: a `PC` that lands outside the planned set is a *discard*, and a discard fails the run. |
| [`corpus.rs`](../crates/to7-dev-tools/src/corpus.rs) | The JSON schema (`Case`, `State`, `Route`), the line-per-state writer, `index.json` and `write_tree`. |
| [`coverage.rs`](../crates/to7-dev-tools/src/coverage.rs) | Measures how *rich* the corpus is rather than whether it is correct: see [Richness bands](#richness-bands), and the branch check. |
| [`main.rs`](../crates/to7-dev-tools/src/main.rs) | The command line: `generate --sweep all\|linear\|control` and `harvest`. |
| [`crates/m6809/tests/corpus.rs`](../crates/m6809/tests/corpus.rs) | The replay test, described below. |

## Test-case architecture

The corpus uses a small number of recurring case shapes. The table below gives the problem each shape solves before the detailed mechanics.

| Case type | Special problem | Solution |
|---|---|---|
| Linear instruction | Need a deterministic next case | Standard trampoline using `LDS` + `RTI` |
| `PSHS` / `PULS` | `S` cannot be selected by the interrupt frame | Prologue places `S` in the scratch window |
| `PULS CC` / `PULU CC` | Pulled `CC` can clear `E` and break the trampoline | `ORCC #$D0` guard |
| Conditional branch | Instruction has multiple valid destinations | Multiple planned landing trampolines |
| `BSR` / `LBSR` / `JSR` | Call pushes a return address through `S` | `S` prologue; return is chained to `RTS` |
| `RTS` | Needs a real return address | One `RTS` case per generated call |
| Indirect control transfer | Target must vary without uncontrolled memory reads | Carrier at `$700C-$700D` |

### Standard linear case

```
case_N:   <the instruction under test>
tramp_N:  lds   #frame_{N+1}
          rti
```

plus a twelve-byte interrupt frame elsewhere in RAM holding `CC A B DP X Y U
PC` — the stacking order `stack.rs` already defines — whose `PC` field is the
address of `case_N`.

Two instructions set the entire machine. `LDS` points at the next frame and
`RTI` pulls eight registers out of it in one go, landing on the next case. That
buys two things: **two traced lines per case instead of seven**, and **no setup
code whose correctness matters** — if the setup were wrong the trace would say
so, and the case would remain valid, merely testing a state nobody intended.

`S` is the one register a frame cannot choose: after the `RTI` it is whatever
the frame layout leaves. That is fine for almost everything — the corpus does
not need to *control* `S`, only to vary it, and the trace records what it
really was — but it forces the prologue described below for every case that pushes or pulls through it.

### Variation 1: a prologue, for `PSHS` and `PULS`

`S` after the `RTI` is out among the frames. A `PSHS` from there would write
twelve bytes the corpus cannot see, straight through the frames of later cases
— the silent failure, and a derailed run on top.

So for those cases the frame's `PC` points one instruction earlier:

```
pre_N:    lds   #$700C          ; puts S inside the scratch window
case_N:   pshs  cc,a,b,x
tramp_N:  lds   #frame_{N+1}
          rti
```

The generated assembly carries that reasoning as a comment above every such
case, because the layout looks arbitrary without it.

### Variation 2: a guard, for `PULS CC`

`PULS CC` takes its new `CC` from the scratch window, which holds whatever
earlier cases left there. If that byte comes back with `E` clear, the
trampoline's `RTI` pulls three bytes instead of twelve and the run ends. Those
cases get an `ORCC #$D0` before the `LDS`.

Everywhere else the value flowing into `CC` is one the generator chose, and it
is chosen with `E`, `F` and `I` set — including `ANDCC`'s mask and whatever a
`TFR`/`EXG` moves into `CC`.

## Memory layout

```
$6000 ┌──────────────────────────┐
      │  program: cases and      │
      │  their trampolines       │
$7000 ├──────────────────────────┤
      │  $7000-$700B  operands   │  the only memory the trace records
      │  $700C-$700D  carrier    │  written by a prologue, never by a case
      │  $700E-$700F  pointer    │  for the indirect indexed modes
$7010 ├──────────────────────────┤
      │  interrupt frames        │
$9FFD ├──────────────────────────┤
      │  halt                    │
$9FFF └──────────────────────────┘
```

**The window is sixteen bytes because `tracelog` takes seventeen arguments.**
`totalcycles` and the eight registers spend nine of them, which leaves eight
`w@` words. Nothing can be added without dropping something else. Everything
else in this map follows from that one number.

**`DP` is `$70`** in every frame, so direct-mode operands land in the window.
The one exception is a direct-mode `JMP` or `JSR`, whose target is a landing in
the code: its frame sets `DP` to the landing's high byte (`$60-$6F`) and the
operand is the low byte.

**Operand addresses are drawn from `$7004-$700B`**, leaving four bytes of
headroom at each end: `,--X` subtracts before it accesses, so a register may
sit two bytes below the address it reaches, and a sixteen-bit access at the top
of the range needs a byte after it. The headroom is *inside* the logged window
rather than outside it, which is the difference between a case that works and
one that reads a byte the replay cannot restore.

**`$700E-$700F` holds a fixed pointer**, and this one took a while to get
right. An indirect indexed postbyte reads two bytes of scratch and goes
wherever they point — with random scratch, anywhere, including the ROM and the
PIAs at `$E7C0`, where a read has side effects a `FlatBus` replay cannot
reproduce. So the pointer cannot be left to chance. But it cannot simply be
planted at generation time either, because a store in an earlier case would
overwrite it before a later case reads it. It lives above the operand range,
where **nothing in a batch ever writes**: eight-bit writes stop at `$700B`,
sixteen-bit ones at `$700A`, a full `PSHS` with `S` at `$700C` writes exactly
`$7000-$700B`, and a prologue writes `$700C-$700D` and no further. Planted once
at batch start, it survives the whole run. `layout.rs` asserts the gap;
`case.rs` asserts every write in the whole sweep, prologues included, stays
below it.

### The one place that rule bends: the carrier

The original rule was "nothing writes above `$700B`". The control sweep bends
it, **explicitly and narrowly**: an indirect `JMP` or `JSR` reads its target out
of a pointer, and the fixed pointer cannot serve, because the landing it must
reach is different in every case. So the frame puts the landing's address in a
spare register, a prologue stores it at `$700C-$700D`, and the case's postbyte
points there (`[,X]` with `X = $700C`, `[n,X]`, `[,X++]`, `[B,X]`, `[n,PCR]`,
`[$700C]` and so on).

The rule as it stands: *the instruction under test* never writes above `$700B`;
*a prologue* may write `$700C-$700D` and nothing else; `$700E-$700F` is touched
by nothing. Three tests hold it. The carrier register is `Y`, or `U` when `Y` is
the index register — **never the index register itself** — and that is a
function with a test of its own.

The prologue's `STY` sets `N`, `Z` and `V`. It looks like a bug and is not: a
case's "before" state is the trace line taken *after* the prologue.

## Coverage

**262 of the 268 implemented opcodes**, thirty-two cases each (the `RTS` aside),
in seven groups.

| Coverage | Opcodes | Cases |
|---|---:|---:|
| Linear `PC` | 221 | **7,072** |
| Control flow | 41 | **1,440** |
| Covered total | **262** | **8,512** |
| Implemented but deliberately excluded | 6 | — |

The 221 linear opcodes are covered in six groups. The 41 control-flow opcodes
are covered in a seventh group, `control`, whose counterpart in the hand-written
suite is `branches.rs`: the 16 short branches, the 16 long ones (`LBRA` and
fifteen on page two), `BSR`, `LBSR`, `JSR` and `JMP` in each addressing mode,
and `RTS`.

**The six left out are the interrupt machinery, and that is a decision.**
`RTI`, `SWI`, `SWI2`, `SWI3`, `CWAI` and `SYNC` belong to something this corpus
tests nothing about: the harness guarantees that no `IRQ` or `FIRQ` is ever
raised during a run, and the check that discards a case that landed somewhere
unplanned depends on that. `SWI` vectors into the monitor ROM. `CWAI` and `SYNC`
wait for a line nothing will ever assert. `RTI` could be forced in with a
prologue that builds a frame in the window, but `stack.rs` already checks its
mechanics byte by byte, and `interrupts.rs` covers all six.

The branch conditions also have a *better* oracle than MAME in `branches.rs`,
which checks all 65536 operand pairs against Rust's own `i8` and `u8` ordering.
What the corpus adds there is MAME's opinion of the whole instruction: the
offset arithmetic, the cycle count, and what `PC` really does.

### Control flow: several landings instead of one trampoline

A linear case has exactly one place it may land, the trampoline right after it.
A control case has a **set of allowed landings**, and every one of them is a
trampoline in its own right, so every path leads to the next case:

```
case_N:   beq   land_N          ; the instruction under test
tramp_N:  lds   #frame_{N+1}    ; landing if not taken
          rti
          ...                   ; other cases' code
land_N:   lds   #frame_{N+1}    ; landing if taken
          rti
```

**Offsets come from placement, not from filler.** A batch is a sequence of
blocks, and each landing is put a random number of blocks before or after its
case. Short branches stay within a signed byte (a layout check repairs the odd
one that drifted out by moving it next to its case, which cannot fail to
terminate: a landing next to its case is settled, and nothing is ever inserted
between the two). Long branches and `LBSR` go anywhere in the batch, both
signs. No byte is there to take up space. The one exception is the trampoline
after `BRA`, `LBRA` and `JMP`, which a correct CPU never executes: it keeps the
fall-through address occupied, so a target can never *be* the fall-through, and
a CPU that falls through anyway lands somewhere unplanned and the harvest says
so.

**The condition is recorded, not chosen.** A conditional branch's case changes
nothing in the frame; `CC` is drawn as it always is. Which way it went comes off
the trace, and the corpus JSON carries it as `"path": "taken"` or
`"not taken"` for control cases only. The harvest fails unless every one of the
28 conditional branches was taken at least four times and not taken at least
four times: a sweep in which `BHI` was never taken would be green and would test
half of what it claims.

**Calls are chained, and `RTS` is the target of every one.**

```
pre_N:    lds   #$7008
case_N:   jsr   sub_N           ; case "JSR ..."
tramp_N:  lds   #frame_{N+1}
          rti
          ...
sub_N:    rts                   ; case "RTS ...", returns to tramp_N
```

`BSR`, `LBSR` and `JSR` push two bytes onto `S`, which after the `RTI` is out
among the frames, so they get the same prologue `PSHS` does, with `S` varied
over `$7002-$700C` so the two bytes land in the operand range. The `RTS` is the
only way to test `RTS` without setup code whose correctness matters: the return
address it pops is the one the call just pushed, and the trace recorded both.
It has no frame of its own, its "before" is the call's "after", and it gets **one
case per call** — 160, not 32.

**`JMP` and `JSR` have to land on a landing.** The address is only known after
assembly, so a batch is assembled twice. Frames live in a separate `org`, so
changing their content moves no code: the first pass fills them with
placeholders, the symbols are read, the frames are filled in, and the second
pass is checked to have every symbol where it was and every code byte as it was
— bar the operand of a direct `JMP` or `JSR`, which *is* the landing's low byte.
Direct mode sets `DP`; extended mode needs nothing; indexed mode picks a
register (and `A`, `B` or `D` for the accumulator forms) so that the effective
address is the landing, auto-modifying forms included; `S` is never the index
register. Eight-bit `n,PCR` is covered here, and nowhere else in the corpus. The indirect
forms use the carrier described above.

Control cases are generated in batches of their own, `control-NN`, from their own
seed stream (`seed ^ CONTROL_STREAM`), so adding them changed nothing in the
first sweep's thirteen batches, which regenerate byte for byte.

Indexed opcodes cycle through **twenty forms** — the five-bit, eight-bit and
sixteen-bit constant offsets, the three accumulator offsets, all four
auto-modifying forms, sixteen-bit PC-relative, extended indirect, and the
indirect variants of all of them. For the instructions that touch the window,
eight-bit PC-relative is absent, and that is a limitation rather than an
oversight: the program lives at `$6000` and the window at `$7000`, four
kilobytes apart and out of reach of a signed byte. `JMP` and `JSR` have a
**twenty-first form** that is not subject to it, because their target is a
landing in the code: that is where eight-bit `n,PCR` is covered.

Undocumented opcodes are absent by policy: they trap in `m6809`, so there is
nothing to compare. The eleven that do not trap are absent too, for a
different reason. They are exact aliases — `$01` is `NEG` direct, the same
instruction as `$00` — and a case here is written as assembly, which `asm6809`
would spell with the documented encoding, so the sweep would test `$00` twice.
A trace would add nothing either: an alias is right exactly when it does what
its twin does, the twin is in the sweep, and `crates/m6809/tests/aliases.rs`
compares the two over the whole input space rather than on sampled cases.

## Replay and comparison

For each case the test loads the instruction's bytes at `PC` and the 16-byte
window, sets `A B X Y U S DP CC PC` to the "before" state, runs one
`Cpu::step`, and compares with MAME's "after": the eight registers, `PC` (so a
jump is checked), the cycle count, `CC` bit by bit, and the window (so a write,
such as a `JSR`'s push, is checked). Every case is replayed before anything is
reported, and the failures are grouped by behaviour (which instruction, which
field) before individual cases are shown.

The twenty `DAA` cases are declared in a `KNOWN_DIVERGENCES` table, and an entry there is not a pass: it
names one flag and what our value must be, redirects that flag to the rule we
claim to follow, and still checks every other field — the accumulator, the
other flags, the cycle count, the scratch window — against MAME. A known
divergence that changes shape becomes a failure again, and a test proves the
assertion is that strong by breaking one field at a time and requiring each
break to be caught.

Two things the corpus could not see were covered by hand alongside the first finding in [Results](#results):
**`STS ,S+`**, which the generator cannot produce because `S` is the one
register a frame cannot choose, and **N and Z**, which the corpus cannot
separate because every address it uses is `$70xx` — non-zero and positive under
either reading.

## Results

**31 cases of 8,512 disagreed, all of them in the first 7,072 linear cases.**
The 1,440 control-flow cases added by the third pass disagreed nowhere;
see [Control flow](#control-flow) below. The full report is [`corpus/DISAGREEMENTS.md`](../corpus/DISAGREEMENTS.md).

| Finding | Cases | Decision |
|---|---:|---|
| 16-bit store through an auto-modifying postbyte | **11** | **`m6809` was wrong**; compute the effective address first, then read the register |
| `DAA` and `V` | **20** | **Keep `m6809`'s behaviour**, following logic-analyzer captures rather than MAME |
| `SEX` leaves `V` alone; `H` survives `SUB`/`CMP`/`NEG` | **0 disagreements** | MAME agrees; no decision required |

The details and the evidence for each decision follow below:

1. **A sixteen-bit store through an auto-modifying postbyte.** We wrote the
   register value from before the auto-modification, MAME the value from after.
   Eleven cases, all four forms, direct and indirect. This settled an open
   question `CLAUDE.md` had carried since the sixteen-bit block landed, and it
   was the one entry that looked like a plain bug on our side. **Decided: we
   were wrong.** `Cpu::st16` now computes the effective address first and reads
   the register afterwards, which is what applies the auto-modification before
   the datum is taken.
2. **`DAA` and `V`.** MAME clears it always, following the datasheet; we
   compute `C_new XOR bit7(A_new)`, following hoglet67's logic-analyzer
   captures. Twenty cases. **Decided: we keep ours** — `CLAUDE.md`'s source
   hierarchy puts the captures above MAME, and this is precisely the case that
   hierarchy exists for.
3. **The two disagreements expected in advance did not happen.** `SEX` leaving
   `V` alone and `H` surviving `SUB`/`CMP`/`NEG` are both genuinely exercised —
   thirteen `SEX` cases with `V` set on entry, 579 subtract-family cases with
   `H` set — and MAME agrees with us on both. Nothing to decide.

MAME is therefore not consistent with itself on these two flag behaviours: it
agrees with the measured-silicon evidence for `SEX`/`H`, but follows the
datasheet for `DAA`/`V`.

**Finding and deciding were kept apart, and that is what made this work.** The
sweep changed nothing; a human decided each entry afterwards; a third pass
applied the decisions. Closing a gap by editing our side at the moment of
discovery is the failure mode a differential corpus exists to catch.

### The cycle tables, audited

**685 distinct (opcode, cycle-count) pairs across the first 221 opcodes,
including the extra cycles the indexed postbyte adds, and not one contradicts
MAME. The control sweep adds 71 more, across the other 41 — `5(6)` for the long
conditional branches, `LBRN` at 5, `BSR` 7, `LBSR` 9, `JSR` and `JMP` by mode,
`RTS` 5 — for 756 in all, and again not one contradicts it.**

Those 268 numbers were transcribed from the datasheet by hand, one line per
opcode, and nothing independent had looked at them before this corpus.

### Control flow

**1440 cases in five batches, zero discards, zero disagreements.** Thirty-two
each for the 40 opcodes that have a case of their own, and 160 `RTS`, one per
call. 923 went the way of `taken` and 517 `not taken`.

Every one of the 28 conditional branches went both ways at least six times:
`BHI` and `LBHI` were the thinnest, taken six times in thirty-two, which is what
one in four predicts. Short offsets run from −126 to +123 and long ones from
−3869 to +3797, all from placement alone. Sixteen of the 64 indexed `JMP` and
`JSR` cases were indirect, and they used the carrier in the way the rule says:
ten through `Y`, six through `U`.

That the first sweep's thirteen batches regenerate byte for byte, and that
`git diff` on the six existing directories of `corpus/` is empty after the
harvest, is the strongest proof available that the extension broke nothing.

### Discards

**Zero, across all eighteen batches**, which is what the design predicts: the
debugscript sets `PC` before the first instruction, so the monitor ROM never
runs, so the MC6846 timer is never armed and both PIA control registers stay at
zero, so nothing can raise `IRQ` or `FIRQ` during a run. The `PC`-continuity
check that would catch one anyway is still there — it is the only evidence an
interrupt would leave, since a vector fetch produces no trace line at all.

## Self-checks and coverage quality

> **Correctness and coverage are different properties.**
>
> MAME provides the observed result. The generator determines which states are exercised. A generator bug therefore primarily threatens **coverage**; a harvesting or replay bug threatens **correctness**. The pipeline has assertions for both.

### Richness bands

The sweep is shuffled before packing, because the opcode table is not in a
random order and the instructions that zero their operand would otherwise run
before the ones that read it (see [The opcode table is not a random
order](#the-opcode-table-is-not-a-random-order)). That fix was applied by reasoning, and reasoning
is what produced the defect in the first place. So the harvest measures the
corpus it just built and fails if any figure leaves a band:

| figure | measured | band |
|---|---|---|
| zero bytes in the operand range | **3.70 %** | under 8 % |
| distinct byte values seen | **253** of 256 | at least 240 |
| zero drift across a batch | **−0.62 points** | under 10 points |

The zero share is nine times what a uniform draw would give — `CLR` writes
zeros for a living — and that is the point of quoting the yardstick rather than
demanding it. What the band catches is that figure moving by a factor of two,
which is what an ordering accident does.

The drift is the load-bearing figure. The distinct count is taken over the
whole corpus and every batch starts from a freshly randomised window, so it
would stay near 253 even if every batch decayed completely; only a comparison
between a batch's opening and its closing can see decay at all. It comes out
**negative**: batches end marginally *less* zero-heavy than they start. The
shuffle did not merely help, it removed the decay.

(Distinct byte values within a batch do still drift down slightly — around 38
at the opening against 34 at the close, over a fifth of a batch each. That is
the window holding twelve bytes and changing only when a case writes to it,
rather than anything decaying, and it is too small a sample to band usefully.)

The bands are guards against a future regression, not a demand that this corpus
improve.

The corpus is only as good as the assertions around it, so they are listed here
rather than left to be discovered:

- **Every address every case touches is inside the logged window**, over the
  whole sweep, and every address the instruction *writes* is inside the operand
  range. A prologue writes the carrier word and nothing else, and nothing in a
  batch, prologues included, reaches the indirect pointer.
- **A control batch is assembled twice, and the second pass must agree**: every
  symbol where it was, every code byte as it was bar the direct operands that
  are a landing's low byte. The layout predicted from the sizes must match the
  assembler's symbols as well.
- **A branch's target is a planned landing**, read back off the instruction's own
  bytes, and never the fall-through. A landing outside the set is still a
  discard, and a discard still fails the run.
- **Every conditional branch went both ways at least four times**, or the
  harvest fails.
- **The assembler agrees with the layout**: each case encodes to the length the
  packing predicted, and begins with the opcode the catalog named. A prediction
  that is never confronted is how a layout quietly goes wrong.
- **No generated `CC` can clear `E`** without the case asking for the
  trampoline guard, and no register postbyte names `PC` where writing it would
  jump.
- **Regeneration is deterministic**: the same seed produces byte-identical
  assembly, scripts and manifests. Verified after the fact against the files
  MAME actually ran.
- **The corpus writer round-trips**: what it produces is parsed back through
  `serde` and compared, so a field added to the schema and forgotten in the
  hand-written JSON layout fails as a missing field.
- **`corpus/index.json` lists every file and its case count**, and the replay
  test fails on any file that is absent or the wrong size. Without it a corpus
  file that went missing would simply stop being replayed.
- **A partial `work/` can neither mix in stale batches nor delete the other
  sweep's corpus.** `generate` clears the previous run's files for the sweeps it
  regenerates, so a run that yields fewer batches leaves no old manifest for the
  harvest to read; and the harvest refuses to write the corpus when some swept
  opcode has no case, because `write_tree` rebuilds every group directory from
  what was harvested.

Unit tests next to this code cover the catalog counts (262 opcodes, the six
excluded ones absent), the control-case invariants, the layout, the harvest on
synthetic traces (taken, not taken, an unplanned landing, an `RTS` pair) and the
branch-richness check.

The reader in the replay test deliberately does not share the schema with the
writer, and does not use `serde`'s derive. A writer and a reader that agree
because they are the same code agree about nothing.

## Engineering lessons

The following incidents did not invalidate the corpus, but they exposed places
where the harness could have failed silently. They are kept here as engineering
lessons rather than mixed into the architecture above.

Four things went wrong. Each is worth recording because none of them announced
itself.

### The debugger's right-hand side is an expression, not a literal

`b@607C = CC` does not store `$CC`. `CC` is the condition code register, so it
stored whatever `CC` held when the script ran. That byte happened to be the low
half of an `LDS #` operand, so `S` came back off the twelve-byte frame grid,
the following `RTI` pulled a frame out of alignment, and the `PC` vanished into
video RAM.

Of the 256 byte values, `CC` is the only one that spells a debugger symbol —
but `0B` is the `0b` binary prefix with no digits after it and reads as zero,
which corrupted twenty-one more bytes in the same batch. Both failed silently.

Every literal the generator emits now carries a `0x`, which settles the class
rather than the two members of it we tripped over, and two tests are named
after the two values.

### A runaway `PC` does not stop

Unmapped memory reads as `$FF`, which disassembles as `STU $FFFF`, so the CPU
walks forward three bytes at a time for ever. The first bad run produced
**199770 trace lines and 28 MB** before it was killed by hand.

Every access a batch makes is inside base RAM, so a read anywhere else is an
opcode fetch by a `PC` that is no longer ours. A read watchpoint over
everything outside `$6000-$9FFF` now stops the run where it left.

### MAME's MC6809E reads `$FFFF` during its internal cycles

The first version of that watchpoint fired on the sixth case of the batch. The
five before it were immediate-mode, two cycles, no internal cycle; the sixth
was direct-mode, four cycles, one internal cycle.

What made this diagnosable in a single run was putting **`wpaddr` in the
message**, not just `curpc`: `!! stray access at FFFF from pc 6028` says
immediately that the `PC` was exactly where it should be and the address was
not one of ours. The watchpoint now excludes that one address; `$FFFE` is still
watched, so a real vector fetch is still caught.

### The opcode table is not a random order

The first full sweep ran clean and produced a trace whose last line read
`S4=0000 S6=0000 S8=0000 SA=0000` — the entire operand range at zero.

The read-modify-writes sit together at the bottom of page one, so every `CLR`
case ran before every `TST` case. `CLR` zeroes its operand, nothing
re-randomises the window inside a batch, and the long tail of the sweep was
reading nothing but zeros. `ADDA <$07` with a zero operand tests very little.

A Fisher-Yates shuffle before packing scatters the stores and pushes — whose
operands are register values — among the instructions that read.

**This defect would never have failed a test.** The corpus would have been
green and smaller than it looked. It is the clearest illustration of why the
harvested-not-predicted rule matters: it bounds the damage a harness bug can do
to coverage, and coverage is checkable.

## Cost and reproducibility

Regeneration is intentionally an offline, deliberate operation; the committed
JSON is the artifact used by CI and by the replay test.

**About ninety minutes** for the first sweep: thirteen batches at roughly
six and a half minutes each, 21336 trace lines in total. The control sweep's five
batches take about half an hour more, and were run on their own, since
`generate --sweep control` leaves the first sweep's files alone.

Almost all of that is the debugger script, which pokes the program into memory
one `b@` line at a time — around 10700 lines per batch. The forty-case batch
task 1 started from had 900 lines and took twenty seconds.

**That number says the corpus should not be regenerated in CI.** The committed
JSON is what the test suite consumes; regeneration is a deliberate act. If it
ever needs to be faster, MAME's `load` command reads a raw binary in one go and
would turn 10700 debugger statements into one. That has not been done: the
corpus is regenerated by hand, rarely.

## Dependencies

`to7-dev-tools` is a tool crate, not `no_std`, and nothing ships it, so it takes
`serde`, `serde_json` and `clap` freely. It also depends on `m6809` itself: the
sweep is driven by the opcode table rather than by a second copy of it, so it
covers exactly the opcodes the dispatcher implements and cannot drift from
them. That decides *what* is tested; every expectation still comes from the
trace.

It does **not** take `rand`. A corpus has to be reproducible in five years, and
that means owning the sampling algorithm rather than depending on a crate's
staying the same. `SplitMix64` (`rng.rs`) is sixteen lines, and its published reference
vector is a test — if that test ever changes, every committed corpus stops
being reproducible.

`m6809` gains `serde_json` as a dev-dependency, for the replay test alone.
Dev-dependencies are not in the library's build graph, so the crate itself
still has none and `cargo check -p m6809 --no-default-features` is unaffected.
The rule was not quietly abandoned; it was applied to the one place where the
corpus has to be read back.

## Open work

- **`RTI`, `SWI`, `SWI2`, `SWI3`, `CWAI` and `SYNC`.** The only six implemented
  opcodes outside the corpus, and a decision: see [Coverage](#coverage).
- **`PULS CC` and `PULU CC`** are generated, but the `CC` they pull comes from
  the window and cannot be chosen.
- **`TFR` and `EXG` never name `PC`**, and never let anything but an
  accumulator flow into `CC`.
- **Eight-bit PC-relative indexed modes**, for every instruction that touches
  the window: they are out of reach of the current memory map. `JMP` and `JSR`
  now cover the form, because their target is a landing in the code. The fix
  for the rest is to place those cases at the end of the program, just below
  `$7000`, where the window is within reach of a signed byte.

One caveat to keep visible: **the `NMI` latch behaviour was copied from MAME**,
so agreement there would prove nothing. It does not arise in this corpus —
`NMI` is not an instruction — but it is why the corpus is described as an
independent oracle *almost* everywhere rather than everywhere.