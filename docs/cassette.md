# The cassette

A technical reference for the TO7/70 cassette interface as this emulator
implements it. It starts with what is on a tape — the `.k7` file format, and
how a BASIC program and a binary program are laid out in it — and then follows
a tape through the emulator in both directions: the parser and the signal for
reading, the timer's output pin and the recording head for writing, the lines
each uses on the machine, and the routines in ROM at either end. The tools
that read and write `.k7` files come last.

## The `.k7` file format

A `.k7` file is a sequence of blocks separated by filler bytes.

```
$FF × n   $01 $3C   <type>   <size>   <size data bytes>   <checksum>
```

| field | size | value |
|---|---|---|
| filler | n ≥ 5 | `$FF` |
| marker | 2 | `$01 $3C` |
| type | 1 | `$00` start, `$01` data, `$FF` end |
| size | 1 | number of data bytes, 0–255 |
| data | size | payload |
| checksum | 1 | see below |

A program on tape is one start block, any number of data blocks, and one end
block. A tape may carry several programs one after another.

### Filler

The block reader requires **at least five consecutive `$FF` bytes** before a
marker. It counts them, restarting from zero at any other byte:

```
3AAB: LDB  #$05       ; five
3AAD: BSR  $3AEE      ; read a byte
3AAF: COMA
3AB0: BNE  $3AAB      ; not $FF: start counting again
3AB2: DECB
3AB3: BNE  $3AAD
3AB5: BSR  $3AEE      ; further $FF bytes are skipped
3AB7: CMPA #$FF
3AB9: BEQ  $3AB5
3ABB: DECA            ; then $01 ...
3ABC: BNE  $3AAB
3ABE: BSR  $3AEE
3AC0: CMPA #$3C       ; ... and $3C
```

A block with fewer than five filler bytes in front of it is never found.

### Checksum

The checksum byte equals the low byte of **type + size + the sum of the data
bytes**. BASIC 1.0 computes it while reading and compares it for equality:

```
3AC4: BSR  $3AEE      ; type
3AC6: STA  $62A9
3AC9: BSR  $3AEE      ; size
3ACB: STA  $62AA
3ACE: TFR  A,B        ; B counts the data bytes
3AD0: ADDA $62A9      ; sum = size + type
3AD3: STA  ,-S
3AD8: BSR  $3AEE      ; each data byte ...
3ADA: STA  ,X+        ; ... stored at $62B2 onwards
3ADC: ADDA ,S         ; ... and added to the sum
3AE3: BSR  $3AEE      ; the checksum byte
3AE5: SUBA ,S         ; must equal the sum
3AE7: BNE  $3B1A      ; otherwise: I/O error
```

For example, a data block of size 3 holding `$01 $02 $03` has checksum
`$01 + $03 + $01 + $02 + $03 = $0A`.

### Start block

The start block's data identifies the program. It is the only catalogue a
tape has: `LOAD"NAME"` and `SKIPF"NAME"` read start blocks in order and
compare names.

`SAVE` writes it with 20 bytes of data:

| offset | size | field |
|---|---|---|
| 0 | 8 | name, space-padded |
| 8 | 3 | extension, space-padded (`BAS` for a BASIC program) |
| 11 | 1 | file type: `$00` BASIC, `$01` data, `$02` binary |
| 12 | 1 | mode: `$00` for a tokenised program |
| 13 | 7 | zero in a tokenised BASIC program |

### Stretches that are not blocks

A commercial tape is usually a short binary file — a title screen and a
loader, laid out as [A binary program on tape](#a-binary-program-on-tape)
describes — and then the whole game in a format only that loader knows. Its
reader calls the monitor's `$E803` like everyone else, so the dump carries
its bytes; what it does not carry is anything shaped like `$01 $3C`.
`les-passagers-1a_to7.k7` is 52 140 bytes: 610 of blocks, 8 268 of
Infogrames' own framing, and then 175 more ordinary blocks with five more
files on them.

A parser that stopped at the first thing it does not recognise would throw the
game away. These stretches are part of the tape and go back on it byte for
byte; [Raw runs](#raw-runs) gives the rules.

## A BASIC program on tape

What `SAVE"NAME"` writes and `LOAD` reads: the start block names the program
with file type `$00` and mode `$00`, and the data blocks carry one stream.

### The program stream

`SAVE"NAME"` writes a program in the form BASIC holds it in memory. The
program goes on tape as one stream:

| offset | size | field |
|---|---|---|
| 0 | 1 | `$FF` |
| 1 | 2 | length of the program in bytes, most significant byte first |
| 3 | length | the tokenised program |

The stream is cut into data blocks of 255 bytes, the last one shorter. Only
the first block carries the header; each following block continues the
stream where the previous one stopped. A 23-byte program is one data block of
26 bytes; a 390-byte program is a block of 255 (the header and 252 bytes of
program) followed by a block of 138.

`LOAD` copies the program verbatim to where BASIC 1.0 keeps its program,
**`$65F5`** (the start pointer at `$611C`).

### Lines

Each line of a tokenised program is:

| size | field |
|---|---|
| 2 | absolute address of the next line, most significant byte first |
| 2 | line number, most significant byte first |
| n | the text of the line, tokenised |
| 1 | `$00` |

and the program ends with two more `$00` bytes, where the next line's link
would be. Because the links are absolute, a program on tape is laid out for
`$65F5`.

### Tokens

Keywords are replaced by tokens; everything else — variable names, numbers,
punctuation and spaces — is stored as typed, in ASCII.

* **Statements and operators** take one byte, `$80` onwards, in the order of
  BASIC's first keyword table (at offset `$0092` of the cartridge).
* **Functions** take two bytes, `$FF` then `$80` onwards, in the order of the
  second table (at offset `$01CF`).
* **`GOTO` and `GOSUB` are two tokens each**: the table has `GO`, `TO` and
  `SUB`, so `GOTO` is `$87 $BB` and `GOSUB` is `$87 $BC`.
* **`ELSE` is stored with a colon in front of it**: `ELSE` typed after a
  statement becomes `: $8F`. `LIST` does not show the colon.
* Nothing is tokenised after `REM`, after `DATA`, or between double quotes.

Statements and operators:

| | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | A | B | C | D | E | F |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `$8x` | END | FOR | NEXT | DATA | DIM | READ | LET | GO | RUN | IF | RESTORE | RETURN | REM | `'` | STOP | ELSE |
| `$9x` | TRON | TROFF | DEFSTR | DEFINT | DEFSNG | DEFDBL | ON | WAIT | ERROR | RESUME | AUTO | DELETE | LOCATE | CLS | CONSOLE | PSET |
| `$Ax` | MOTOR | SKIPF | EXEC | BEEP | COLOR | LINE | BOX | UNMASK | ATTRB | DEF | POKE | PRINT | CONT | LIST | CLEAR | WHILE |
| `$Bx` | WEND | NEW | SAVE | LOAD | MERGE | OPEN | CLOSE | INPEN | PEN | PLAY | `TAB(` | TO | SUB | FN | `SPC(` | USING |
| `$Cx` | USR | ERL | ERR | OFF | THEN | NOT | STEP | `+` | `-` | `*` | `/` | `^` | AND | OR | XOR | EQV |
| `$Dx` | IMP | MOD | `@` | `>` | `=` | `<` | | | | | | | | | | |

Functions, after `$FF`:

| | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | A | B | C | D | E | F |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `$8x` | SGN | INT | ABS | FRE | SQR | LOG | EXP | COS | SIN | TAN | PEEK | LEN | `STR$` | VAL | ASC | `CHR$` |
| `$9x` | EOF | CINT | CSNG | CDBL | FIX | `HEX$` | `OCT$` | STICK | STRIG | `GR$` | `LEFT$` | `RIGHT$` | `MID$` | INSTR | VARPTR | RND |
| `$Ax` | `INKEY$` | INPUT | CSRLIN | POINT | SCREEN | POS | PTRIG | | | | | | | | | |

The codes follow from the order of the two tables. Twenty-four of them were
checked against programs written by `SAVE`: `END`, `FOR`, `DATA`, `READ`,
`GO`, `IF`, `RETURN`, `REM`, `ELSE`, `CLS`, `PRINT`, `TO`, `SUB`, `THEN`,
`STEP`, `+`, `*`, `/`, `>`, `=`, `INT`, `LEN`, `CHR$` and `LEFT$`.

### Examples

`10 PRINT "HELLO, WORLD"`, one data block of 26 bytes:

```
FF 00 17                                   header: $FF, 23 bytes follow
66 0A                                      next line at $660A
00 0A                                      line 10
AB 20 22 48 45 4C 4C 4F 2C 20 57 4F 52     PRINT "HELLO, WOR
4C 44 22                                   LD"
00                                         end of line
00 00                                      end of program
```

Some lines of a longer program, as `SAVE` wrote them:

```
60 FOR I=1 TO 9 STEP 2
   66 BE 00 3C  81 20 49 D4 31 20 BB 20 39 20 C6 20 32  00
                FOR    I  =  1     TO     9     STEP   2

70 PRINT I;I*I,INT(I/2)
   66 D2 00 46  AB 20 49 3B 49 C9 49 2C FF 81 28 49 CA 32 29  00
                PRINT  I  ;  I  *  I  ,  INT   (  I  /  2  )

110 IF N>5 THEN GOSUB 1000 ELSE PRINT "COURT"
   67 2A 00 6E  89 20 4E D3 35 20 C4 20 87 BC 20 31 30 30 30 20 3A 8F 20 AB 20 22 43 4F 55 52 54 22  00
                IF    N  >  5     THEN   GO SUB   1  0  0  0     :  ELSE   PRINT  "  C  O  U  R  T  "

1000 PRINT "SOUS-PROGRAMME":RETURN
   67 6B 03 E8  AB 20 22 53 4F 55 53 2D 50 52 4F 47 52 41 4D 4D 45 22 3A 8B  00
                PRINT  "  S  O  U  S  -  P  R  O  G  R  A  M  M  E  "  :  RETURN
```

### Protected programs

`SAVE"NAME",P` writes the header byte **`$FE`** instead of `$FF`, and the
program scrambled byte by byte. Two counters run alongside the bytes, *c₁*
from 11 down to 1 and *c₂* from 13 down to 1, each starting again when it
reaches zero; with *K₁* and *K₂* two key tables in the cartridge, read at
`$19C3 + c₁` and `$2709 + c₂`:

| | transformation of each byte *b* |
|---|---|
| `SAVE"NAME",P` | ((*b* − *c₁*) ⊕ *K₁*\[*c₁*\] ⊕ *K₂*\[*c₂*\]) + *c₂* |
| `LOAD` | ((*b* − *c₂*) ⊕ *K₂*\[*c₂*\] ⊕ *K₁*\[*c₁*\]) + *c₁* |

with subtraction and addition modulo 256. `LOAD` restores the program and
sets a flag that makes `LIST` and `SAVE` refuse it.

### Loading

`LOAD` reads the header byte, then the length, and uses the length only to
check that the program fits in memory; the program itself is read until the
end of the file.

## A binary program on tape

What `SAVEM` writes and `LOADM` reads. Like a BASIC program, it is one
stream cut into data blocks; unlike one, the stream is a list of places in
memory and what goes there.

### Segments and the end record

`SAVEM"NAME",start,end,exec` writes a stretch of memory rather than a
program. **`LOADM` and `SAVEM` are not keywords**: the cartridge's keyword
table has only `LOAD` and `SAVE`, and each reads the `M` after itself —
`SAVE`'s test is at `$2CB3`, and it jumps to `$2D68`.

The start block carries the extension **`BIN`**, file type **`$02`** and mode
`$00`. The stream is one or more segments, then an end record naming the
address to run from:

| offset | size | field |
|---|---|---|
| 0 | 1 | `$00`: a segment follows |
| 1 | 2 | its length, most significant byte first |
| 3 | 2 | the address to load it at |
| 5 | length | the bytes |

| offset | size | field |
|---|---|---|
| 0 | 1 | `$FF`: no more segments |
| 1 | 2 | `$0000` |
| 3 | 2 | the address `,,R` runs from |

It is cut into data blocks of 255 bytes exactly like a BASIC program's: the
block layer knows nothing of what it carries, and a segment's fields may
straddle a block boundary.

Read out of BASIC 1.0's `SAVEM` at `$2D68`, which pushes its three
arguments, refuses an end before the start, stores the type at `$63E5` and
writes the fields in that order. `LOADM` at `$2F8A` reads them back: it
**refuses a file whose type is not `$02` or whose mode is not `$00`** —
that is the `?FM Error` a BASIC program gets from `LOADM` — then reads a
mark, a length and an address, adding the offset argument at `$6418` to the
address, and stops when the mark is not `$00`.

### Several segments, and an autostart

**Several segments work, and the machine has been seen to load nine.**
`SAVEM` never writes more than one, but `LOADM`'s loop reads until the mark is
not `$00`, and a commercial tape uses that. The first file of
`les-passagers-1a_to7.k7` is nine segments: one byte to the MC6846 port at
`$E7C3`, 334 bytes of video RAM at `$4000`, a `JMP $4126` at `$5FF0`, and six
single bytes or words in BASIC's workspace. Stopped at the moment the program
starts, the emulated machine reads eight of the nine back as the file has
them. The ninth, `$6019`, was written with the file's `$00` by `LOADM` at
`$2FBD`, then had bit 3 set by the monitor (`ORA #$08` at `$FBAB`), which
keeps a flag there: the write happened, and the byte is the monitor's.

**One of those segments is `,,R`.** For every record, `LOADM` adds the offset
to the address and stores it at `$623F` (`$2FA0`), so at the end record that
is the run address. It then tests `$6415` (`$2FAF`): zero returns to the
prompt, anything else jumps through `$623F` (`JMP [$623F]` at `$3797`).
`$6415` is where `,,R` leaves its flag, and the tape writes `$34` there as one
of its own segments, so a plain `LOADM` runs the program — an autostart that
needs nothing from whoever typed the command.

This rests on one tape run on this emulator, not on a test: the tape is not
redistributable and is not in the repository.

### Where a binary file can go

A loader has to be out of the way of the program that is loading it. BASIC
and the ROM write for themselves as high as **`$65FB`** while `LOADM` runs,
so a file landing below that is partly overwritten as it arrives — the first
bytes survive and the rest is replaced by BASIC's workspace, which looks
exactly like a tape that loaded correctly and a program that crashes.

Measured rather than reasoned out: fill RAM with a marker, `LOADM` a file
over it, and read back which addresses changed. `img-to-k7` loads at
`$6800`, and `crates/to7-tools/src/img_to_k7.rs` holds that to the
measurement with a compile-time assertion.

BASIC's own stack sits near `$DEBB`, which is the other end of the space a
binary file may use.

## From file to signal

The TO7/70 stores programs on audio cassette. The tape carries a
frequency-modulated tone; the tape recorder demodulates it into a single
logic level and presents that level to the computer on one input pin. The
monitor ROM reads it by timing the pin in a software loop. There is no
hardware UART, no counter and no directory on the tape.

A `.k7` file holds the *decoded* content of a tape — the bytes the ROM's
routine returns. To load one, the emulator re-encodes those bytes into the
timed signal a real tape would carry and presents it on the input pin, cycle
by cycle. The ROM's own routines then read it unmodified.

```
 .k7 file              to7-files::k7          to7-core::cassette         to7-core::machine
┌──────────────┐      ┌───────────────┐      ┌──────────────────┐      ┌───────────────────┐
│ $FF $FF ...  │      │ blocks:       │      │ Tape (bits)      │      │ MC6846 port bit 7 │
│ $01 $3C type │ ───▶ │  start (name) │ ───▶ │ Cassette:        │ ───▶ │ system PIA CA2    │
│ size data sum│      │  data         │      │  head, motor,    │      │  (motor)          │
│ $FF $FF ...  │      │  end          │      │  demodulator     │      │                   │
└──────────────┘      └───────────────┘      └──────────────────┘      └───────────────────┘
   file bytes            parsing,               timing,                   wiring
                         no timing              no file format
```

`to7-files` parses the file and builds a `Tape`; `to7-core` turns the tape
into a signal and wires it to the machine. `to7-core` opens no files and
knows nothing of blocks; `to7-files` knows nothing of time.

## Reading a `.k7`

`to7-files::k7::parse` turns a file into blocks and raw runs, and
`K7::tape` turns those into the `Tape` the machine plays.

### Parser rules

`to7-files::k7::parse` reads a file as a sequence of blocks separated by
filler.

| in the file | handling | reported as |
|---|---|---|
| bytes before the first filler byte or block | skipped | `K7::leading` |
| a filler byte other than `$FF` with at least five bits set | taken for filler; written to the tape as `$FF` | `K7::irregular_filler` |
| a block whose checksum does not match | kept, and written to the tape with the file's checksum byte; BASIC reports an I/O error when it reads it | `Block::is_intact`, `K7::damaged`, `File::damaged` |
| a last program with no end block | kept | `File::ended` |
| anything that is not a block — a wrong marker, an unknown type, a block the file cuts short, whatever follows the last end block | kept, and written to the tape byte for byte | `K7::raw`, `K7::raw_bytes` |

A byte with five or more bits set is taken for filler; the block marker's
`$01` has one bit set and is never taken for filler. Inside a raw run only a
true `$FF` is filler, because there is no block there to find.

The file is refused only when it holds no block anywhere.

The parser does not enforce the five-byte filler minimum. A block with fewer
filler bytes in front of it parses, and the filler count is kept as it is in
the file (`Block::filler`), but BASIC's reader will not find that block on
the rebuilt tape.

### Raw runs

What is not a block is kept as a raw run and written to the tape as it is —
see [Stretches that are not blocks](#stretches-that-are-not-blocks) for why a
tape has any. The rules for where a run ends are MAME's `to7_k7_load`, its
last third:

| in a raw run | handling |
|---|---|
| any byte | written to the tape as it is |
| five or more `$FF`, then `$01 $3C` and a start or data type | the run ends there and the block reader takes over, for the first nine runs |
| five or more `$FF`, then `$01 $3D $00` or `$01 $57 $49` | 500 one-bits are written in front of the filler — `k7::SPECIAL_SYNC_BITS`, and MAME's comment names Infogrames |

One departure, for termination rather than fidelity: a hidden block only
ends a raw run if the whole block is in the file. MAME tests three bytes and
pads a cut-short block with zeros; here a block that does not fit is raw
data, so the tape gets the file's own bytes and the two readers cannot hand
a cut-short tail back and forth for ever.

## Signal encoding

### Bytes

Each byte is framed as eleven bits:

| bit | value |
|---|---|
| start | 0 |
| data 0–7 | the byte, least significant bit first |
| stop × 2 | 1, 1 |

### Bits

Each bit is a burst of square wave:

| bit | frequency | periods | duration |
|---|---|---|---|
| 0 | 4 500 Hz | 5 | 1/900 s |
| 1 | 6 300 Hz | 7 | 1/900 s |

Both bursts last exactly 1/900 s (≈ 1.111 ms), so every bit occupies the same
length of tape regardless of its value — a nominal 900 baud. Each period
starts at the low level and ends at the high level, so there is a transition
at every half-period, including at each bit boundary.

### Synchronisation runs

A run of 1 bits with no framing — no start bits — carries no bytes and lets
the reader settle. When a tape is rebuilt from a `.k7` file, 1 000 one-bits
(≈ 1.11 s) are placed before and after every start block and every end block,
the points at which the motor may be stopped and restarted between files.

## The input pin

### Demodulation

The recorder's filters and comparator turn the tone into a logic level: high
for 6.3 kHz, low for 4.5 kHz. The emulator models this as a transition count
over a sliding window:

* the window starts at the current head position and extends forward
  0.001114 × 15/14 s ≈ 1.194 ms, slightly more than one bit;
* the transitions of the square wave inside the window are counted;
* the pin reads **1** if there are at least 13, **0** otherwise.

A window of 6.3 kHz tone holds 15 transitions; a window of 4.5 kHz holds 10
or 11. The threshold leaves a margin of two transitions either side.

Because the window looks forward and spans more than a bit, a demodulated
level changes slightly before the bit it belongs to starts. The lead is not
the same on both edges: high levels come out slightly longer than a bit and
low levels slightly shorter. Sampling a bit at or just after its own boundary
recovers it reliably; sampling at the middle of a bit does not.

With the head beyond the last bit, the window contains no transitions and the
pin reads 0.

### Pin states

The level appears on **bit 7 of the MC6846's peripheral data register,
`$E7C3`**. The monitor configures the port with `DDR = $7D`, which leaves
bit 7 an input. Bit 1 of the same register is the light pen's button.

| reader state | bit 7 |
|---|---|
| no cassette | 0 |
| cassette in, motor stopped | 1 |
| cassette in, motor running | the demodulated level at the head |

### Time base

All durations in `to7-core::cassette` are integers in units of
1/63 000 000 s, a unit that divides every quantity involved exactly:

| quantity | seconds | units |
|---|---|---|
| half-period at 6.3 kHz | 1/12 600 | 5 000 |
| half-period at 4.5 kHz | 1/9 000 | 7 000 |
| one bit | 1/900 | 70 000 |
| one CPU cycle (1 MHz) | 1/1 000 000 | 63 |
| demodulation window | 0.001114 × 15/14 | 75 195 |

A bit is 1 111.1 CPU cycles — not a whole number — so the head position is
held in these units, never in cycles.

## The motor

The motor is driven by the **system PIA's `CA2`** line (`CRA` at `$E7CA`).

| `CA2` | motor |
|---|---|
| low | running |
| high | stopped |

`CA2` follows the control register only when it is configured as an output
in set/reset mode (`CRA` bits 5 and 4 set); bit 3 is then the level driven.
As an input — which it is after reset, `CRA = $00` — the line is pulled up,
so the motor is stopped. In strobe mode it idles high.

| `CRA` | `CA2` | motor |
|---|---|---|
| `$00` (reset) | input, pulled up | stopped |
| `$34` | output, low | running |
| `$3C` | output, high | stopped |

The head advances only while the motor runs. A tape inserted at any time is
therefore still at its first bit when a program first starts the motor.

The machine samples `CA2` once per instruction, when it advances its
peripherals: the motor is a level, not an event.

### Rewinding

Nothing on the machine winds a tape back — a real deck has a button for it and
the computer never knew. The frontend does, through
`Cassette::rewind`, and it is the only way to hear again what a `SAVE` has just
written: writing leaves the head past what it wrote.

A recording head that is down stays down and starts again from the beginning.
The burst under it is written out first, so nothing already recorded is lost,
and the cursor follows the head — a cursor is where the head is about to write.

## The output pin

Writing is the reverse of reading and it uses a different pin. There is no
UART here either: the CPU makes the square wave itself, by asking the MC6846's
timer to interrupt it at every half-period.

### `CTO`

The timer's output pin. In continuous mode it **toggles at every expiry**, so
loading the counter with a half-period's worth of microseconds and letting it
run produces a square wave of that frequency with no further work.

`$F0E9` sets it up: it saves the timer control register, loads the counter with
`$4E`, and writes `$92` — continuous mode, `CTO` enabled. `$F116` then writes a
byte, reloading the counter with `$6E` (111 µs, a 4.5 kHz half-period) or `$4E`
(79 µs, a 6.3 kHz half-period) and waiting on the timer's flag for each one.
The routine never touches the pin: it drives the *rhythm*, and the pin follows.
Afterwards the control register is put back as it was found, so `CTO` stops
moving between blocks.

| state | `CTO` |
|---|---|
| the output disabled, which is most of the time | 0 |
| continuous mode, output enabled | toggling, every 79 or 111 µs |

### What it measures out at

On a `SAVE` of a one-line program, sampled at instruction boundaries:

| interval between two edges | occurrences | what it is |
|---|---|---|
| 72 – 85 cycles | 34 012 | a 6.3 kHz half-period: a 1 |
| 106 – 113 cycles | 3 516 | a 4.5 kHz half-period: a 0 |
| 21 and 63 cycles | 1 each | the output being switched on or off |
| 290 929 cycles | 1 | before the first edge: BASIC preparing the file |
| 1 069 243 cycles | 1 | between two blocks, the timer put back as found |

The ROM programs 79 cycles exactly, and no measurement is 79. The level is
only looked at between instructions, so every edge is seen a few cycles late —
and a late edge shortens the next interval by as much. Over the sixteen
half-periods the writer's loop repeats on, the intervals sum to 1 264 cycles,
which is 79.0 each. **The error oscillates around zero and never
accumulates.**

## From signal to file

The mirror of [From file to signal](#from-file-to-signal), and the same
division of labour: `to7-core` knows time and nothing of blocks, `to7-files`
knows the format and nothing of microseconds. `Tape` is the seam, borrowed in
the other direction.

```
 to7-core::machine          to7-core::cassette        to7-files::k7              .k7 file
┌───────────────────┐      ┌──────────────────┐      ┌───────────────────┐      ┌──────────────┐
│ MC6846 `CTO`      │      │ Recorder:        │      │ tape_bytes:       │      │ $FF $FF ...  │
│  sampled once per │ ───▶ │  edges, bursts,  │ ───▶ │  the framing      │ ───▶ │ $01 $3C type │
│  instruction      │      │  bits on a Tape  │      │  undone           │      │ size data sum│
│                   │      │                  │      │                   │      │ $FF $FF ...  │
└───────────────────┘      └──────────────────┘      └───────────────────┘      └──────────────┘
   wiring                     timing,                   parsing,                   file bytes
                              no file format            no timing
```

### The decoder

It does **not** count half-periods. It sums their durations over a burst of one
frequency, and divides by the length of a bit:

1. every edge closes a half-period; its duration is classed short or long
   against the midpoint of the two, 95.2 µs;
2. a half-period of the same class extends the burst under the head; one of the
   other class ends it;
3. a burst carries `round(its duration / one bit)` bits of its class, which are
   written to the tape at the recording cursor.

Summing is what makes the sampling above harmless. It also absorbs the two
stray edges: a burst too short to be a bit rounds to none.

Two more rules, both from the measurements:

- **the interval before the first edge is dropped.** It began at an arbitrary
  moment and measures nothing, so the first edge only starts the clock.
- **two bits of stillness end a burst.** Without that, the second of silence
  between two blocks would decode as nine hundred bits nobody wrote.

### Where the bits go

At the recording cursor, which starts where the head is when the head goes
down, and moves forward one bit at a time. It **overwrites in place and leaves
what is further along the tape alone**, which is what a recording head does:
five seconds recorded into the middle of a minute-long tape leaves the other
fifty-five where they were. A second `SAVE` therefore follows the first with
nothing to do, since writing leaves the head past what it wrote.

### Where this departs from a real deck

**The silences are not recorded.** A `Tape` holds bits and has nowhere to hold
a stretch of nothing, so the second between two blocks is skipped and the head
does not advance over it. While recording, the head's position *is* the cursor
rather than elapsed time. A tape recorded here is therefore shorter than the
recording took — and it plays back exactly what was written, which is what a
tape is for.

### Undoing the framing

`to7-files::k7::tape_bytes` is the inverse of `Tape::push_byte`: a 0 bit starts
a byte, the eight after it are its bits with the low one first, and the ninth
must be a 1. Where it is not, or where the tape runs out first, nothing was
framed there — the start bit is counted as a framing error and the search
resumes at the bit *after* it, not eleven bits on.

Only the first stop bit is required, though a writer sends two. The last burst
of a recording is never closed by an edge, so the very last bit is the one an
otherwise sound tape can be missing, and a byte is unambiguous without it.
`wav-to-k7`'s decoder tests one for the same reason.

What comes out is the whole byte stream, leader included.
`k7::trimmed_to_first_block` cuts it down to the file: everything from the
filler run in front of the first block onwards. A tape carrying no block at all
has no file on it, and is refused rather than written out empty.

## ROM routines

### Monitor: the byte-level BIOS

The monitor exposes the cassette through the entry point **`$E815`**, which
jumps to `$F07C`. The operation code is passed in `$6029`; the routine uses
`U = $E7C0` as a base pointer, so `$3,U` is the MC6846 port (`$E7C3`), `$5,U`
and `$6,U` the timer (`$E7C5`, `$E7C6`), and `$A,U` the system PIA's `CRA`
(`$E7CA`).

| routine | address | how it works |
|---|---|---|
| motor | `$F0C7` | clears bit 3 of `CRA` to start the motor, sets it to stop it |
| timer | `$F0E9` | before writing, saves the timer and programs it for output; afterwards, restores it |
| read a byte | `$F15C` | waits for the start bit on bit 7 of `$E7C3`, then samples eight bits with a `DECB`/`BNE` delay loop between samples, shifting each into the byte with `RORA` (least significant bit first) |
| write a byte | `$F116` | drives the timer's `CTO` output: reloads the counter with `$6E` (111 µs, a 4.5 kHz half-period) or `$4E` (79 µs, a 6.3 kHz half-period) and waits on the timer flag in the status register for each |

Reading is timed by software loops; the MC6846 timer is used only for
writing.

### BASIC 1.0: blocks and files

BASIC implements the block layer on top of the BIOS. Its block reader starts
at `$3AA7` and stores data at **`$62B2`**. The cassette keywords are:

| keyword | purpose |
|---|---|
| `LOAD` | load the next program; `LOAD"NAME"` searches for one by name |
| `LOADM` | `LOAD` plus `M`: load a binary file; `,,R` runs it |
| `SAVE` | write a program to tape |
| `SAVEM` | `SAVE` plus `M`: write memory, from a start, an end and an entry point |
| `SKIPF` | skip forward to a named program |
| `MOTOR` | switch the motor on or off |

A successful `LOAD` prints `Searching`, then `Found:` with the name and
extension from the start block, and returns to the prompt when the end block
is read.

![LOAD, LIST and RUN of a synthetic tape carrying 10 PRINT "HI"](to770-cassette-load.png)

## BASIC's line editor

How BASIC 1.0 turns a typed line into the stored form of
[A BASIC program on tape](#a-basic-program-on-tape), and back. `bas-to-k7` and
`k7-to-bas` follow these rules.

### Entering a line

When a line starting with a digit is typed, BASIC (the input loop at `$0403`)
reads the line number, drops **one** space after it if there is one, and
tokenises the rest with the routine at `$29A7`.

| rule | effect |
|---|---|
| line number | decimal digits, at most 63 999; larger is an error |
| after the number | exactly one space is dropped; a second one is kept in the text |
| a number alone | deletes that line |
| a number that exists | replaces that line |
| order | lines are inserted in line-number order, whatever order they are typed in |
| links | recomputed for the whole program after every change: each points just past its line's `$00` |

### Tokenising a line

The routine at `$29A7` reads the text left to right and writes the stored
form:

| input | stored as |
|---|---|
| space | a space |
| `"` | the quote, then every character up to and including the closing quote (or the end of the line), unchanged |
| `?` | `$AB`, the token of `PRINT` |
| `'` | `:` `$8D`, then the rest of the line unchanged |
| digits `0`–`9`, `:` and `;` | themselves |
| any other character | the first keyword, in table order, that the text starting here spells; otherwise the character itself |

Keyword matching:

* The statement table is searched first, then the function table. The
  **first** keyword in table order that matches wins, not the longest: a
  keyword is compared character by character and matches when all of its
  characters do.
* Letters are compared in upper case: `print` is `PRINT`.
* A statement keyword is stored as its token; a function keyword as `$FF`
  and its token. `ELSE` is stored as `:` `$8F`.
* After `REM`, the rest of the line is stored unchanged.
* After `DATA`, characters are stored unchanged up to the next `:` outside
  quotes.

Variable names:

* A letter that does not start a keyword starts a name. The letters and
  digits that follow are stored as they are, without looking for keywords,
  up to the first other character. `AFOR` is the name `AFOR`; `FORMAT` is
  `FOR` followed by the name `MAT`.
* Letters of a name are stored in upper case. Letters inside quotes, after
  `REM` or `'`, and after `DATA` keep their case.

### Listing a program

`LIST` (the loop at `$121B`) prints each line as its number in decimal, one
space, and the line's text as the routine at `$2941` decodes it into a
255-character buffer at `$6445`:

| bytes | printed as |
|---|---|
| `$00` | end of the line |
| `$01`–`$7F` | the character itself |
| `:` followed by `$8F` or `$8D` | nothing: `ELSE` and `'` are stored behind a colon, and the colon is not shown |
| `$80`–`$FE` | the statement keyword at index *byte* − `$80` |
| `$FF` then `$80`–`$FF` | the function keyword at index *second byte* − `$80` |

Keywords are printed exactly as the table spells them, with no space added
before or after. The keyword tables are found through a list of table
descriptors that BASIC copies from `$38A9` to `$6200` at start-up — one count
byte, a pointer to the words, and a pointer to the handlers, per table:

| descriptor | count | words | handlers |
|---|---|---|---|
| statements | 86 | `$0092` | `$026B` |
| functions | 39 | `$01CF` | `$0020` |

An index beyond a table's count moves on to the next descriptor ten bytes
further; BASIC 1.0 on its own leaves those empty, and a token that reaches
one prints as `!`. Text beyond 255 characters in a line is cut.

## Converting a recording to `.k7`

A tape recorded as audio — a `.wav` — can be turned into a `.k7`:

```bash
cargo run -p to7-tools -- wav-to-k7 recording.wav -o program.k7
```

The recording is demodulated with the same transition-count rule as the
input pin, then framed into bytes: a falling level is a start bit, each data
bit is read one bit period after the previous one (three readings a
twentieth of a bit apart, by majority), and a frame whose stop bit is not
high is discarded. The file written starts at the filler run in front of the
first block. The tool then lists every block — offset, type, size, checksum,
filler count and a hex dump of the data — and the name, file type and mode of
each program.

| requirement | value |
|---|---|
| format | WAV, integer or float samples; the first channel is used |
| sample rate | 22 050 Hz or more; 44 100 Hz or more recommended |
| polarity | either |

Below about 12.6 kHz a recording cannot represent the 6.3 kHz tone at all.
The point at which each bit is read — 38 hundredths of a bit after the
falling edge — was measured on synthetic recordings at 22.05, 44.1 and
48 kHz: every offset from 22 to 54 hundredths decodes correctly, and the
tests keep a margin of twelve either side.

## Listing a `.k7` as text

The BASIC programs on a tape can be written out as `.bas` text files:

```bash
cargo run -p to7-tools -- k7-to-bas tape.k7 -o program.bas
```

Each program is decoded with the rules of [Listing a program](#listing-a-program):
one line per stored line, its number, one space, its text, and a newline.
The lines are read consecutively; the links are not followed. Unlike `LIST`,
a line is not cut at 255 characters.

| tape holds | output |
|---|---|
| one program | the file given with `-o`; otherwise the tape's path with `.bas` |
| several programs | one file per program, named after the program's name on the tape, in the directory given with `-o` or beside the tape; a repeated name gets `-2`, `-3`, … in tape order |

In a file name, characters other than letters, digits, `-` and `_` become
`_`, and a blank name becomes `PROGRAM`.

A program is refused, with the reason printed, when:

| condition | reason |
|---|---|
| file type is not `$00` | not a BASIC program |
| mode is not `$00` | not a tokenised program |
| header byte is `$FE` | protected program |
| header byte is neither `$FF` nor `$FE` | unknown header |
| a line or the final zero link is missing | truncated program |

The other programs on the tape are still written. The command fails only if
no program could be written.

A program that is written can come with warnings:

| condition | warning |
|---|---|
| a block of the program has a checksum that does not match | BASIC would refuse to load the program; the listing may hold errors |
| the program has no end block | the dump stops part-way through it |
| the header's length differs from the length of the program | both lengths; `LOAD` uses the header's length only to check memory, and reads the program to the end of the file |

Before the programs, the tool reports the bytes skipped before the leader and
the filler bytes other than `$FF`.

The keyword tables used for decoding are part of the tool
(`to7_files::basic::STATEMENTS` and `FUNCTIONS`); the tool does not read the
cartridge.

## Writing a `.bas` as a `.k7`

A program's text can be written to a tape image, as `SAVE"NAME"` would write
it:

```bash
cargo run -p to7-tools -- bas-to-k7 program.bas -o program.k7 --name NAME
```

Each line of the text is stored as typing it at BASIC's prompt would store
it, by the rules of [Entering a line](#entering-a-line) and
[Tokenising a line](#tokenising-a-line): the line number, one space after it
dropped, the rest tokenised; lines in line-number order, a repeated number
replacing its line, a number alone deleting it. Blank lines are ignored, and
both `LF` and `CR LF` line endings are accepted. The links are laid out for
`$65F5`.

The image is written as `SAVE` writes it: ten `$FF` bytes before each block,
a 20-byte start block, the program's data blocks of up to 255 bytes, and an
end block.

| option | effect |
|---|---|
| `-o` | the `.k7` to write; otherwise the text's path with `.k7` |
| `--name` | the name on the tape, 1 to 8 printable ASCII characters, used as given |
| no `--name` | the file's name in upper case, letters and digits kept and anything else `_`, cut to 8; `PROGRAM` if nothing is left |

The extension on the tape is `BAS`, the file type `$00` and the mode `$00`.

A line is refused, with its line number in the text, and nothing is written,
when:

| condition | reason |
|---|---|
| a line that is not blank does not start with a number | no line number |
| the number is above 63 999 | line number too large |
| a character is not printable ASCII or a tab | cannot be typed on the machine |
| the stored program is 65 536 bytes or more | too long for the header's length |

The output agrees with BASIC 1.0's own routines:

* the two recorded fixtures, `hello.bas` and `essai.bas`, give their `SAVE`
  recordings byte for byte;
* the tokeniser gives the same bytes as the routine at `$29A7`, called
  directly on the emulated machine, for every keyword of both tables in
  upper and lower case, for fifty lines exercising the rules, and for three
  hundred seeded random lines (`crates/to7-dev-tools/tests/tokeniser_oracle.rs`);
* a program written from its text loads with `LOAD` into the bytes it was
  tokenised to.

## Writing a picture as a `.k7`

A PNG, a JPEG or a WebP can be written to a tape that draws it:

```bash
cargo run -p to7-tools -- img-to-k7 photo.jpg -o photo.k7 --name PHOTO
```

```
LOADM"PHOTO",,R
```

Three steps, each of which loses something the next cannot get back:

1. **The shape.** The picture is cropped from the middle to 320 by 200 and
   scaled to it. The screen is filled rather than fitted: what does not
   share its shape is cut off, and nothing is stretched.
2. **The colours.** Eight pixels across share a byte of each page, and that
   byte holds two colours out of sixteen — see
   `crates/to7-core/src/video.rs` for the encoding. Every one of the 256
   pairs is tried for each group, each pixel takes the nearer of the two by
   squared distance in RGB, and the pair with the smallest total wins.
   Sixteen colours make an exhaustive search cheap, so there is no heuristic
   to tune.

   What the pair costs each pixel is then handed on rather than dropped:
   Floyd-Steinberg diffusion, 7/16 to the right and 3/16, 5/16, 1/16 on the
   line below, so that an even area of a colour the palette does not have
   comes out as a mix of two that it does rather than flatly the nearer. The
   diffusion happens inside the group encoder, after the pair is picked —
   dithering the picture first leaves groups of three colours and more,
   which the screen cannot show.
3. **The tape.** The two pages are 16 000 bytes, and `LOADM` cannot put them
   on the screen by itself: the window at `$4000` shows one page or the
   other, and nothing runs between one segment and the next to turn the page
   over. So the tape carries a loader ahead of them, which selects each page
   in turn through bit 0 of `$E7C3` and copies 8 000 bytes into the window,
   then loops for ever — otherwise BASIC prints `OK` over the picture.

| option | effect |
|---|---|
| `-o` | the `.k7` to write; otherwise the picture's path with `.k7` |
| `--name` | the name on the tape, the same rule as `bas-to-k7` |

The file is binary: extension `BIN`, file type `$02`, mode `$00`, one
segment of 16 128 bytes loaded at `$6800` and run from there. Reading it
takes about four minutes at the speed of a real cassette.

`crates/to7-tools/tests/picture_load.rs` is what says it works: it boots the
machine with the BASIC cartridge, puts such a tape in the reader, types
`LOADM` and then `EXEC`, and compares video RAM with the two pages the
encoder produced.

## Implementation status

| feature | status |
|---|---|
| reading `.k7` files | implemented |
| tapes whose game is in a loader's own format | the bytes are put back on the tape, and the eleven undocumented aliases such a loader tends to use now run — see `m6809::opcodes::ALIASES`; the undocumented opcodes that are not aliases still trap |
| motor control through `CA2` | implemented |
| writing to tape (`SAVE`) | implemented; a recording head decodes the `CTO` the monitor's writer drives, and `to7-desktop` arms it, rewinds and writes the `.k7` |
| winding a tape back | implemented, in the frontend: a deck's button, which the machine never had |
| raw audio (`.wav`) tapes | not played directly; convert with `wav-to-k7` |
| listing tokenised BASIC programs | implemented, `k7-to-bas` |
| listing protected or ASCII-saved programs | not implemented; refused |
| writing a `.k7` from a `.bas` | implemented, `bas-to-k7` |
| writing a `.k7` from a picture | implemented, `img-to-k7` |
| binary files (`LOADM`) | written, single segment; reading one back into a file is not implemented |
| the MC6846 `CP2` buzzer | implemented, as part of the sound — see `to7-core/src/sound.rs`; nothing of the tape reaches it |

Loading never bypasses the ROM: the bytes reach memory only through the
monitor's demodulation routine and BASIC's block reader. **Neither does
saving**: the bits reach the tape only through the monitor's writer clocking
the MC6846's timer. There is no fast load and no fast save, and
`crates/to7-tools/tests/cassette_save.rs` is what says so — BASIC writes a
tape, the tape is decoded and parsed, and a second machine loads it back.

## Source files

| file | contents |
|---|---|
| `crates/to7-core/src/cassette.rs` | `Tape`, `Cassette`: framing, encoding, demodulation, motor gating — and `Recorder`, which decodes `CTO` back into bits |
| `crates/to7-core/src/machine.rs` | wiring: `CA2` to the motor, the level to bit 7 of `$E7C3`, advance on tick |
| `crates/to7-core/src/pia.rs` | the level on `CA2`/`CB2` for each control register setting |
| `crates/to7-files/src/k7.rs` | `.k7` parsing, errors, program names, raw runs, building the `Tape` — and reading one back: `tape_bytes`, `trimmed_to_first_block`, `save` |
| `crates/to7-desktop/src/main.rs` | the `--cassette` option, the `Cassette` menu and the four keys that reach it |
| `crates/to7-desktop/src/transport.rs` | which entries are usable, what the window is called, and the deck the host keeps in step with the machine |
| `crates/to7-tools/src/wav.rs` | decoding a `.wav` recording into a `.k7` (`wav-to-k7`) |
| `crates/to7-files/src/basic.rs` | the keyword tables; a tokenised program to text and back; the image `SAVE` writes |
| `crates/to7-tools/src/k7_to_bas.rs` | which file each program on a tape is written to (`k7-to-bas`) |
| `crates/to7-tools/src/bas_to_k7.rs` | the name a program goes under on the tape (`bas-to-k7`) |
| `crates/to7-files/src/binary.rs` | the stream `SAVEM` writes, and the `.k7` around it |
| `crates/to7-tools/src/img_to_k7.rs` | a picture to the two video pages, and the tape that draws it (`img-to-k7`) |
| `crates/to7-files/tests/basic_tables.rs` | the keyword tables against the cartridge's, when it is present |
| `crates/to7-tools/tests/k7_to_bas.rs` | `k7-to-bas` run on the fixtures |
| `crates/to7-tools/tests/bas_to_k7.rs` | `bas-to-k7` run on the fixtures |
| `crates/to7-tools/tests/picture_load.rs` | `LOADM` of a tape `img-to-k7` wrote, drawn by the machine itself |
| `crates/to7-dev-tools/tests/tokeniser_oracle.rs` | the tokeniser against the ROM's own routine at `$29A7`, on the emulated machine |
| `crates/to7-core/tests/cassette.rs` | the wiring, driven through the register addresses |
| `crates/to7-tools/tests/cassette_load.rs` | BASIC's `LOAD` reading synthetic tapes and a tape BASIC saved |
| `crates/to7-tools/tests/cassette_save.rs` | BASIC's `SAVE` writing a tape, and a second machine loading it back |
| `crates/to7-tools/tests/common/mod.rs` | booting with the cartridge, typing at the keyboard, reading memory |
| `crates/to7-files/tests/fixtures/` | two programs written by BASIC's `SAVE`, as `.k7`, with their `.bas` source |
| `crates/to7-files/tests/fixtures.rs` | the fixtures against the format and the block builders |
| `crates/to7-dev-tools/probes/cassette-bits.asm` | a program that samples the input pin eight times per bit |
