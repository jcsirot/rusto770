# to7-tools: design notes

Design decisions behind the `to7-tools` crate, the approximations it makes and
the questions it leaves open. The source comments say what the code does; this
document says why it is shaped that way. How each converter was checked is in
[verification.md](verification.md). The cassette signal, the `.k7` layout and
BASIC on tape are in [cassette.md](cassette.md): this document does not repeat
them.

## Contents

1. [Scope](#scope)
2. [wav-to-k7](#wav-to-k7)
3. [k7-to-bas](#k7-to-bas)
4. [bas-to-k7](#bas-to-k7)
5. [img-to-k7](#img-to-k7)
6. [The end-to-end tests](#the-end-to-end-tests)
7. [Known open questions](#known-open-questions)

## Scope

`to7-tools` is the crate for people who use the emulator: the converters
between what the TO7/70 kept on a cassette and the files of today. It ships
beside the emulator, so a dependency taken here ends up in a user's download.

**Each module is the decisions, and `main.rs` is the plumbing.** A module
decides what goes where (which file a program becomes, what name a tape
carries, which colours a group of pixels gets); the binary reads and writes the
files. That keeps the decisions testable without a filesystem. The exception is
`wav::read`, which is the one place a path is opened inside a module, because
the container is `hound`'s and a test wants to go through a real file.

**The format work is not here.** Tokenising, listing, the block layout and the
`.k7` parser are `to7-files`; the machine is `to7-core`. This crate does not
know how a block is checksummed, and the machine it is built beside has never
heard of a `.wav`.

**None of the project's own test tooling is here.** The MAME corpus, the boot
comparison and the probes are `to7-dev-tools`. A converter that needed the
comparator would drag MAME's oracle into a user's build.

## wav-to-k7

**The demodulator is the machine's own rule, not a better one.** The samples
are reduced to transitions, and a point is high if the window starting there
holds at least 13 of them: the rule `to7_core::cassette` applies to the signal
it plays. A tape this decodes is therefore a tape the emulator's reader agrees
with. A cleverer detector would decode recordings the machine could not read,
which is a different tool.

**A hysteresis band keeps noise from counting as a crossing.** A sample has to
leave a band of an eighth of the peak on either side of zero and land on the
other side to count. A clean recording is unaffected; a noisy one does not
double its crossings. Only the durations between transitions carry anything, so
the polarity of the recording chain does not matter.

**Only the first channel is read, and float samples are scaled to 16 bits.** The
decoder needs a sign and a band, not precision.

**The sampling points were measured, not derived.** The demodulation window
looks forward and is wider than a bit, so a demodulated edge does not sit where
its bit begins, and the error depends on the bits either side. Reasoning that
out was set aside. Instead each byte is timed from its falling edge plus
`START_OFFSET` (38 hundredths of a bit), every data bit is read a whole bit
after the one before, and each reading is the majority of three, a twentieth of
a bit apart. The evidence for the offset is in [verification.md](verification.md#converters).

**Three votes, not one.** One reading is enough on a clean recording at 44.1 kHz
and above. At lower rates a transition is placed only to within half a sample,
and a window whose count sits at the threshold can go either way; two
neighbours outvote it.

**A byte is timed from its own start bit.** The writer's bits are not exactly
1/900 s: the monitor reloads the MC6846's timer for 111 µs (ten half-periods
for a 0) and 79 µs (fourteen for a 1), which gives 1 110 µs and 1 106 µs
against 1 111.1 µs. Over the nine bits after a start bit that drifts by at most
a fortieth of a bit, and the next byte starts the clock again.

**A frame that fails is dropped and the search resumes just after the false
start.** The stop bit must read high. A recording that ends inside a byte
discards it, since its falling level is the signal stopping and not a start
bit.

**Time is kept in units of 1/900 of a sample.** A bit is 1/900 s, so it is
exactly `rate` units whatever the sample rate, and every other duration is an
integer multiple of something exact. No floats, so the decode is reproducible.

**The sample rate is the recording's own.** Anything that can hold the 6.3 kHz
tone works. 11 025 Hz cannot (its Nyquist limit is 5.5 kHz) and is not in the
tested rates for that reason.

**The `.k7` is written before it is parsed.** A recording that decodes into
something the parser refuses is the case where the bytes are most worth
looking at. The command lists the blocks (names, sizes, checksums and a hex
dump) so what the writer put on the tape can be read.

## k7-to-bas

**One program is one file, several are one file each.** With one program the
output is the path asked for, or the tape's name with `.bas`. With several, each
is named after the program as the tape names it, in the directory asked for or
beside the tape. A repeated name gets `-2`, `-3` in tape order, so one program
never overwrites another.

**A program that cannot be listed is reported and skipped; the others are
listed all the same.** Protected programs, programs saved as text and
non-BASIC files are in that group. The command fails only if nothing could be
written.

**A damaged dump is listed, with warnings.** A block whose checksum does not
match would make BASIC refuse the program, and its data may be wrong, but the
listing is still what the person came for. The same goes for a tape cut short
and for a header length that disagrees with the program. The warnings say so.

**Names on the tape become file names by a fixed rule.** Letters, digits, `-`
and `_` are kept and anything else becomes `_`, with `PROGRAM` for a blank name.
A name taken from the tape is untrusted input to a filesystem.

## bas-to-k7

**The tool decides only the name.** The text is stored as typing it would store
it, and the blocks are written as `SAVE` writes them: both are `to7_files::basic`.

**A name given with `--name` is used as it is, or refused.** It must fit the
eight characters of a start block and hold only printable ASCII. Silently
truncating or rewriting a name the person chose would leave them typing a name
the tape does not carry. A name taken from the file is cleaned up instead:
upper case, anything but letters and digits made `_`, cut to eight, `PROGRAM`
if nothing is left.

**The same rule names a picture's tape.** It is the same field on the tape and
the same string the person types at the prompt.

## img-to-k7

The converter has three steps, each losing something the next cannot get back:
`fitted` crops and scales, `encode_picture` encodes and dithers, `tape` wraps
the pages with a loader. The signal, the `.k7` and the binary file format are
[cassette.md](cassette.md)'s.

**The constraint is the byte, not the palette.** Eight pixels across share one
byte of each video page, and that byte holds two colours between them, with a
*forme* bit per pixel choosing. `to7_core::video::gpl` is the encoding, read
out of MAME, and `couleur_byte` is its inverse. A group is therefore its own
small problem: which two of sixteen colours, and which pixel takes which.

**The pair is found by exhaustive search.** Sixteen colours make 256 pairs, few
enough to try them all. An exhaustive search has no heuristic to tune and
cannot be subtly wrong, which a cleverer one could be. Distance is the squared
RGB distance.

**The dithering is inside the group.** Floyd and Steinberg's fractions (7/16 to
the right, then 3/16, 5/16 and 1/16 on the line below) hand each pixel's error
on to the pixels not yet decided, walked in reading order; fractions that fall
off an edge are dropped. The error is diffused *after* the pair is chosen, so
the error being spread is the one the machine will really make. Dithering the
picture first and encoding afterwards makes groups of three, four, five colours
(6 812 groups of 8 000 on one test picture), most of which the encoder must
then throw away, and that shows as a grain the screen never asked for. The cost
of the chosen design is the usual one: sharpness.

**An even area of a colour the palette lacks is carried by two that it has.**
On its own the pair search is idle on such an area, since its eight pixels are
alike and land on one entry; the diffusion is what wakes it up.

**The pair is read back through the machine's own encoding.** After choosing a
couleur byte, the two colours it shows are obtained from `gpl`, not kept
alongside the search, so the encoder and the screen cannot disagree about what a
byte means.

**The picture fills the screen and is not stretched.** It is cropped from the
middle to the screen's shape and then scaled: a picture the machine cannot show
whole is shown truthfully rather than distorted, and the cut is centred because
a photograph's subject usually is. The comparison of shapes is a
cross-multiplication in 64 bits so it is exact whatever the size. Scaling is
Lanczos3: it runs once on one picture, and the sixteen colours downstream lose
enough on their own.

**The screen is 320 by 200 square pixels**, which is what `to7-desktop` draws.
A television of the period spread the same picture over a 4:3 tube and made it
a little tall. That is the machine's doing, and the frontend is the only place
it could be answered.

**A loader is needed because the two pages share an address.** The window at
`$4000` shows the *forme* page or the *couleur* one, and bit 0 of the MC6846's
port says which. Nothing runs between one tape segment and the next to turn the
page over, so a tape cannot fill both by itself. The loader copies each page
into the window in turn, then loops for ever: returning to BASIC would print
`OK` across the picture. It reads and writes the port rather than writing it,
because the port drives more than the page (the border colour goes with it).

**The loader is assembled from source when a picture is converted**, with
`asm6809` called at run time, rather than kept as bytes, so the instructions
stay readable. The addresses come from the constants, so moving `LOAD` moves the
`org`, both sources and the tape's header together.

**The picture is one segment.** `SAVEM` writes one, and so does this. `LOADM`
reads several (a commercial tape was seen to load nine, see
[cassette.md](cassette.md)), but one is all a picture needs.

**The load address `$6800` was measured.** It sits above `$65FB`, the highest
byte BASIC and the ROM were seen to use for themselves while `LOADM` runs; a
loader below that is overwritten as it arrives, a few bytes at a time. See
[verification.md](verification.md#converters).

## The end-to-end tests

The integration tests in `tests/` drive a real machine through BASIC, because
every lower-level test of a tape stops short of the one thing that matters:
that the ROM's own routine can read what the tool produced, and that the tool's
output is what the ROM's writer produces.

**Nothing is simulated on the way.** `cassette_load.rs` builds a signal from
blocks, and the monitor's routine at `$F15C` demodulates it off bit 7 of the
MC6846's port. The layout used was read off a recording of `SAVE` on a real
TO7/70 ROM set, decoded with `wav-to-k7`. The fixture of a program BASIC saved
itself proves the reader against the machine's own writer, where the synthetic
tapes prove it against the format as understood.

**Ten filler bytes before each block.** That is what `SAVE` writes, and the
number matters: BASIC's reader at `$3AAB` wants five consecutive `$FF` before it
looks for the `$01 $3C` marker, restarting its count at any other byte. A tape
with four never synchronises.

**`cassette_save.rs` checks halfway along as well as at the end.** A round trip
through our own encoder alone proves nothing, since two matching mistakes
cancel. The tape's own bytes are compared with the memory they came from, and
the tape that goes back into the second machine is rebuilt from the parsed file
rather than replayed from the recorded bits. The comparison covers the
program's own length, read off the linked list BASIC stores it as: what lies
past a program belongs to nobody (`$FF` on a machine that just started, a
terminator `LOAD` wrote on one that just loaded).

**`picture_load.rs` types `LOADM` and `EXEC` apart** rather than `LOADM"NAME",,R`.
`,,R` is what a user types, but it runs the loader straight after the load, and
then a failure could be either. Typed apart, the load is asserted on its own
before `EXEC` runs it, so a broken load and a broken loader fail differently.
`EXEC`'s jump was checked against a witness program before the test was
written. The test costs about 225 million cycles (near four minutes of machine
time on a real cassette): thirty seconds in a debug build. It is the only test
that can fail on the loader itself.

**Tests skip when the ROMs are not there.** The BASIC cartridge and the
monitor are not redistributable and are not in the repository, so a test that
wants them skips with a message rather than fails.

**The harness holds `1` from reset.** That is the key the monitor's menu wants
and a held key needs no timing, the same trick `to7-dev-tools`' video captures
use. It types itself a few times before it is let go, so the first thing typed
is an `Enter` to clear the line. A shifted legend is two keys down at once,
since the keyboard is a matrix and the machine sees keys, not characters.

## Known open questions

None. The source comments left no question open.
