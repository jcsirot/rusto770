# Where we disagree with MAME

The corpus in this directory was harvested from MAME's `to770` driver: 8512
cases, 262 opcodes, 32 cases each (`RTS` has one per call, 160). Replaying it
against `m6809` leaves **31 cases disagreeing, across two distinct behaviours**,
all of them in the first 7072 cases: the 1440 control-flow cases added later,
branches, jumps, calls and returns, **disagree nowhere**. This file has one
entry per behaviour, not one per case, plus a third for the two disagreements
that were expected and did not happen.

**The decisions have been taken and applied.** Each entry keeps its evidence —
that is the record — and now carries the decision and what was done about it.
The replay test runs rather than being ignored: eleven of the thirty-one
failures were fixed, and the twenty remaining are declared in
`KNOWN_DIVERGENCES` in `crates/m6809/tests/corpus.rs`, where an exemption
redirects one named flag to the rule we claim to follow and still checks every
other field against MAME.

The order of authority is `CLAUDE.md`'s: the Motorola datasheet, then
hoglet67's [6809Decoder undocumented-behaviour
notes](https://github.com/hoglet67/6809Decoder/wiki/Undocumented-6809-Behaviours)
where the datasheet is silent or wrong, then MAME — an oracle for differential
testing, not an authority.

---

## 1. A 16-bit store through an auto-modifying postbyte

**11 cases.** `STX`, `STY`, `STU` in indexed mode, whenever the postbyte
auto-modifies the very register being stored.

This is the open question `CLAUDE.md` has been carrying since the 16-bit block
landed, and the corpus answers it.

| case | register before | register after | address | MAME wrote |
|---|---|---|---|---|
| `STX ,-X` | `$7006` | `$7005` | `$7005` | `$7005` |
| `STX ,--X` | `$700C` | `$700A` | `$700A` | `$700A` |
| `STX ,X++` | `$700A` | `$700C` | `$700A` | `$700C` |
| `STU ,U+` | `$7004` | `$7005` | `$7004` | `$7005` |
| `STY [,--Y]` | `$7010` | `$700E` | `$7008` | `$700E` |
| `STY [,Y++]` | `$700E` | `$7010` | `$7008` | `$7010` |

**We write the value the register held before the auto-modification. MAME
writes the value it holds after.** All eleven cases agree with each other, and
they cover all four auto-modifying forms — `,R+`, `,R++`, `,-R`, `,--R` — in
both direct and indirect postbytes. There is no ambiguity in the data.

The address is not in dispute anywhere: both implementations agree on the
effective address in every case. Only the datum differs.

* **Datasheet**: silent. It gives no cycle-level ordering between the index
  register's update and the store's data phase.
* **6809Decoder**: does not cover it. The notes are about flags.
* **MAME**: post-modified, unambiguously.

`CLAUDE.md` already said how to settle this one: *"Settle it against MAME or a
real machine before anything depends on it."* MAME has now answered. It is also
the physically plausible answer — the effective-address calculation writes the
register file back before the store's data phase reads it, so the store sees
the new value.

### Decided: we were wrong, `m6809` changed

`Cpu::st16` now computes the effective address **first** and reads the source
register afterwards, which is what applies the auto-modification before the
datum is taken. The old order was the bug.

The fix is the rule, not the eleven cases: it covers every 16-bit store of an
index register through a postbyte that modifies that same register. `STD` and
the 8-bit stores are untouched — `D`, `A` and `B` are not index registers, so
nothing modifies them during addressing.

Two things the corpus could not see, covered by hand in `sixteen_bit.rs`:

* **`STS ,S+`.** The generator never uses `S` as an index base, because `S` is
  the one register an interrupt frame cannot choose. There is no corpus case
  for it, so there is a written one.
* **N and Z.** They describe the data stored, so they move with it — but every
  address the corpus uses is `$70xx`, non-zero and positive under either
  reading, so the flags agree both ways and the corpus cannot separate them.
  `STX ,--X` with `X = $0002` stores `$0000` and separates them.

This rests on **one oracle plus a plausible mechanism**, since the datasheet
and the 6809Decoder notes are both silent. A divergence in a real program trace
would be grounds to look again.

---

## 2. `DAA` and the V flag

**20 cases** of 32. `DAA`, inherent, opcode `$19`.

```
DAA  [19]  with A=$A3, CC=$DC (H=0 C=0)
  A      $A3 -> $03    both agree
  C      0 -> 1        both agree
  V      MAME 0        ours 1
```

**MAME clears V after every `DAA`, in all 32 cases, whatever the input.** We
compute it as the new carry XOR bit 7 of the result, which differs in 20 of
them.

* **Datasheet**: says V is cleared. MAME matches the datasheet.
* **6809Decoder**: says the datasheet is wrong, and that the silicon computes
  `V = C_new XOR bit7(A_new)` — which is exactly what `alu::daa` implements,
  and what `alu.rs` documents at the function.
* **MAME**: follows the datasheet.

This is the interesting one, because MAME is not consistent with itself here:
it follows the measured silicon on the two behaviours in entry 3 below, and the
datasheet on this one.

### Decided: we keep ours

`CLAUDE.md`'s hierarchy puts hoglet67's logic-analyzer captures above MAME, and
this is precisely the case that hierarchy exists for. `alu::daa` is unchanged;
its doc comment now records the divergence, so that someone debugging a `DAA`
problem in two years finds the note before they find the disagreement.

The twenty cases are exempted rather than deleted or loosened. The entry in
`KNOWN_DIVERGENCES` names the mnemonic, the single flag, and what our value
must be — computed from MAME's own recorded final `A` and `C`, which is the
hoglet67 rule stated independently rather than a copy of `alu::daa`. Every
other field of those cases is still checked against MAME, and
`an_exemption_does_not_excuse_anything_but_its_own_flag` proves the assertion
is that strong by breaking one field at a time and requiring each break to be
caught.

---

## 3. The two disagreements that were expected, and did not happen

Two were expected before the sweep ran, because `CLAUDE.md` already records
both as places where we knowingly follow hoglet67's captures against the
datasheet. Neither turned out to be a disagreement: **MAME agrees with us on
both**, and both are genuinely exercised rather than merely untested — which is
the part worth checking, since a behaviour no case reaches agrees with
everything.

### `SEX` leaves V unchanged

32 cases, **13 of them with V set on entry**, and MAME changes V in none of
them. The datasheet says `SEX` clears V; 6809Decoder says it does not; MAME
does not. We do not. Nothing to decide.

### `H` survives `SUB`, `CMP` and `NEG`

| instruction | cases | with H set on entry | MAME changed H |
|---|---|---|---|
| `SUBA` | 128 | 56 | 0 |
| `SUBB` | 128 | 69 | 0 |
| `CMPA` | 128 | 55 | 0 |
| `CMPB` | 128 | 64 | 0 |
| `SBCA` | 128 | 65 | 0 |
| `SBCB` | 128 | 68 | 0 |
| `NEG` | 96 | 48 | 0 |
| `NEGA` | 32 | 14 | 0 |
| `NEGB` | 32 | 17 | 0 |
| `SUBD` | 128 | 61 | 0 |
| `CMPX` | 128 | 62 | 0 |

The datasheet calls H undefined after all of these; 6809Decoder says it is
left alone; MAME leaves it alone; so do we. Nothing to decide, and nothing was
changed.

---

## What agreed

Everything else. Some of it is worth naming, because it was not obvious in
advance.

**The cycle counts.** 756 distinct (opcode, cycle-count) pairs across all 262
opcodes (685 for the first 221, and 71 more for the control sweep: `5(6)` for the
long conditional branches, `LBRN` at 5, `BSR`, `LBSR` and `JSR` by mode, `JMP` by
mode, `RTS` at 5), including the extra cycles the indexed postbyte adds on top of the
base count, and **not one of them contradicts MAME**. Those numbers were
transcribed from the datasheet by hand, one line per opcode, and this is the
first time anything independent has looked at them.

**Every control-flow instruction.** 1440 cases: both ways of all 28
conditional branches (taken at least six times and not taken at least six, for
every one), offsets from −126 to +123 for short branches and from −3869 to +3797
for long ones, 96 `JMP` and 96 `JSR` over twenty-one indexed forms, the
direct-page ones with `DP` chosen by the frame, and an `RTS` for every call. No
case was discarded and none disagreed.

**Every flag except the two above**, over 7072 cases with `H`, `N`, `Z`, `V`
and `C` randomised on entry so that a flag left alone and a flag recomputed to
the same value are told apart.

**Every effective address**, including all twenty indexed forms — the five-bit,
eight-bit and sixteen-bit constant offsets, the three accumulator offsets, all
four auto-modifying forms, sixteen-bit PC-relative, extended indirect, and the
indirect variants of all of them.

**`PSHS`, `PULS`, `PSHU` and `PULU`**, byte for byte, in the stacking order —
which is the one place a round-trip test proves nothing, because two matching
mistakes cancel.

---

## What is not covered, and why

262 of the 268 implemented opcodes. Absent are the six that belong to the
interrupt machinery: `RTI`, `SWI`, `SWI2`, `SWI3`, `CWAI` and `SYNC`. **That is
a decision and not an oversight.** This corpus tests nothing about interrupts:
the harness guarantees that no `IRQ` or `FIRQ` is ever raised during a run, and
the check that discards a case that landed somewhere unplanned depends on it.
`SWI` vectors into the monitor ROM. `CWAI` and `SYNC` wait for a line nothing
will ever assert. `RTI` could be forced in with a prologue that builds a frame
in the window, but `stack.rs` already checks its mechanics byte by byte and
`interrupts.rs` covers all six.

Two narrower gaps, each forced by the harness rather than chosen:

* **`PULS CC` and `PULU CC` are generated, but the `CC` they pull comes from
  the scratch window** and cannot be chosen. The trampoline carries an
  `ORCC #$D0` after those cases so that a pulled `CC` with `E` clear does not
  end the run.
* **`TFR` and `EXG` never name `PC`**, and never let anything but an
  accumulator flow into `CC`. Writing `PC` is a jump; writing a `CC` with `E`
  clear ends the run at the next trampoline.

Eight-bit PC-relative indexed modes are covered for `JMP` and `JSR`, whose
target is a landing in the code and so within reach of a signed byte. They are
still absent for every instruction that touches the scratch window: the program
lives at `$6000` and the window at `$7000`, four kilobytes apart.
`indexed_ea.rs` covers the decoding exhaustively, and the sixteen-bit form walks
the same path.

Undocumented opcodes are absent by policy: they trap in `m6809`, so there is
nothing to compare.

One caveat to keep visible: **the `NMI` latch behaviour was copied from MAME**,
so agreement there would prove nothing. It does not arise here — `NMI` is not
an instruction — but it is the reason this corpus is described as an
independent oracle *almost* everywhere rather than everywhere.
