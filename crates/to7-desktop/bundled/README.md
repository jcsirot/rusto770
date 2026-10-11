# bundled ROMs — not the author's work

**These two files are not the work of this project's author, and the project's
licence does not cover them.** They are dumps of the TO7/70's ROMs, whose
copyright belongs to their original rights holders — Thomson, and the makers of
the MC6846 whose internal mask ROM one of them is. They are here so that the
emulator starts without being given a romset, as the other emulators of this
machine do.

They are redistributed on the tolerance that has surrounded these 1980s
machines' ROMs for decades — DCMOTO, among others, publishes the same dumps —
and **not under any licence or agreement**: none is known. That is a risk the
author has chosen to take knowingly, and it is stated here so nobody has to
guess. If you hold rights in them and want them out, open an issue and they
will be removed.

| file | size | SHA-256 | what it is |
|---|---|---|---|
| `to770.i29` | 4096 | `0fbb3bcea561203ea9120243b1e38773fc78aabb8e6180a4675e2cacc37f3e94` | the monitor, `$F000-$FFFF` |
| `tha010_ef6846p.i33` | 2048 | `eec1109186b8e30bf96ecefe4148ba376be9bb19e2e7af11f8d1a5081604dcf1` | the MC6846's internal ROM, `$E800-$EFFF` |

The names are those of the entries in MAME's `to770` romset, which is where
they come from and what `to7-files::romset` reads. `src/bundled.rs` compiles
them into the executable; `--romset` still overrides them.

The BASIC 1.0 cartridge (`.m7`) is **not** here and is not embedded.
