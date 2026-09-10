# Cassette fixtures

Two BASIC programs as a real TO7/70 writes them to tape. Unlike the ROMs and
cartridge images, these are free to commit: the programs were written for
this repository.

| file | what |
|---|---|
| `hello.bas` | the source of `hello.k7`, as typed |
| `hello.k7` | one line; one data block of 26 bytes |
| `essai.bas` | the source of `essai.k7`, as typed |
| `essai.k7` | sixteen lines, 390 bytes of program; data blocks of 255 and 138 bytes |

## How they were made

Each program was typed into BASIC 1.0 on an emulated TO7/70 and written with
`SAVE"HELLO"` / `SAVE"ESSAI"` to a cassette recorded as audio. The recording
was decoded with:

```bash
cargo run -p to7-tools -- wav-to-k7 recording.wav -o program.k7
```

Nothing in the `.k7` files was edited by hand: they are what BASIC's own
`SAVE` routine wrote.

The `.bas` files are the text as typed, typing mistakes included — line 10 of
`essai.bas` reads `PLUSIEURSBLOCS` and line 20 `NOPARST`. They were checked
by detokenising the `.k7` files with the keyword tables of the BASIC 1.0
cartridge: each gives back its `.bas` exactly.

## What they cover

`essai` was chosen to exercise the tape format and the tokeniser: a program
longer than one block, statements, operators and functions (one- and
two-byte tokens), `GOTO` and `GOSUB` (two tokens each), `IF … THEN … ELSE`
(`ELSE` is stored behind a colon), `REM`, `DATA` and quoted strings (not
tokenised), several statements on a line, and line numbers above 255. See
`docs/cassette.md`.
