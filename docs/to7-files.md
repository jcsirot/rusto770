# to7-files: design notes

Design decisions behind the `to7-files` crate and the questions it leaves open.
The source comments say what the code does; this document says why it is shaped
that way. How each part was checked is in [verification.md](verification.md).
The `.k7` layout, the cassette signal and the BASIC and binary file formats are
in [cassette.md](cassette.md), and the save-state file layout, field by field,
is in [savestate.md](savestate.md); neither is repeated here.

## Contents

1. [Scope](#scope)
2. [The romset](#the-romset)
3. [Cartridge images](#cartridge-images)
4. [The `.k7` parser](#the-k7-parser)
5. [BASIC programs](#basic-programs)
6. [Binary files](#binary-files)
7. [Screenshots](#screenshots)
8. [Save states](#save-states)
9. [Known open questions](#known-open-questions)

## Scope

**This is a crate and not a module of `to7-core`, nor of a tool crate.**
`to7-core` opens no files: a machine that could only be built from a path could
not be tested. It takes its ROMs, its cartridge and its cassette as bytes or as
a `Tape`, and something else has to produce them. That was `to7-tools` while it
was the only caller. `to7-desktop` needs the same two ROMs, the same `.m7`
images, the same PNG and the same save-state file, and reading files is neither
the machine's job nor a tool's speciality. So the reader lives here, where both
can reach it and neither owns it, and it must not be duplicated or move into
`to7-core`.

**The crate has no opinion of its own about what is legal.** A romset entry is
the length `to7-core` declares; an image is a cartridge exactly when
`Cartridge::load` says so. A file refused here would be refused by the machine
too, and the crate's addition is the path in the message.

**The division with `to7-core` is the same everywhere.** The file format is this
crate's and the signal or state it becomes is `to7-core`'s: the `.k7` and the
tape, the save-state header and the snapshot. The parser has never heard of a
microsecond and the machine has never heard of a block.

**Dependencies are the file formats'.** `zip` (with `flate2` behind it, because
a romset's entries are deflated), `png` and `postcard`, plus `to7-core`. Each is
there because a format that has nothing to do with a 6809 does not belong next
to one, however small the subset needed.

- **`zip` is on 9.x**: every 7.x has been yanked, and 9 wants Rust 1.88. It is
  taken for decompression only, with `flate2`'s `rust_backend` (miniz_oxide) so
  that nothing needs a C toolchain.
- **`png` replaced a PNG writer written by hand.** The hand-written one was
  reverted: an emulator is complex enough without sixty lines of PNG plumbing
  beside it, and nothing about a sixteen-colour indexed image is this
  project's problem.
- **`postcard` is the serialization format `to7-core` deliberately lacks.** It is
  compact (a byte is a byte, an integer a varint), driven by serde, so nothing
  here restates a field list the machine already owns, and it is not
  self-describing, which is why the save-state header carries a version.
- **`m6809` is a dev-dependency** so the save-state tests can turn the cassette
  motor on through the PIA as a program would.

## The romset

**The entry names are MAME's, unchanged**, so a romset zip can be used exactly as
it comes. The reader asks for the two entries by name and checks each one's
length against what `to7-core` declares.

**A missing entry lists what the archive does hold.** The listing is only there to
help: a name that does not decode is left out of it rather than allowed to
replace the error that matters, which is the missing entry.

## Cartridge images

**An image is checked when it is read.** The check is `to7-core`'s, but it is
better made here, where the path is still at hand and can be in the message.
`Image::cartridge` can therefore never fail.

**The path is not part of an image's identity.** It is kept because MAME needs it
on its command line; the same image under two names is the same cartridge.

## The `.k7` parser

**A `.k7` is not a recording.** In MAME's words it is "the stream of bytes
returned by the BIOS cassette routine": the tape already demodulated and
de-framed, which is why every Thomson emulator can trade them. Turning the
stream back into a signal is `to7_core::cassette`'s job; the parser says what
the stream is and refuses one that is broken.

**The block layout is MAME's `to7_k7_load`, in `src/lib/formats/thom_cas.cpp`.**
That function reads a type byte, a size, `size + 1` bytes after the header (the
data and the checksum), and the start block's fields at the offsets the parser
uses.

**The checksum rule is BASIC 1.0's and not MAME's.** MAME does not check a
checksum on a TO7 at all: its loader is deliberately laxist. The rule was read
out of the program that does check it, BASIC 1.0's block reader at `$3AA7`
(disassembled from `basic.m7`): the checksum is the low byte of type + size +
every data byte, compared for equality. It is not the MO5's rule, where the
whole block sums to zero, and it would have been tempting to carry that over
from MAME's `mo5_k5_load`. The listing is in [cassette.md](cassette.md#checksum).

**The start block is twenty bytes long, not thirteen.** Thirteen is what the
named fields fill; twenty is what BASIC 1.0's `SAVE` writes, read off a
recording of it. The same recording settles the mode byte, which MAME's loader
labels the other way round: a tokenised program, the ordinary `SAVE"NAME"`,
carries `$00`. What the other values mean is not established, and the parser
interprets none of them: the type and the mode are kept as the bytes, because a
tape may carry anything and the parser is not the place to refuse it.

**The names are the whole directory.** There is no catalogue on a tape and no way
to seek: `LOAD"NAME"` and `SKIPF"NAME"` read block after block and compare each
start block's name with the one asked for. A parser that returned a flat byte
stream would leave nothing to compare against, hence `K7::programs`, in tape
order, which is the order a reader meets them in.

**Tolerance follows what a real reader rides over.** A `.k7` is a dump of a tape,
and dumps of real tapes carry the tape's defects. Bytes before the first filler
or block are skipped and counted; a filler byte with at least five bits set —
MAME's rule — is taken for filler and goes back on the tape as a true `$FF`,
which is what BASIC's reader needs, since it waits for five consecutive ones; a
last program with no end block is kept, because a dump can stop part-way
through a program and the ones before it are whole. The marker's `$01` has one
bit set and is never taken for filler.

**A checksum mismatch is not an error.** The block goes on the tape exactly as the
file has it, checksum byte included, and the machine's own reader decides:
BASIC reports `?IO Error`, as it would for the same tape on the real machine.
`Block::is_intact` says which blocks those are.

**Bytes that are not a block are kept, not refused and not dropped.** A
commercial tape is very often a short binary file followed by the whole game in
a format only that loader knows. Its reader calls the monitor's `$E803` like
everyone else, so the dump holds its bytes; what it does not hold is anything
that looks like `$01 $3C`. A parser that stopped at the first thing it did not
recognise would throw the program away, and there is no other way to read such a
tape. The result is `K7::raw`, and the rules for where a run ends are MAME's, in
[cassette.md](cassette.md#raw-runs). What the parser keeps of them:

- **`$01 $3D $00` and `$01 $57 $49` get `SPECIAL_SYNC_BITS` of ones in front.**
  MAME's comment names Infogrames, and `$01 $57 $49` is what the tape in the
  example uses. `$01 $3D $00` is there because MAME has it and nothing here can
  say which tape it came from. A reader that finds its own rhythm needs a run
  of ones to find it in, and the dump does not record one.
- **`SYNC_BITS` goes around blocks that begin or end a program.** That is MAME's
  `K7_FILL_1(1000)`, which it emits around type `$00` and `$FF` blocks and
  nowhere else: the motor is cut off between files, and a long run of ones is
  what lets the reader find the rhythm again when it starts.
- **Ten filler bytes before each block written by `SAVE`**, in both recordings of
  it: twice the five its reader needs.
- **The limit of ten raw runs is MAME's `invalid < 10`.** A file that has needed
  nine is not one whose structure a tenth guess will recover.

**One departure from MAME, for termination rather than fidelity.** A hidden block
only ends a raw run if the whole block is in the file. MAME tests three bytes
and reads a cut-short block back with zeros for what the file does not have;
here a block that does not fit is raw data, so the bytes on the tape are the
file's and the two readers cannot hand a cut-short tail back and forth for ever.

**An end block hidden in raw data does not bring the block reader back.** MAME's
test is for a start or a data block; a tape that ends its protected part with
nothing else is not one the parser can help.

**The only error is an empty file.** Every other byte belongs to the tape one way
or the other.

**The filler is kept as the file has it, and the parser does not enforce the
five-byte minimum.** `Block::filler` is what the tape needs back: MAME's loader
re-emits exactly the filler it skipped, so a tape built from a file is the tape
the file came from.

**Block building is the parser's inverse, here once.** `block_bytes` exists so a
synthetic image — the only kind the repository may hold — is built from the
format rather than typed in hex, with the checksum arithmetic written in one
place and read back in another, in opposite directions. A name longer than its
field is cut to it because that is what the tape does.

**The program-stream builder is in `k7` for historical reasons.** It belongs in
`basic`, beside `SAVE`, as the binary stream lives in `binary`; it was written
before either existed.

**Reading bits back as bytes requires one stop bit, not two.** A writer sends two,
but the last burst of a recording is never closed by an edge, so the very last
bit is the one an otherwise sound tape can be missing, and a byte is already
unambiguous without it. `to7-tools`' `wav` decoder tests one for the same
reason. After a framing error the search resumes one bit on, not eleven:
eleven would land inside the byte that really is there and lose it. Two errors
are then counted rather than one, and the second is not a defect: the low stop
bit of the first looks exactly like a start bit, and a reader with no other
information has to try it, as BASIC's own reader is in the same position.

**`trimmed_to_first_block` lives here, not beside a decoder.** What it knows is
the format — the marker, the filler, and BASIC's five-byte minimum — and two
decoders need it: `to7-tools`' `wav` and the tape the emulator's own recording
head writes. A recording starts before the file does (a leader, the motor
coming up to speed), and none of that is part of the `.k7`.

## BASIC programs

**Keyword tables are in the code, so that neither direction needs a ROM.** They
are transcribed from the cartridge: the statements and operators from the table
at offset `$0092` (86 entries, as its descriptor at `$38A9` says) and the
functions from `$01CF` (39 entries). A test holds them against `roms/basic.m7`
whenever it is present, which is *transcribed from the cartridge, and checked
against it* in the sense `verification.md` uses.

**The link of a stored line is not followed.** The lines of a saved program are
consecutive, so they are read one after another and a listing does not depend
on where the program was loaded. The links written by `tokenise` are real, laid
out for `PROGRAM_START`, though nothing here reads them.

**The listing keeps the whole line.** BASIC's `LIST` decodes a line into a
255-character buffer and cuts what does not fit. A file is for keeping the
program, not the screen's view of it, so the listing here does not cut. This is
a departure from the ROM and the only one in the module.

**Keywords come out as the tables spell them, with no space added.** The spaces in
a listing are the ones that were typed.

**A protected program and an ASCII-saved one are refused.** `SAVE"NAME",P` is
scrambled and the scrambling is not undone; `SAVE"NAME",A` writes text, whose
layout is not established. Both are `BasicError`s with the reason in them.

**The header's length is advisory.** `LOAD` reads to the end of the file and uses
the length only to check that the program fits in memory, and files are known
where it is wrong. A difference from the program's real length is worth a
warning, not a refusal, hence `Program::length_agrees`.

**The tokeniser follows `$29A7` step by step**, including the rule other BASICs do
not have: a letter that does not start a keyword starts a name, and the letters
and digits of a name are not searched for keywords. `AFOR` is a variable;
`FORMAT` is `FOR` and `MAT`. The keyword search takes the first match in table
order, not the longest. The input loop is `$0403`; the number reader and its
one dropped space are `$0444`.

## Binary files

**`SAVEM` writes one segment, and so does `binary::save`.** The stream format —
a segment, then the end record carrying the exec address — was read out of BASIC
1.0's `SAVEM` at `$2D68` and checked against `LOADM` at `$2F8A`, which reads a
mark, a length and an address for as long as the mark is `$00`. The layout is
in [cassette.md](cassette.md#a-binary-program-on-tape).

## Screenshots

**The tools' capture and the frontend's screenshot key produce the same file**,
which is why the writer is here. "I saw something odd" then becomes a PNG the
comparison machinery can pick up.

**The PNG is an indexed image at one pixel per pixel.** No scaling and no border:
a TO7/70 pixel is not square on a 4:3 screen, and stretching one here would bake
a rendering opinion into a file that says what the machine computed. Sixteen
colours on a 320 x 200 grid is what PNG's colour type 3 is for, so the writer is
a palette, a depth and the indices, and the `png` crate does the rest.

**The encoder cannot fail on what it is given.** The size, the palette's length and
the pixel count are fixed by `to7-core`, so a failure would be a mistake in the
function, not anything about the machine; that is why it panics rather than
returns an error.

## Save states

**The format is documented in [savestate.md](savestate.md); these are the
reasons behind its shape.**

**Every header field is there to refuse something, and each refusal is its own
error.** The magic turns away a file that is not a save state at all. The version
comes straight after it, before anything whose layout a later version might
change, so a file from a future version is always recognised as one rather than
misread as damage. The length tells a truncated file from a corrupted one;
without it both would be a checksum mismatch. The checksum catches what
`postcard` cannot: a flipped byte of RAM decodes perfectly well, as a different
machine. It is the same FNV-1a that `to7-core` fingerprints ROMs with, not a
second hash.

**The checks run in the order the header is laid out**, so each file gets the most
specific refusal it has earned: a foreign file is foreign before it is short, and
a future one is future whatever follows its version.

**The payload is a pair**: the name of the tape in the reader, if the frontend had
one to give, and the snapshot. A snapshot holds the tape's bits and nothing about
what it is called.

**`postcard` is not self-describing, so the layout is pinned by a test.** A field
added to any state type in `to7-core` changes the payload without changing
anything that would fail to decode cleanly. A test hashes the encoding of a known
snapshot; when it fails, bump `VERSION` first, so that an old file is refused as
`UnknownVersion` rather than misread, and only then update the hash. A second
test walks a real save state by `savestate.md`'s tables, from the first byte to
the last, so a layout change also means updating that document. That reader is
written from the document's primitives table and not from `postcard`, so the two
cannot share a mistake.

**The extension is `.sav`, not `.rst`.** `.rst` is reStructuredText to every editor
and to GitHub, which would render a save state as a broken document. `.sav`
promises nothing beyond "saved data", which is exactly right, and nothing
Thomson claims it.

**A slot is named after the configuration.** The cartridge and a short form of
`Fingerprint::id` are in the file name, so a save state taken with one ROM and
cartridge is never offered as a slot of another. `System::restore` would refuse
it anyway; the name is what lets a frontend not offer it in the first place. The
hash keeps configurations apart (two cartridges with the same file name, or two
monitor ROMs, differ there), and the cartridge's name is what lets a person
reading a directory see which is which. The cassette is not part of the name:
it goes in and out during a session and is carried inside the save state.

**A save is written beside the destination and renamed over it**, so a crash or a
full disk part-way through leaves the slot's previous save intact rather than
half of a new one.

## Known open questions

- **The meaning of a start block's mode byte beyond `$00`**, and of the seven
  trailing bytes when they are not zero, is not established. The parser keeps
  them and interprets nothing.
- **A program saved as ASCII (`SAVE"NAME",A`)** has no listing: its layout is not
  established.
- **A protected program (`SAVE"NAME",P`)** is refused, not unscrambled.
- **`$01 $3D $00` as a synchronisation marker** is in MAME's list and in this one,
  but no tape available here uses it, so its handling is MAME's and unchecked.
- **The raw-run rules are MAME's, with one departure** (a hidden block must be
  whole). A tape that exercises the difference has not turned up.
