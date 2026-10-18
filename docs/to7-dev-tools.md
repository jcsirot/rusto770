# to7-dev-tools: design notes

Design decisions behind the `to7-dev-tools` crate. The source comments say what
the code does; this document says why it is shaped that way. How each part was
checked is in [verification.md](verification.md). Two neighbours carry detail
this document does not repeat: [corpus-from-mame.md](corpus-from-mame.md) is the
corpus pipeline in full, and the crate's own
[README](../crates/to7-dev-tools/README.md) is the operator's manual, including
the things about MAME's debugger that cost time to find out.

## Contents

1. [Scope](#scope)
2. [Reading and producing traces](#reading-and-producing-traces)
3. [The corpus](#the-corpus)
4. [The boot comparator](#the-boot-comparator)
5. [Configurations](#configurations)
6. [Driving MAME](#driving-mame)
7. [The screen](#the-screen)
8. [Probes](#probes)
9. [The light pen tool](#the-light-pen-tool)
10. [Known open questions](#known-open-questions)

## Scope

The crate is for the project's developers and nothing ships it. It is not
`no_std` and takes dependencies freely; `to7-tools` is the crate people install.
Every tool in it asks the same oracle, MAME's `to770` driver, a different
question: the corpus asks what one instruction does, the boot comparator asks
whether we run the monitor's boot the way MAME does, the video comparison asks
whether the sixteen kilobytes of video RAM agree at a cycle, and the probes ask
the hardware a question of our own. The oracle is not an authority (see
CLAUDE.md for the order of sources): it is what differential testing needs.

**Nothing in it computes an expected result.** The corpus is harvested, every
comparison is against a number MAME produced, and a bug in a generator can only
make a tool test a state nobody intended, never manufacture an expectation.

**It depends on `m6809` itself** for the opcode table, so the sweep covers
exactly the opcodes the dispatcher implements. That decides what is tested;
every expectation still comes from the trace.

## Reading and producing traces

**One parser serves both consumers.** The corpus pipeline pairs each line with
the next to recover an instruction's before-and-after state, and the boot
comparator walks a whole trace against one of ours. Two parsers would drift.
The number of scratch words is an argument and every one of them is required:
the corpus trace logs eight, the boot trace none (a memory error reaches a
register quickly enough), and a corpus trace whose `S4` went missing must stop
the run rather than produce cases with a shorter window nobody checked. A line
that carries the ` | ` separator and does not parse is an error, never a skip.

**A machine of ours produces a trace of MAME's shape.** `run::Trace` turns any
`Bus` into one line per executed instruction. MAME traces executed
instructions: an interrupt's vector fetch and a wait cycle produce no line, and
their cost shows up as a larger cycle delta before the next one. Emitting a line
for them would slip the two traces by one at the first interrupt and never
recover, with the comparator blaming the wrong instruction from then on.

**`Trace` takes a `System`, not a CPU and a bus.** A trace of a machine whose
peripherals never advanced would be a trace of a different machine, and the
steps that emit no line still tick it.

**`Watched` notes where an instruction went.** It records the last address read
and the last peripheral address touched. The first names the region of the map
that is missing when a value comes back wrong, since an instruction fetches its
opcode and operand first and reads its datum last. The second explains the
divergences that are not at the address they happen at: the monitor flips a
bank bit and the read that comes back wrong is several instructions later.
It delegates the three interrupt lines and the clock untouched; a wrapper that
swallowed either would be a trap for the tool that needs it. It is the example
CLAUDE.md names for interposing on the bus.

**A stalled run is called stuck.** A `CWAI` or `SYNC` that nothing will wake
would spin for ever burning wait cycles, so a million steps without a line ends
the run with `stalled` set. A TO7/70 frame is 20 000 cycles, so no real wake-up
reaches the limit.

## The corpus

The reasoning for the pipeline is in [corpus-from-mame.md](corpus-from-mame.md)
(design principles, memory layout, test-case architecture, coverage, lessons).
What follows is what the source comments used to carry and that document does
not.

**The generator owns its sampling.** `rng::SplitMix64` is sixteen lines frozen
in the crate, because regenerating the corpus from a seed must produce
byte-identical JSON in five years, and a crate's algorithm may change. Its
reference-vector test is what says so: if it ever changes, every committed
corpus stops being reproducible. `below` is a modulo with the bias that
implies; the corpus needs its draws varied and reproducible, not uniform, and
`n` is never more than a few dozen.

**The opcode list is derived, not written.** `catalog` reads the `m6809` tables,
so it cannot drift from the dispatcher. Groups follow the hand-written suite in
`crates/m6809/tests/`, so a failure points at a group someone already has a
mental model of. What an instruction does to memory is spelled out per mnemonic,
one line per set of mnemonics sharing an answer, because `TST` reads and never
writes, `INC` does both and `LEAX` names an address without touching it, and no
pattern in the names says so; the line is greppable the way the dispatcher is.

**Aliases are out of the sweep for a reason of their own.** A case is written as
assembly, `asm6809` emits the documented encoding for `NEG`, so a case for `$01`
would assemble to `$00` and test `$00` twice. A trace would not add anything
either: an alias is right exactly when it does what its twin does, and
`m6809`'s `tests/aliases.rs` compares the two over the whole input space.
Undocumented opcodes trap, so there is nothing to compare. The six interrupt
instructions are out by decision: the corpus tests nothing about interrupts and
the harness guarantees none is raised, `SWI` would vector into the monitor ROM,
and `CWAI` and `SYNC` wait for a line nothing asserts; `stack.rs` and
`interrupts.rs` cover them.

**A case is two traced lines.** `lds` to a twelve-byte frame and `rti` set the
whole machine, so there is no setup code whose correctness matters: if the `LDS`
were wrong the trace would say so and the case would still be valid, testing a
state nobody intended. `S` is the one register a frame cannot choose, since
after the `RTI` it is out among the frames, which is why `PSHS`, `PULS` and a
call carry a prologue that puts it back in the window; a `PSHS` from the frames
would write twelve bytes the corpus cannot see, through the frames of later
cases. `PULS CC` takes its `CC` from the window, and with `E` clear the
trampoline's `RTI` would pull three bytes instead of twelve, so it carries a
guard. `E`, `F` and `I` are in `CC_FLOOR` for the same reason, and `I` and `F`
because an interrupt between two traced lines would corrupt a case.

**Addresses are constructive.** A case chooses the target address first and
derives the register value and offset that reach it, and a test asserts that
every write in the whole sweep, prologues included, stays below the fixed
pointer. The two ways to be wrong are not symmetric: a read outside the window
holds a value the replay's `FlatBus` does not have and the case fails for no
reason, which is loud; a write outside the window is a change MAME made that
the corpus cannot record, which is silent. A word operand starts one address
lower than a byte operand, for the same reason. The carrier register is never
the index register, because the postbyte reads the index after the prologue has
run and one register cannot hold two values. `S` is never an index register in a
jump or a call, since the frame does not choose it and for `JSR` it is also the
stack.

**`PcRel8` is not in the first sweep's forms.** The program is in
`$6000-$6FFF` and the window at `$7000`, out of reach of a signed byte.
`indexed_ea.rs` covers the eight-bit decoding exhaustively, `PcRel16` walks the
same arithmetic, and `JMP` and `JSR` do cover the form because their target is a
landing in the code.

**A batch is a prediction confronted with the assembler.** The layout predicts
each case's length and the opcode it begins with, and `assemble` checks both
after the assembler has run. A wrong length would put every later case at the
wrong address and a wrong opcode would mean the sweep tested something else:
cheap to check, expensive to miss. A manifest is the one thing the generator
knows that the harvester cannot rediscover, because MAME's trace carries its own
disassembly text and not the instruction bytes. Generation clears the previous
run's files for the sweep it was asked for and no others, because `harvest`
reads every manifest in the directory and a run with fewer batches than the
last would silently mix the old cases in.

**The control sweep places its landings among other cases' code.** The offset
of a branch has to vary in sign and size, so a landing goes a random number of
blocks before or after its case rather than behind a filler, and no byte of the
program is there only to take up space. The exception is the trampoline after
`BRA`, `LBRA` and `JMP`, which is dead code for a correct CPU: it keeps the
fall-through address occupied so that the target can never be the fall-through
(a case where taken and not taken go to the same place cannot tell them apart),
and a CPU that falls through anyway lands somewhere unplanned and the harvest
says so. Where a landing ends up is known only after assembly and the assembler
has no expressions, so the batch is assembled twice. Frames live in a separate
`org`, which is what makes the second pass legitimate: the placeholders move no
code, and the second pass must come out with every symbol where it was and
every code byte as it was. The one byte that differs is the operand of a direct
`JMP` or `JSR`, which is the landing's low byte, and the comparison masks that
byte and nothing else. The generator is seeded with `seed ^ CONTROL_STREAM` so
the first sweep's batches regenerate byte for byte. The repair that brings a
landing within reach of a short branch terminates: a landing next to its case is
settled, nothing is ever inserted between the two, and every round settles at
least one violator.

**A discard fails the run.** The second trace line of a case must land on one of
its planned landings. That check is the only interrupt detector there is, since
a vector fetch produces no line, and it also catches a branch MAME took
somewhere nobody planned. The expected count is zero: the monitor never runs, so
the MC6846's timer is never armed and both PIAs' control registers stay at zero.
A manifest with no trace is an error, because a corpus quietly missing a batch
is worse than one that fails to build. Which way a control instruction went is
read from the trace, never from the generator, which decides where it could go.
A harvest that is missing a whole sweep names what it lacks, because writing the
corpus from it would delete the other sweep's files.

**The corpus is written by hand, line by line.** `serde_json`'s pretty printer
puts every array element on its own line, which turns forty cases into 2652
lines and the full corpus into more than half a million, and regeneration has to
produce a diff a human can read. So a case is seven lines and a state is one.
The risk is a writer that drifts from the struct; the round-trip test parses the
output back through `serde` and compares. `index.json` exists because the
replay test walks a tree: without it a file that went missing would stop being
replayed and the coverage would shrink in silence. `write_tree` removes only
what it owns, because an earlier version cleared the whole directory and
destroyed `DISAGREEMENTS.md` on the next harvest.

**Richness is measured, not argued.** Every other assertion in the pipeline is
about correctness, and the `CLR` incident lived where none of them looked: every
case was correct, every one would have passed, and they tested very little,
until a human read the last line of a trace. The shuffle that fixed it was
applied by reasoning, and `coverage` is the measurement that catches the next
accident of that shape. The bands are guards, not demands. The zero share sits
at nine times a uniform draw's because `CLR` writes zeros for a living (96 of
the corpus's cases), so the band catches a factor-of-two move. The drift between
the opening and closing fifth of a batch is the load-bearing figure: the
distinct-value count is taken over the whole corpus and every batch starts from
a freshly randomised window, so it stays near 253 even if every batch decays
completely. It is a difference of shares and not a ratio, since near zero the
ratio is unstable. The harvest fails when a band is left, because a warning
nobody reads is not a guard. The control equivalent is the per-path count: a
sweep in which `BHI` was never taken would be green and would test half of what
it claims. The count of zero bytes uses a sum and not a filter-and-count,
because clippy would send that to a `bytecount` dependency and one line of a
test tool does not justify one.

## The boot comparator

**The number is the progress meter.** It says how many instructions of the
monitor's boot we execute identically to MAME, and where it stops says what to
build next: if we diverge because the monitor read `$E7C3`, the MC6846 is what
is missing. The early record shows it. The stand-in machine of flat RAM reached
31 379 and stopped where the monitor flipped the video page through the
MC6846's port and read back a byte the other page held; the memory map with
both video pages reached 47 335 and stopped on a read of `$E7C8`, the system
PIA, scanning the keyboard; with the two PIAs it reached 312 287, 4.10 cycles
per instruction, and nothing diverged any more. That capture ends inside a delay
loop at `$F1C3` with 262 iterations to run, which is as much as the evidence
supports.

**The first instruction is nobody's.** MAME does not trace the first
instruction it executes once the debugger lets it go: the reset vector is
`$F98D` and the first line of a boot trace is `$F98F` with `B` already loaded.
Our side drops its first instruction too (`FIRST_UNTRACED`); without that the
traces are offset by one line from the start and every comparison after it is
meaningless. It is a fact about the capture, checked against a real trace.

**Cycle deltas, never absolute counts.** MAME's first traced line is at
`totalcycles = 6`, because it charged the reset sequence and `Cpu::reset`
charges nothing, so the two counters are offset by a constant for ever and
comparing them would report a divergence on every line. What must agree is the
difference between consecutive lines, and a test shifts every count on one side
by a constant and requires nothing to change. A line carries the state going
into its instruction, so the delta between line `i` and line `i+1` is what
instruction `i` cost, and the report names line `i`. The offset (`MAME_RESET_CHARGE`, four) matters only
for a window, which has to say where it sits; it went unnoticed for three
milestones because deltas do not need it. It is four and not the six on MAME's
first line because those six include the two cycles of the untraced `LDB #$60`,
and `boot_score.rs` measures the difference and asserts it.

**The comparator is a function over two iterators**, so it is tested with two
strings and no ROM. A reference that runs out is reported as such, because a
short reference must not read as a perfect score; the score is then a floor
bounded by the capture, not by the emulator.

**A mean cost below two cycles per instruction is impossible**, since no 6809
instruction is cheaper than two. The check costs one division, has no false
positives, and is the kind of thing nobody should have to remember to run by
hand. It caught a wrong unit in the documentation once.

**The hint stays silent unless it has something solid.** A wrong hint costs more
than none. Where a differing value was read from, named by the memory map,
points straight at the answer: a byte that came back wrong from the video
window is a banking problem, and one from `$E7C8` is a chip that is missing. A
peripheral access can be several instructions before the divergence, so the
whole context window is searched, and the hint is skipped when it would only
repeat the previous one. When the traces never disagreed there is nothing to
explain. The headline figure is on its own line, always spelled the same way,
so a build log can be grepped for it.

**A window is aligned by asserting, never by searching.** A capture from reset
does not scale, so a window of MAME's trace starts from a save state where the
last stopped, and our machine, which runs from reset in seconds and writes
nothing, discards its own lines until it reaches the window's start. It runs to
the window's cycle and then checks that the state there, `PC` and all eight
registers, is the state the window opens on. Searching for the state is the
obvious implementation and it is wrong, which was found out the hard way: the
monitor's delay loops re-enter with identical registers, so the state occurs
many times, and the search matched an occurrence a million cycles early, after
which the two machines ran the same loop in step and sixty-four thousand
instructions "matched" from a position that meant nothing. A cycle is unique and
a state is not. The cycle counters are therefore not part of `same_state`.

**The counter locates the window and the state identifies it.** MAME's counter
survives a state reload but comes back a few cycles adrift (four on a real
capture), so the tolerance is wide enough to absorb that and far too narrow to
reach a different pass through a loop. The drift is reported and never relied
on. The high-water mark stays on our clock read in MAME's units, since every
delta matched and the two elapsed the same, rather than inheriting the reload's
drift. The error for a window that cannot be aligned carries both whole trace
lines because that is the report, and boxing it would make each caller unwrap it
to print the one message it exists for.

**Gaps are refused.** A window proves something only if everything before it was
verified, and nothing in the capture mechanism enforces that, so a window
starting past `verified_through` is rejected; comparing anyway would let the two
traces re-converge on a score that means nothing. Starting before it is fine:
overlap costs a little time and proves the same thing twice. The record is
honest in the form *verified from reset through cycle N*, a pair of constants per
configuration, and `VERIFIED_THROUGH_CYCLE` moves forward only when a window
agrees all the way through. A capture shorter than the one a record came from
scores lower without anything being wrong, and `boot_score.rs` skips with a
message instead of failing; a real regression is two traces that disagree.

**The score history is not repeated per configuration.** The BASIC window past
the menu was taken to answer a question and not to raise a number: what does the
monitor wait on once the menu is up? The answer, recorded in
[verification.md](verification.md#boot-trace), is nothing observable.

**`boot_score.rs` and `video_ram.rs` skip rather than fail.** They need the ROMs
and the cartridge, which are not redistributable, and MAME's captures, which
are megabytes and regenerated. Failing would punish anyone cloning the
repository, and passing silently would let the score rot unnoticed on the
machines that do have them, so they say what is missing and where to put it. A
video match does not raise the boot record: that one means every instruction was
compared, this one means an end state agrees after a stretch nobody walked.

## Configurations

**A score belongs to a configuration.** The monitor hands over to whatever is in
the slot, so a boot with BASIC is a different program from one without, and the
instruction stream leaves the empty-slot one almost at once. Comparing a
cartridge run against an empty-slot trace produces a divergence that means
nothing, and writing its number into the empty slot's record would destroy a real
measurement. A held key is the same argument one step on: the monitor hands over
to BASIC in one boot and goes on scanning in the other. So the key belongs in
the name, in the sidecar and in the refusal. What it may not do is raise a boot
score: no score was taken with a key held.

**The sidecar is the only place the machine is recorded**, because MAME's trace
has nowhere to put it. It names the cartridge's file, length and bank count for
a message and carries an FNV-1a 64 digest of the image, which is what decides:
two different cartridges of the same size are the case a name and a length would
wave through. The digest is `to7-core`'s `Fnv1a`, the function that already
fingerprints the ROMs in a save state, and not a second copy; it is not a
security property, it defends against a forgotten image and not a forged one.
The sidecar sits beside the capture with `.config.json` appended, so it sorts
next to what it describes and cannot be mistaken for a capture.

**A missing sidecar is an empty slot with nothing held.** Every capture that
predates the sidecar was taken with an empty slot, because there was no way to
put anything in it, so reading it that way keeps those captures usable and still
refuses the comparison that matters: a run with a cartridge against one of them.
The held-key list defaults to empty for the same reason. The empty
configuration keeps its old file names, and every artefact is named through the
configuration so two cannot write over each other's.

**`RECORDS` has no derived values.** The two configurations are separate
constants and nothing computes one from the other. A score is raised only by a
run of its own configuration.

**A probe is the exception, and by argument.** The debugger script sets `PC`
before the first instruction, so the monitor never runs, and neither probe reads
`$0000-$3FFF`, so the slot cannot reach the result. There is no `--cartridge`,
sidecar or fingerprint on a probe's artefacts, and that is a fact about these
programs and not an exception to the rule.

## Driving MAME

The README has the debugger's quirks. These are the decisions that follow from
them.

**The capture is bounded by `gtime`, and a capture is identified by the cycle it
ends at.** A cycle bound would be better, and MAME 0.281 will not give one:
`go totalcycles>=N` and `go pc==N` abort the command outright (any condition
containing `=` does), `go totalcycles>N` parses and never fires, and `step N`
single-steps at some six hundred instructions a second, nine minutes for the boot
capture. `gtime`'s unit is not one the project can justify (500 produces a
capture ending at 1 280 008 cycles, not 500 000), so the argument is named after
the command and not after a unit, and the trace's last line is the identity.
`trace_file` is written in verbatim and an absolute path is what makes a capture
reproducible from any directory, since MAME resolves it against its own.

**A window starts from a save state and not from a breakpoint.** A capture from
reset does not scale: the monitor spends its time in two-instruction delay loops,
`noloop` is mandatory and every repetition goes to disk. `go` takes an address
and not a condition; a `totalcycles` breakpoint condition counts in a unit of its
own (`bp F1C3,totalcycles>1280008` armed at CPU cycle 19 400 119, some fifteen
times past its threshold), and an unpinned unit is what the project refuses to
build on; and an unconditional breakpoint cannot reach the mark, because the last
85% of the first capture visits fifty distinct addresses, all first executed by
cycle 228 118. A save state makes the starting point exactly reproducible and it
composes, a window's end being the next window's start. MAME's cycle counter
survives the reload, so a window's cycles read on the same timeline.

**The runner kills MAME.** MAME does not exit after a state command: the script's
`quit` is ignored, the machine sits stopped at the debugger prompt, and because
emulated time no longer advances `-seconds_to_run` can never fire either. Both
were tried. So each run is stopped once it has produced what it was for, which
affects nothing that is captured, since `gtime` and `trace off` decide that and
`traceflush` has written it. The kill goes to the process group, because
`$MAME` is usually a shell wrapper and killing the wrapper leaves the emulator
running at full speed; that happened, went unnoticed for eleven minutes and made
every measurement taken meanwhile slower than it should have been.

**Scripts are generated, never edited, and carry their own comments.** The text
in a generated script is output, not source commentary, and is left as it is.

**Every literal in a script carries its `0x` base.** The debugger's right-hand
side is an expression: `b@607C = CC` stores the condition code register, and
`0B` reads as a binary prefix with no digits, which is zero. Both failed
silently; `0x` settles the class and not the two members tripped over, and the
probes use the same rule.

**A runaway `PC` is stopped by a watchpoint.** Unmapped memory reads `$FF`, which
disassembles as `STU $FFFF`, so a stray `PC` walks on for ever. A read
watchpoint outside base RAM stops it, and its message carries `wpaddr` as well
as `curpc`, because which address was touched tells a false positive from a real
runaway. MAME's MC6809E reads `$FFFF` in its internal cycles, found by a
runaway watchpoint over `$A000-$FFFF` firing on the first four-cycle instruction
of a batch with the `PC` exactly where it should be. The address is excluded;
`$FFFE` is still watched. It costs nothing, since the corpus compares registers,
scratch and cycles and not bus accesses.

## The screen

**Video RAM is a cheap check on everything.** Every byte of it is the product of
the memory map, the page switching, the MC6846's port, both PIAs and every
instruction that ran, so comparing sixteen kilobytes at a cycle is a dense check
on all of it, instead of the hundreds of megabytes of trace the same stretch
would cost, most of it delay loops.

**The bytes and the picture are two questions.** The bytes are compared
mechanically and `compare` says how many differ and where. How they become a
picture is `to7_core::video`, checked by unit tests on the encoding and by a
human looking at a PNG. Merging them would hide which half is wrong: a bad nibble
order and a bad screen look identical if only a rendered image is compared.

**The capture cycle is found, not guessed.** The verified window ends deep in the
monitor's initialisation and nothing says whether anything has been drawn by
then. `settle` runs our machine alone, with no MAME and no trace, and reports
when video RAM stops changing, so the cycle is chosen before a MAME run and not
discovered to be wrong after one.

**The script writes to an I/O register, deliberately.** Only one 8 KB page is
visible in the window at `$4000-$5FFF`, so it forces bit 0 of the MC6846's port
either way and saves twice, which also labels the two dumps. That is safe
because the run is over: `gtime` has stopped the machine and the script quits.
Everything that could be read before the perturbation is read before it; the
MC6846's registers and the gate array's are dumped first, so the port's real
value survives. The cycle is recorded after the dumps, by a one-line trace
around a single `step`: the `step` executes an instruction, an instruction can
write to video RAM, and taken first it would leave the dumps one instruction past
the cycle they claim. Poking the port costs no cycles. Nothing in the script is
conditional, because a condition containing `=` aborts a MAME script.

**The beam dump is the only external check on the frame clock's phase.** The
geometry (64 cycles a line, 312 lines, the two `INIT` edges) is arithmetic and
is tested as arithmetic. Whether our frame starts where MAME's does is a
different question: our origin is the CPU's reset and MAME's is its screen's
vertical blank, and nothing makes the two coincide by construction. The answer
is a search and not a subtraction. `count` is `line * 320 + column * 8` with 64
columns to a line, so it falls by 184 at every line boundary, and it runs past
100 000 while the chip reports sixteen bits, so the high byte is truncated and
the value cannot be turned back into a position: a difference of one cycle can
read as 184 pixels or as 53 768. The tool asks the question that has an answer,
how far our clock would have to move for all four registers to read what MAME's
read, and searches one line either way: enough for a phase error and not enough
to find a coincidence, since the four bytes carry the line, the column and two
flags. The MC6846 dump is a cross-check, because the port drives the video page
and the border; it is read with `peek`, since MAME's debugger dumps with side
effects off and reading the chip's counter can acknowledge its timer, and
through the machine so that the port's input pins are the ones it drives.

**A capture with a key held is anchored.** The key is a hand on MAME's side and
a field on ours, so the two runs reach the same state at different times; MAME's
debugger window also takes the focus at startup, so the machine window may not
receive the key until somebody clicks it. Both are the keyboard probe's problem
and take its answer: put the waiting outside the measurement. The script breaks
on an address the machine only reaches once the key has been seen, records the
cycle it got there, and runs a fixed stretch further; our tool runs to the same
address and the same distance. Whenever the human pressed the key, both sides
dump the same distance past the same event. The anchor is read from beside the
dumps and not from the comparison's command line, since two halves that
disagreed about it would produce two screens from different places and no
complaint. The ceiling on the wait means a run nobody pressed a key in ends at
it, dumps the monitor's own screen and is caught by the comparison. The beam and
the MC6846's timer are functions of the absolute cycle and an anchored pair is
at two different absolute cycles by construction, so they are not compared there
and the tool says so. A half-anchored capture is refused rather than treated as
the other kind. Holding the key from the reset sidesteps synchronisation on the
other machine: a key that was always down needs no timing.

**Dumps live apart per configuration.** The empty slot keeps the base directory,
so earlier captures stay where they are, a cartridge gets a subdirectory, and
the sidecar catches a directory copied by hand.

**Our run stops at or after the target**, on an instruction boundary, as MAME's
own break does: instructions are indivisible, so both machines stop on the
boundary after the last instruction that started before the mark. Landing
exactly on the recorded cycle is itself a check when the capture is not anchored.

## Probes

**A probe is a question of our own.** Until the facility, the guest was always
the monitor and all that could be done was watch what it happens to do. A probe
is our own program, assembled by `asm6809`, loaded into both emulators by the
`b@` and `do pc =` machinery the corpus already uses, asking the hardware
something we chose. The facility is the point, and not any one measurement: the
keyboard matrix, the MC6846's timer modes and the cassette are measurable this
way instead of taken on trust from MAME's source.

**The comparison is exact because both sides run the same instructions.** They
sample at the same points in the program, so we are not measuring an edge
against a clock we hold; we are comparing two runs of one program. A polling
loop of eight cycles does not give an eight-cycle-fuzzy answer. If the two
agree every recorded byte is identical, and any difference at all is a real
difference in the machine. The loop's resolution bounds only the intervals a run
reports in cycles, a separate and weaker claim, which the report makes
separately: the intervals carry the probe's latency, which cancels in the
difference between two samples.

**What the two `INIT` probes cannot see.** `Position::count` and the register's
`init` bit are both computed from `gpl = cycle - INIT_FALLS`, so the absolute
position of `INIT_FALLS` in the frame cancels: no program inside the machine can
measure it against the vertical blank, because everything it can read is already
measured from it. That phase is pinned by the beam registers in a video capture
(`to7_core::frame::MAME_PHASE`). What they do measure is the distance between
the two edges, the frame period over several frames, and the inversion between
the wire and the register bit, which `frame`'s docs call out as reading like a
bug: `init-edges` sees the register's threshold and `firq-edges` sees the wire's
edges, and if the inversion is right they land on the same two instants.

**The buffer starts from `FILL` on both sides.** A byte-for-byte comparison has
to begin from the same bytes. The RAM both machines power on holding is `$FF`,
but that is itself transcribed from MAME and not measured, and leaning on it
would let a disagreement about power-on read as one about the beam. The fill is
neither `$00` nor `$FF`, so a byte still holding it plainly was not written.

**The FIRQ probe rests on a RAM indirection that is checked.** The monitor's
FIRQ vector in ROM points at `JMP [$6023]`, a jump through base RAM, which is
what makes an interrupt probe possible: the vector table is in ROM and neither
MAME's debugger nor `to7-core` can write to it. Were the ROM without the
indirection the interrupt would go somewhere in the monitor and look like a
broken probe and not a wrong assumption, so the indirection is checked and not
assumed, and a synthetic monitor in the tests holds exactly that instruction.
The other probes write nothing at `$6023`, so one probe's result cannot depend on
another's leftover vector.

**`gtime` goes last in a probe's script.** `go` and `gtime` both block and the
lines after them run when the machine stops, so at the top `gtime` would run the
monitor for its whole duration before `do pc =` set the entry point: a script
that looks right and measures nothing. At the end it reads as "run, but not for
ever", and if it returns the program never reached its spin, the `quit` after it
leaves no dump behind and the runner fails loudly. The cycle the dump was taken
at comes from a whole-run trace the breakpoint flushes, since `save` works inside
a breakpoint action but `step` does not: a script that starts a trace and steps
once from inside the action, as the video script does, produces an empty file.
It stays small because MAME's trace collapses loops, and a probe is mostly loop.

**The keyboard probe is a human on MAME's side.** Every other probe passes
`-nothrottle`, but a key is a hand, and emulated time at full speed would be over
before it reached the keyboard. So the throttle and the video window stay on, a
window nobody can see cannot be typed into, and the script says which key to
hold. The ceiling outlasts the program's own twenty-odd second timeout, so a run
nobody pressed a key in ends at the spin and says so and is not killed with no
dump. Ours needs none of that: the key is down from the first instruction. The
property the whole comparison rests on is that when the key arrives changes
nothing about what is recorded, which a late-key run on our machine proves: the
program records nothing until a key is down, so both buffers begin at the same
place however long they waited. Four keys exercise four rows: `1`, because the
monitor's menu wants it, `E` for a letter, and `N` and `Shift` at opposite ends
of the matrix, rows 7 and 0, which is where an inversion transcribed backwards
swaps exactly those two. The program records selections and not row numbers,
because the inversion between them is one of the things measured, and the row is
derived (`7 - select`), not measured. `measure` reads the bytes and knows
nothing of the table; the table is then brought alongside, and MAME's buffer is
read as well, because ours can only agree with a table it was built from and a
report that read only ours would be checking the crate against itself. The row,
the bit and the polarity are reported as three claims, since two agreeing is not
the table being right. The idle value is whatever most selections agree on, so
no polarity is assumed, and four scans of one held key must be four identical
scans or the reading is poisoned by a bounce, a latched row or a peripheral
answering differently the second time.

**The cassette probe measures a signal.** The tape is built from the block format
and not committed (a real one would be somebody's copyright), and the payload
does not matter, but the shape does: MAME's loader looks for `$FF $01 $3C $00` at
the head of the file, which is why the first block is a start block with filler
in front, and the filler is short because the loader re-emits exactly the filler
it skipped, so two bytes put the first real block within reach of the 256
samples. A sample is eight to a bit, and the loop is 138 cycles against a bit of
1111, so the ratio is 8.05 and not 8: a period that divided the bit exactly would
put every sample at one phase and could sit on an edge for the whole run. The
buffer's unit is a byte of eight samples because that is what the program can
store. The comparison is by sample, since a byte straddles eight and one
misplaced edge would spoil two bytes and read as a six percent disagreement when
it is a one-sample one.

**The cassette tolerance is a guard around MAME's edges.** Two samples, 276
cycles or a quarter of a bit. Two demodulators looking at one tape cannot put
every edge in the same place: ours counts the ideal square wave's transitions in
the window analytically, MAME's counts sign changes in forty resampled points of
a wave that was itself written onto a sample grid, and near the threshold both
wobble. A level that disagrees anywhere else, a bit read as the wrong value or an
edge missing, is not tolerated. The guard is drawn around MAME's edges and not
ours, which is the difference between a tolerance and a blindfold: one sample of
ours flipped in the middle of a run makes two edges of its own, and a guard that
counted them would excuse the very thing it looks for. It is a tolerance and not
a declared divergence because it is not a fixed difference; every entry of
`KNOWN_DIVERGENCES` says what ours is minus MAME's, and an edge that may fall
either way is a resolution.

**Finding and deciding are kept apart.** A divergence from MAME that has been
looked at goes in `KNOWN_DIVERGENCES`, as the corpus's goes in
`corpus/DISAGREEMENTS.md`. An entry is not a pass: it names one byte of every
sample and exactly what ours must be relative to MAME's, the count of bytes it
accounts for is exact, every other byte is still compared, and a divergence that
moves, spreads or goes away fails again. The one entry is the `firq-edges` beam
low half, forty counts, five cycles, behind MAME's on every interrupt; its `why`
is in the table. It is not a misplaced edge because the intervals agree, and
moving a constant in `frame.rs` to absorb it would be worse than leaving it,
because nobody would question the constant again.

**The source and the Rust agree, and tests say so.** The timeout in the assembly
and the wait the runner promises, the count in the assembly and the count in
Rust, and the buffer and the program's own bytes never overlapping are each two
claims about one thing, and each has a test where they meet. A source that
stopped assembling would otherwise be noticed only by someone with the ROMs.

## The light pen tool

**It is a tool and not a test.** The pen's arithmetic is `to7-core`'s and is
tested there. What a unit test cannot assert is what the monitor's ROM does when
a pen is pointed at it: nobody here wrote that code and nothing documents it, so
the only way to find out is to run it and look. The tool runs to the menu, aims
the pen, keeps running and reports what changed.

**It compares nothing against MAME**, and the report says so. It is an
observation of our own machine, and the one thing it can say is whether the
monitor's routine reacted; reading it as agreement with a real TO7/70 would be
reading it as something nobody checked.

**The first question is whether the monitor armed the pen.** `gatearray_w` sets
`m_lightpen` only when the program writes bit 0 of `$E7E4`; until something does,
the pen cannot pulse and the counter answers from the beam. So the report starts
with every write to `$E7E4` and every read of the four gate array registers, and
only then asks whether the screen changed.

**Reading `$60D2` back is the one check that goes through the real routine.**
`TO7_LIGHTPEN_DECAL` is 17 and `thomson.cpp` says it is stored in `$60D2`; the
monitor writes its default there during the boot and its calibration routine
overwrites it with what the pen it just measured says. `lightpen_menu.rs` boots
with BASIC in the slot, points the pen at the menu's second entry, lets the
routine draw its target, points at that and requires 17: the same 17 arrived at
from the other side. The sweep in `to7_core::lightpen`'s tests checks our
formula against itself and cannot see an off-by-one that this does. The 17 is a
constant read from MAME's source and confirmed by a ROM, which is a weaker thing
than a byte-for-byte comparison of two running machines, and the verification
document says so.

**A sequence of moves and not a single aim.** Selecting the menu's second entry
takes the pen on the entry's box, and seeing what the program behind it does with
the pen takes the pen somewhere else afterwards. Everything after the boot is
counted together, since the boot's own writes to video RAM would drown it. A
point off the picture is refused and not clamped: aiming at the border is a
thing a pen can do and `to7-core` calls it aiming at nothing, but `--at 400,300`
becoming the bottom-right corner would be the tool guessing.

## Known open questions

- **The five-cycle `firq-edges` divergence** is the instruction-boundary
  catch-up of `to7-core`'s clock, declared and not closed. A finer model would
  remove it; see [to7-core.md](to7-core.md#the-clock). Until then
  `KNOWN_DIVERGENCES` holds its exact shape.
- **Why MAME charges four cycles for the reset** (`MAME_RESET_CHARGE`) is not
  known; the offset is measured, and `boot_score.rs` asserts it.
- **Regenerating the corpus is slow** because the debugger script pokes the
  program in one `b@` line at a time. MAME's `load` command could turn them into
  one; see the open work in [corpus-from-mame.md](corpus-from-mame.md#open-work).
