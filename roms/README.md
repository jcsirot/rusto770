# ROMs

The full romset, cartridges and tapes go here, and this directory is ignored by
git. The two ROMs the emulator itself embeds are committed elsewhere, under
`crates/to7-desktop/bundled/`, and are not the author's: see its README.

## What goes here

**`to770.zip`** — the MAME `to770` romset, exactly as MAME uses it. The tools
read the two entries they need straight out of the archive:

| entry | size | loaded at |
|---|---|---|
| `to770.i29` | 4096 | `$F000-$FFFF`, the monitor and the vectors |
| `tha010_ef6846p.i33` | 2048 | `$E800-$EFFF`, the MC6846's internal ROM |

The `to770a/` entries in the same archive are the other variant of the set and
are ignored. If either entry is missing the tool says so and lists what the
archive does hold.

**`basic.m7`** — the BASIC 1.0 cartridge, as MAME's `-cart` takes it: a raw
dump, bank *n* at offset *n* x 16 KB. This one is 16 384 bytes, so one bank.
Legal sizes are up to 16 KB (one bank), and exactly 32, 48 or 64 KB; anything
else is refused by name and size rather than loaded half-way.

It is a cartridge, not part of the romset, and it is just as copyrighted: it
goes here beside the zip and is ignored by git like everything else in this
directory.

**A `.k7` cassette image** — a tape dump, and copyrighted like everything else
here if it holds real software. Put yours anywhere; nothing looks for one by
name. It is what `--cassette` takes:

```sh
cargo run -p to7-desktop -- roms/to770.zip --cartridge roms/basic.m7 \
    --cassette ~/tapes/something.k7
```

Then `LOAD` at BASIC's prompt. `docs/cassette.md` explains the format and
what the machine does with it. The tapes the tests use are **synthetic**, built from the block format in
the test itself, so there is nothing to install for them.

## What looks for it

`cargo run -p to7-dev-tools -- boot` and `crates/to7-dev-tools/tests/boot_score.rs`,
which compare our machine's boot against a MAME trace;
`crates/to7-dev-tools/tests/video_ram.rs`, which compares its video RAM; and
`crates/to7-tools/tests/cassette_load.rs`, which needs both the romset and
`basic.m7` — it boots into BASIC and has it read a tape. Each **skips** when
the romset, the trace or the cartridge image is absent, naming what is
missing; none of them fails or passes silently.

The cartridge is what `--cartridge roms/basic.m7` names, on every subcommand
that runs a machine:

```sh
cargo run -p to7-dev-tools -- video-script --cartridge roms/basic.m7
MAME_HOME=~/Games/mame work/run-video-basic.sh
cargo run -p to7-dev-tools -- video --cartridge roms/basic.m7
```

Without it the slot is empty, which is the machine every milestone before the
fourth measured. A cartridge's captures are named and stored apart from the
empty slot's, and each one is written with a `.config.json` beside it saying
which image it came from — a comparison whose two halves disagree is refused
rather than scored, because a cartridge boot is a different program.
