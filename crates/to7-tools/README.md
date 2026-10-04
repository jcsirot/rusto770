# to7-tools

Converters between what the Thomson TO7/70 kept on a cassette and what today's
machines keep. Each is a subcommand:

A release ships it as `to7-tools` beside the emulator; from a checkout:

```sh
cargo run -p to7-tools -- wav-to-k7 recording.wav -o program.k7
cargo run -p to7-tools -- k7-to-bas tape.k7 -o program.bas
cargo run -p to7-tools -- bas-to-k7 program.bas -o program.k7 --name NAME
cargo run -p to7-tools -- img-to-k7 photo.jpg -o photo.k7 --name PHOTO
```

| Subcommand | What it does |
|---|---|
| `wav-to-k7` | Decodes a recorded cassette into a `.k7` and lists its blocks. |
| `k7-to-bas` | Lists the BASIC programs on a `.k7` into `.bas` files. |
| `bas-to-k7` | Writes a BASIC program's text to a `.k7`, as `SAVE"NAME"` would. |
| `img-to-k7` | Writes a picture to a `.k7` that draws it: `LOADM"NAME",,R`. |

`docs/cassette.md` is the design behind all four.

What the project's own tests are built on — the MAME corpus, the boot
comparison, the video and probe captures — is in `to7-dev-tools`.
