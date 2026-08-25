# to7-tools

Tools around the emulator. Today: the 6809 test corpus, harvested from MAME.

There is no ready-made 6809 test suite — no `SingleStepTests` JSON set, no
ZEXALL equivalent. MAME has a `to770` driver with an independent 6809 core and
a debugger that dumps one line per instruction with the full register set and a
cumulative cycle counter. This crate drives it, harvests what comes out, and
freezes the result as a corpus `crates/m6809/tests/corpus.rs` replays with no
MAME, no ROM and no network.

**The corpus is harvested, not predicted.** Nothing here computes an expected
6809 result. A bug in the generator cannot manufacture a wrong expectation — it
can only mean a state was tested that nobody intended to test, which is
harmless, because the trace says which state it really was.

## Regenerating

Verified with **MAME 0.281** and the `to770` romset.

```sh
cargo run -p to7-tools -- generate --out-dir work
```

That writes three files into `work/`: `batch-00.dbg` (the debugger script),
`batch-00.manifest.json` (what each case is) and `batch-00.asm` (the same
program in assembly, for reading). MAME then runs the script:

```sh
cd ~/Games/mame && mame to770 -window -debug -debugscript $OLDPWD/work/batch-00.dbg
```

MAME must find the `to770` romset on its `rompath`; running from the directory
that holds `mame.ini` is the simplest way. The script writes its trace to the
absolute path the generator baked into it, so MAME's working directory does not
affect where the trace lands. It quits by itself at the breakpoint.

```sh
cargo run -p to7-tools -- harvest \
    --trace work/batch-00.trace \
    --manifest work/batch-00.manifest.json \
    --out corpus/smoke.json
```

`work/` is gitignored. `corpus/` is committed.

### What a good run looks like

Forty cases is 122 instructions — the two-instruction prologue plus three per
case — and a trace line is about 133 bytes, so **`batch-00.trace` should be
around 16 KB**. Wildly bigger means the run went somewhere it should not have;
much smaller means it stopped early.

The harvester prints the discard count and exits non-zero if it is not zero.
The expected count is zero.

## Things about the MAME debugger that cost time to find out

**The right-hand side of an assignment is an expression, not a literal.** Two
of the 256 byte values lie when written bare:

* `CC` is the condition code register, so `b@607C = CC` stores whatever `CC`
  held rather than `$CC`;
* `0B` is the `0b` binary prefix with no digits after it, and reads as zero.

Both fail silently, and the first one wrecked a whole run: the byte was the low
half of an `LDS #` operand, so `S` was reloaded off the twelve-byte frame grid,
the following `RTI` pulled a frame out of alignment, and the PC vanished into
video RAM. Every literal the generator emits now carries a `0x`, which settles
the class rather than the two members of it we tripped over.

**The first instruction after `go` is not traced.** The trace begins with the
*second* one. The batch's `lds`/`rti` prologue absorbs that, and no case is
ever the first instruction — keep it that way.

**A runaway PC does not stop on its own.** Unmapped memory reads as `$FF`,
which disassembles as `STU $FFFF`, so the CPU walks forward for ever and the
trace grows without bound. The script sets a read watchpoint over everything
outside `$6000-$9FFF`: every access the batch makes is inside base RAM, so a
read anywhere else is an opcode fetch by a PC that is no longer ours. It logs
`!! runaway fetch at ....` into the trace and quits.

**`tracelog` takes seventeen arguments and that is the whole budget.**
`totalcycles` and the eight registers spend nine, leaving eight `w@` words —
sixteen bytes. That is why the scratch window is `$7000-$700F` and why every
address a case touches has to be inside it.
