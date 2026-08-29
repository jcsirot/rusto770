# ROMs

The TO7/70 ROMs are not redistributable: this directory is ignored by git.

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

## What looks for it

`cargo run -p to7-tools -- boot` and `crates/to7-tools/tests/boot_score.rs`,
which compare our machine's boot against a MAME trace. The test **skips** when
the romset or the trace is absent, naming what is missing; it neither fails nor
passes silently.
