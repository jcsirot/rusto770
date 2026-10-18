# to7-core: design notes

Design decisions behind the `to7-core` crate, the approximations it makes and
the questions it leaves open. The source comments say what the code does; this
document says why it is shaped that way. How each part was checked is in
[verification.md](verification.md). The cassette signal and the `.k7` layout are
in [cassette.md](cassette.md), and the save-state file in
[savestate.md](savestate.md).

## Contents

1. [Scope](#scope)
2. [The clock](#the-clock)
3. [The memory map](#the-memory-map)
4. [The MC6846](#the-mc6846)
5. [The PIAs](#the-pias)
6. [Video and the beam](#video-and-the-beam)
7. [The keyboard](#the-keyboard)
8. [The light pen](#the-light-pen)
9. [The cartridge](#the-cartridge)
10. [The cassette](#the-cassette)
11. [Sound](#sound)
12. [Save states](#save-states)
13. [Departures from MAME](#departures-from-mame)
14. [Known open questions](#known-open-questions)

## Scope

`to7-core` is the machine around the CPU. It depends on `m6809` and on `serde`,
for the derives, and on nothing else, because it is linked into a frontend and
stays as light as the CPU crate.

**It opens no file.** The ROMs, the cartridge and the cassette arrive as bytes
or as a `Tape`, so a machine can be built in a test without a romset. The ROMs
the frontend embeds and the images it loads are not this crate's business.

**It stops at the machine's own outputs.** The picture is 320 x 200 palette
indices plus the border's, computed on demand, and turning that into an image is
the tools' job: the crate takes no image dependency. The sound is `f32` samples
at the rate it was asked for, and the sound card is the frontend's. A save state
is a value that derives `Serialize`; its format is `to7-files`'.

## The clock

Six things move with time: the beam, the 50 Hz signal it puts on the system
PIA's `CA1` (19 968 cycles a frame, so 50.08 Hz), the MC6846's timer, the light
pen's pulses (scheduled on the beam, and delivered on `CB1`), the tape (while
its motor line says so) and the speaker (once someone listens). They
advance by catch-up at instruction boundaries, driven by a single `step` on a
`System` that owns the CPU as well as the machine.

**Catch-up at instruction level.** `System::step` runs the instruction and then
advances every peripheral by what it cost: no event queue, nothing
sub-instruction. A peripheral therefore moves in one lump at the end of an
instruction. An instruction that reads the beam counter sees where the beam was
when it started, up to a couple of dozen cycles (about three character cells of
beam) behind the truth, and an edge the tick crosses is seen at the boundary
rather than at the cycle it happened on.

This answers the question of how fine cycle accuracy must be for the machine
without answering it for the CPU. `Cpu::step` still returns one `Step` per
call, so the finer model remains available (see [m6809.md](m6809.md#cycles)).

**The interrupt is seen next time.** The instruction runs and the peripherals
advance afterwards. The CPU samples its lines at the start of a step, so a line
raised by the tick is taken at the next instruction boundary, which is the
boundary a real 6809 samples on. Reversing the order would let an instruction be
interrupted by a peripheral it had not yet let run.

**The machine owns the CPU.** An interface with a synchronisation step for the
caller to remember is one that will be forgotten, which is the argument
`m6809` makes about the interrupt lines. So there is one `step`, it belongs to
the thing that owns both halves, and `System` exposes the CPU by shared
reference only: everything a caller needs to read is reachable, and stepping
the CPU behind the peripherals' back is not. A tool that needs to interpose on
the bus implements `Clocked` on its wrapper and passes the cycles through, as
`to7-dev-tools`' `Watched` does.

`Clocked` is separate from `Bus` because they answer different questions: `Bus`
is what the CPU asks, `Clocked` is what the clock tells.

## The memory map

The map is transcribed from MAME's `to770_map` and checked against a dump of a
freshly started `to770`; `regions.rs` states it as a table, and its tests check
the table against the decoder.

**Unbuilt peripherals read zero and drop writes.** The boot comparator stops at
the first divergence from MAME, so an unimplemented peripheral the monitor
depends on announces itself with an address, and that address says what to build
next. `UNMAPPED` (a bus with nothing on it) and `UNBUILT` (a placeholder for a
chip that exists) are both zero but kept apart, so that one turning out wrong
does not move the other. A real undriven bus usually reads `$FF`; MAME returns
zero for `$E000-$E7BF`, and MAME is what the comparator scores against.

**RAM powers on at `$FF`.** That is a fact about the oracle, dumped from a
freshly started `to770` with `save ram.bin,0x0000,0x10000`, and not about the
hardware, whose DRAM comes up holding whatever it feels like. It matters
because the monitor reads RAM it has never written: its fourth instruction
tests `$60FE` for the warm-boot marker `$A55A`.

**The PIAs' select lines are crossed.** The four registers of each are not in
the datasheet's order, and a 6821 implemented faithfully then mapped in the
canonical order puts the control registers where the monitor expects data. It
looks like a PIA answering nonsense, not like an addressing mistake. The table
`REGISTERS` pins MAME's `read_alt`, written out because a table can be read
against the datasheet and a bit-twiddle cannot.

**The bank-select encoding is MAME's model of open lines.** The RAM bank is the
complement of port B's direction register (`port_b_z_mask()`, `~ddr_b`),
decoded over its top five bits. No hardware document was found to corroborate
it. It is taken as given because MAME is the oracle, and a divergence would
show loudly.

**The two IRQ lines are levels.** The system PIA drives `FIRQ`, and the game PIA
and the MC6846 drive `IRQ` (MAME's `to7_base`: `mainfirq` and `mainirq`). They
are computed from the flags the chips hold, and only `Machine::tick` advances
the chips.

**`peek` reads without side effects.** Reading a PIA data register clears
interrupt flags and reading `$0000-$0003` with a cartridge selects a bank, so
anything that looks at memory to diagnose the machine must not come through
`Bus::read`. MAME draws the same line: `to7_cartridge_r` switches banks only
when `!machine().side_effects_disabled()`.

**The video window page is polled.** `follow_the_port` runs after every write to
the MC6846, rather than being a callback: there is one owner of both, and a poll
cannot be forgotten at construction the way a callback registration can.

## The MC6846

**The port is worth doing properly.** One bit of it moves 8 KB of memory: bit 0
selects which video page appears at `$4000-$5FFF`. Latching that bit alone would
be a few lines shorter and wrong in two ways the monitor exercises: a pin drives
its value only when the direction register says it is an output, and the port
comes up held in reset (`PCR` bit 7), ignoring writes to `PDR` and `DDR` until
the program clears it.

**The input pins are supplied to the read, not stored**, here and in the PIAs.
A `set_input` the machine calls whenever something changes is a second copy of a
value that can go stale, and going stale is silent. The keyboard shows why:
which row answers depends on what port B is driving at the moment of the read.

**The timer is a delay.** MAME models it as a delay rather than a decrementing
register, and `remaining` and `counter` are that delay and its division by the
prescaler, so the count and the interrupt cannot come from two sets of
arithmetic that drift apart.

**Unimplemented timer modes stop the timer.** The frequency and pulse-width
comparison modes, the external clock, the gate input and `CP1` latching are
absent here and in MAME, which logs and stops. Treating them as continuous
would produce interrupts the oracle does not produce, so the timer stops and
`unimplemented_mode` lets a tool report it instead of a divergence nobody can
explain. It is not an error and not a panic: the machine has to keep running.

**`CP2` ignores the port's reset.** MAME moves `CP2` after the reset block
rather than inside it, so unlike `PDR` and `DDR` it obeys a `PCR` written with
bit 7 set.

**The status flag is acknowledged by a gesture.** Reading `CSR` arms the
clearing and reading either counter register performs it. Bit 7, the composite
flag, is derived from the sources rather than stored (MAME stores it and
refreshes it in `update_irq`), so the bit and `irq()` cannot disagree.

**The output pins are polled** by the machine after every write, for the same
reason as the video page.

## The PIAs

**The acknowledgement is the read and nothing else.** Reading a peripheral data
register clears both interrupt flags of that half, and a handler that forgets
the read re-enters for ever. This is the first code in the project that needs
`Bus::read` to take `&mut self`.

**The `C2` pin reads high unless an output pulls it low** (MAME's
`ca2_output_z`). The cassette motor hangs off it, and a PIA out of reset has its
control register at zero, so the pin is high and the motor is off, which is the
state MAME's configuration starts its cassette in. The strobe mode is idle-high
and its pulse is not modelled: a motor wired to a strobed `C2` would never
start, and nothing on this machine does that.

## Video and the beam

**The screen reads both pages, always.** MAME's `m_vpage` is set only by the TO8
and TO9 video devices and stays at zero on a `to770`, so the displayed pages are
the first two whatever the CPU's window shows. A renderer of "the visible page"
would draw the couleur page as shapes every time the monitor left bit 0 clear.

**Three things are taken from MAME**, because they are decided by the hardware
and cannot be reasoned out: the colour encoding (`UPDATE_LOW(to770)`), the
palette (`thom_pal_init`, `thom_configure_palette`) and the border colour
(`to770_timer_port_out`). The palette PROM is `NO_DUMP` in the `to770` romset,
so MAME's values are the source and there is no chip to prefer. Each entry is
twelve bits, blue high and red low, and bit 12 of entry 0 is a transparency flag
the code masks off. The gamma is `1/2.8`, the EF9369's; MAME says it is not
verified for the TO7/70, so this is a rendering choice copied from the oracle
and not a measurement.

**The encoding has three parts.** A set bit is the foreground, in the couleur
byte's bits 3-6; the background is bits 0-2 plus bit 7 as its high bit, because
the TO7/70 kept the TO7's encoding and grew a fourth bit into whatever was free.
Both indices are `^ 8`, the pastel bit arriving inverted (`UPDATE_LOW(to9)` is
the same function without the XOR). Bit 7 of the forme byte is the leftmost
pixel. Each of these produces a picture that is wrong rather than obviously
broken.

**The border is carried, not drawn.** It is not in video RAM and says nothing
about what the machine computed. Giving it a size would mean deciding how many
pixels a frame owns; MAME's answer, 56 columns and 47 lines, is a property of
its screen timing and not of the picture. A port reading zero selects index 8,
grey, which is what `to770_video_device::device_reset` sets.

**There is no beam to scan out.** A `Frame` is computed from video RAM when
asked, because nothing in the boot waits for the screen and the beam counter the
gate array reports is a position, not a picture.

**The 16 MHz is not in the counter.** The video device is clocked at 16 MHz and
`screen().set_raw` is given 1024 pixels a line, so it is tempting to think the
beam counter counts at sixteen times the CPU's rate. It does not: `get_vsignal`
works in whole microseconds and derives every signal from that. The 16 MHz
belongs to the screen's raster.

**`INIT` is inverted between the wire and the register.** The pin is low across
the active area; the register bit is true across it. The bit the CPU reads is
the complement of the level on the pin. That reads like a bug and may be one, but
MAME is the oracle and both halves are reproduced as they are. If a trace ever
disagrees, this is the place to come back to.

**`CA1` is held, not derived.** MAME drives the pin from two scheduled
callbacks, so between power-on and the first falling edge the pin has never been
driven and the PIA's `ca1` is still low, though the beam is in the top border
where the steady level is high. A machine that computed the level from the beam
would raise `CA1` on its first instruction and hand the system PIA a rising edge
the real one never sees. After the first falling edge the two agree for ever.

**Time and place are not inverses everywhere.** `Position::at` gives where the
beam is at a cycle and `Point::cycle` the cycle at which it reaches a point. A
line is 64 cycles and only 40 carry pixels, while `count` keeps counting eight
pixels a cycle, so `count` runs past the end of its line and line 0 column 40
and line 1 column 0 are both 320. A `count` cannot say which it came from, so
it is read as a pixel of the picture, and a cycle from the invisible tail of a
line comes back 24 cycles later, on the line below. That is what the counter
does, the round-trip test measures it over a whole frame, and it is why a pen
aimed at the picture is exact while the same arithmetic on the blanking interval
is not. `PIXELS_PER_CYCLE` being eight is also why the pen's horizontal
resolution is a character cell and not a pixel.

**`MAME_PHASE` is measured, not derived.** Our frame's origin is the CPU's
reset and MAME's is its screen's vertical blank, and nothing makes the two
coincide. The offset was asked of the oracle by dumping the four gate-array
registers at known cycles; the measurements are in
[verification.md](verification.md#clock-and-beam). The mechanism is not known.

## The keyboard

**Three facts decide every byte, and none can be seen on an idle machine.** The
idle value (an unpressed row could read `$FF` or `$00`, and getting it backwards
tells the monitor every key is held), the row inversion (MAME reads
`m_io_keyboard[7 - (b_output & 7)]`, a `7 -` that transcribes backwards without
anything complaining) and which bit of port A is which key. With nothing pressed
every row reads the same byte, so a scan distinguishes nothing, and a key has to
be down. `to7-dev-tools`' keyboard probe puts one down on both machines and
compares the scans byte for byte.

**`Measured` and `Transcribed` are different claims.** Four keys in four rows
were measured against MAME, which pins the row, the bit and the polarity. The
other 53 are transcribed from MAME's `INPUT_PORTS`, which is safe only because
the mechanism that interprets the table has been measured. The `Source` column
lets a reader see which claim is which.

**The inversion is applied once**, in `Keyboard::row`. Transcribing it backwards
gives a machine where every key works and every key is in the wrong place, which
is why the probe presses keys at both ends of the matrix. The TO7 ANDs together
every row whose select bit is low; that is a different circuit for a different
machine, and this is the /70's.

**The table is data**: one line per key, readable against MAME's source, not
generated.

## The light pen

**The reading is reconstructed, not remembered.** The natural design records
where the beam was when the pen fired. MAME does not: `gatearray_r` computes
`get_lightpen_vsignal(...)` at the moment of the read from the pen's aimed-at
position. Hence `count = (y + step - 1) * 320 + x + 17`, pixel-exact
horizontally where the beam counter reads to the nearest eight. The 17 is
`TO7_LIGHTPEN_DECAL`, a calibration constant of the real pen that the monitor
stores in `$60D2`.

**The system PIA's port A is not involved.** `to7_sys_porta_in` returns the pen's
position instead of the keyboard, but that is the TO7. The `to770` wires
`to770_sys_porta_in`, which is the keyboard only, and its `CB2` handler is the
video overlay, not the pen.

**`set_lightpen_steps(3)` means four pulses.** The step re-arms itself while
`step < m_lightpen_nb`, so steps 0 to 3 fire, one scan line apart. A real pen
responds over more than one line, and this is how that is modelled. Because the
step is the vertical offset of the reading, the four interrupts of a frame report
four different lines and the monitor's routine gets a small spread, as a real
photodetector would give it.

**The first pulse starts on an even line.** `l.line &= ~1` in `thom_vblank` is
commented there as a hack for the MO6 palette selection, but the code runs for
every machine, so on a TO7/70 the pulses start on an even line whatever the pen
is aimed at. It is kept, because removing it would move the pen by a line for
half the screen. The 7 of `INIT_FALLS` and the 16 of the first pulse's offset
are MAME's and unexplained there; they are transcribed and not rounded.

**The pulse is both edges.** `to7_lightpen_cb` is `cb1_w(1)` then `cb1_w(0)`, so
a PIA armed for either edge sets its flag; the system PIA's `IRQB` goes to
`mainfirq`, so the pen arrives as `FIRQ`, as the 50 Hz signal does through
`CA1`. It fires only while armed. The schedule still runs; it is the pulse that
is suppressed.

**The schedule and the reading use two instants.** The schedule is fixed at the
vertical blank, where `thom_vblank` reads the pen once, while the reading uses
wherever the pen is when read. Keeping them apart is the difference between a
pen that moves smoothly and one whose interrupts arrive on lines it has left.

**An event inside a tick is a crossing.** The pen is the first thing that must
happen at a particular cycle within a tick, and a catch-up tick steps over that
cycle in one lump, so `advance` asks which pulse cycles the tick crossed, with
`frame`'s own `crossed`, shared with `INIT`.

**Off the picture is `None`, and it does not pulse.** MAME's `get_lightpen_pos`
clamps the pen to the screen, an artefact of reading a mouse through an
`IPT_LIGHTGUN` port, so its pen always pulses. A photodetector aimed at nothing
sees no flash. This is the one deliberate departure from the oracle in
`lightpen.rs`.

**The wiring is self-consistent, not compared.** `tests/lightpen.rs` is
transcribed from the MAME sources and checked for self-consistency, which is a
weaker claim than the keyboard's or the beam's (see
[verification.md](verification.md)).

## The cartridge

**The region is 64 KB even when the image is not.** MAME declares
`ROM_REGION(0x10000, "cartridge", 0)` filled with `$39` (the same byte an empty
slot reads) and copies the image over the front. A 16 KB image leaves 48 KB of
filler behind it. The bank register takes two bits whatever the size and MAME
reduces the selection modulo the bank count, so the filler is not reached that
way, but it is reachable by an image shorter than 16 KB, which is legal. So the
type keeps the whole 64 KB. `$39` is `RTS`, so a monitor that jumps into an empty
slot comes straight back.

**An empty image is refused and would be one bank in MAME.** This is a
deliberate divergence, and the only one in the size table: a zero-byte image is a
mistake at the shell and not a cartridge, and MAME's `size <= 0x04000` was not
written with it in mind.

**Nothing tells the machine a cartridge is there.** There is no presence line
and no register: MAME's `to7_update_cart_bank` changes what the window reads and
nothing else. The monitor checks with a checksum that was read off a trace of it
doing so: a sum of the first 26 bytes of the window, seeded with `$55`, checked
against the 27th. The observed values are in
[verification.md](verification.md#cartridge).

**Reading `$0000-$0003` switches banks**, and the byte comes from the bank
showing before it (`to7_cartridge_r` reads `m_cart_rom` first and assigns
`m_thom_cart_bank` after). The handler exists only while something is in the
slot (`if (m_thom_cart_nb_banks)`, true of a one-bank cartridge as of a
four-bank one). The checksum loop reads those four addresses on a four-bank
cartridge, so it is taken across four banks, which is why the read-triggered
switch has to exist even though `basic.m7` has one bank and would not notice.

**The latch stays unreduced**, as MAME's `m_thom_cart_bank` does, and is
reduced modulo the bank count at every use. It latches with no cartridge in the
slot too, because the machine really does latch it.

**The fingerprint covers the region.** It is taken over the bank count and the
64 KB the machine can see, not over the file: two images that differ only in
trailing filler are the same cartridge to the CPU.

## The cassette

The signal's layout is in [cassette.md](cassette.md); these are the decisions.

**There is no cassette file on a real TO7/70.** There is a strip of tape with an
audio-frequency signal and a monitor routine that measures it in a busy loop, so
this module's job is the reverse of a file reader's: it turns bytes into a timed
signal and answers what the pin the ROM watches is holding at a cycle.

**The pin carries a demodulated bit, not the waveform.** The obvious model, a
modulated wave whose zero crossings the ROM counts, is wrong, and MAME says so
above `to7_get_cassette`: the demodulator is in the tape recorder, not in the
software. The pin does not toggle at 6.3 kHz and the ROM is not decoding
frequencies; it measures the width of levels this module produces.

**Both bit periods are 1/900 s.** 5 periods at 4.5 kHz and 7 at 6.3 kHz are both
exactly 1/900 s, so every bit occupies the same time whatever its value and a
bit index is a division. MAME's `TO7_BIT_LENGTH` of 0.001114 s is not that
period; it indexes the speed-hack's bit array and prints a tape's length, and it
is 0.3% longer. Taking it for the bit period would make the signal drift against
itself. The window is `TO7_BIT_LENGTH * 15 / 14`, a little wider than a bit,
looking forward from the position, which is why the demodulated edge arrives a
fraction of a bit before its bit starts. The threshold's margin is two
transitions either side.

**Everything is an integer, in units of 1/63 000 000 s.** Both half-periods and
the CPU's microsecond divide that unit exactly, so no part of this is a float,
nothing accumulates rounding, and a tape an hour long is as exact as one bit.

**The count is analytic, which departs from MAME.** MAME builds a real waveform
at the cassette image's sample rate and reads 40 samples out of it to count sign
changes, so its count carries the artefacts of the resampling. This counts the
transitions of the ideal square wave in the window. On a clean signal the two
agree, because 40 samples across the window is 2.7 samples per half-period and
none is missed. What is not reproduced is MAME's behaviour on a dirty signal,
which it admits it does not handle well.

**Past the end there is silence, and a stopped tape is not silence.** A position
beyond the last bit sees no transitions and the pin reads 0, as MAME's
`get_samples` past the end of the image gives its counter. With the motor off
the pin reads 1, as `to7_get_cassette` returns for `CASSETTE_MOTOR_DISABLED`.

**The tape moves only while the motor runs**, so a tape inserted at reset is
still at its first bit whenever `LOAD` gets round to it. It can be inserted at
any time, unlike the cartridge, because that is what a cassette is.

**Recording is armed.** The machine drives `CTO` whenever the monitor writes, so
a deck that recorded of its own accord would overwrite a tape someone meant to
play. The frontend's `Record` switch is the head being down.

**While recording, the head position is the recorder's cursor.** A tape holds
bits and has nowhere to hold the silence between two blocks, so a silence is not
recorded and the head does not move over it. A tape recorded here is shorter
than the recording took and plays back exactly what was written. That is a
deliberate departure from a real deck. The recorder treats `CTO` standing still
for more than two bits (`SILENCE`) as the end of a burst: between blocks the
monitor leaves the pin still for about a second, 1 069 243 cycles on the
measured recording, which would otherwise decode as nine hundred bits nobody
wrote.

**A `Tape` is built, not parsed**, and is the seam between the parser and the
machine, as `Cartridge` is for a `.m7`: the file's block structure decides where
the synchronisation runs go. In a save state it is packed eight bits to a byte,
because it is by far the largest thing a snapshot can hold.

## Sound

**The machine renders sound to samples at the rate it is asked for, and stops
there.** The two sources are read at every instruction boundary, as the
cassette's lines are: the buzzer on the MC6846's `CP2` (`DAC_1BIT`) and the
6-bit DAC on the game PIA's port B (`DAC_6BIT_R2R`), mixed equally (MAME's
`thomson.cpp` gives each a volume of 0.5). Nothing hooks the writes; each pin
says where it is, every tick. The buzzer is worth a full-scale DAC, so the
speaker sees `0..=126`. There is no mute: MAME's comes from the TO8's MC6846
and is not wired on a `to770`.

**Each sample is the level averaged over its window**, a box filter, and not the
level at one instant. Picking one instant moves every edge to the next sample by
a different amount each time, and a square wave whose edges jitter like that
grows frequencies that have nothing to do with its note: aliasing, which is
audible. An average keeps an edge where it fell. It is not the best filter there
is but it is most of the way there, and it is arithmetic.

**Time is counted without a fraction.** A sample is 20.833 cycles at 48 kHz and
the two do not divide, so a cycle is `rate` units and a sample is a million, the
cassette's trick with a unit that depends on the rate. A sum of fractions
drifts; this cannot, and every cycle lands in exactly one sample.

**A level takes effect at the end of the instruction that set it.** The cycles
are heard at the level from before, since an instruction spends its cycles
before its write takes effect and the machine reads the level at the boundary.
Every change is a few microseconds late, by the same rule.

**A machine makes no sound until it is asked to.** `Machine::enable_sound`
starts the speaker and nothing else does: the tools and comparators run for
millions of cycles and never take a sample, and a speaker that was always on
would fill memory. It starts at the level the pins are at, because a booted
machine rests with the buzzer high and starting from zero would be a step the
first sample heard. A save state does not carry the speaker; a restored machine
is a new one and the frontend asks again.

**The frontend paces on the host's clock and a buffer meets the sound card's.**
The two clocks differ by tens of parts per million. The buffer builds a margin of
three frames before it plays, holds its last sample when it runs dry, and cuts
back to that margin past six frames, so the drift costs one cut every few tens of
minutes rather than one per frame. Frames that `pace` drops are frames the
machine never ran: they leave a short silence and nothing else. A one-pole
high-pass filter at 20 Hz stands in for the board's coupling capacitor and keeps
the buzzer's resting level off the speaker. See `to7-desktop/src/audio.rs` and [to7-desktop.md](to7-desktop.md#sound).

## Save states

**Everything that changes is in, except the speaker; what the machine was built
from is out.** The
ROMs and the cartridge image arrive as bytes at construction, and a save state
must not become a second place they are copied, which is the invariant that
keeps this crate from opening a file. A snapshot names them by `Fingerprint`,
and `System::restore` takes them as construction does and refuses to resume
against ones that do not match. The cassette is included whole, because unlike a
ROM it goes in and out during a session and where the head is on it is what a
save state exists to freeze. A key held down when the snapshot is taken is down
when it comes back: dropping input state quietly is a divergence like any other.

**Nothing is derived and nothing is cached.** Every field is a plain value the
machine holds, checked rather than assumed. `Timing` is a cycle and a level, a
`Frame` is never kept, and the light pen's frame schedule is a field of its own.
The one thing derived, the video page, is recomputed from the MC6846's port on
the way back in, so a snapshot cannot hold a page and a port that disagree. The
RAM bank is not derived the same way (an unknown select code leaves the previous
bank standing), so it is kept.

**The snapshot lives on `System`, not on `Machine`.** A snapshot needs both
halves, and `System` is what owns both. Restoring into a `System` rather than
handing back a `(Cpu, Machine)` pair means the result is ready to step and cannot
be stepped any other way: the rule of [the clock](#the-clock), applied to the one
place a CPU and a machine are put together from outside. The machine's own
snapshot code is in `machine.rs` because the fields are its own and private.

**The crate takes no serialization format.** `Snapshot` derives `Serialize` and
`Deserialize` and nothing more. What the bytes look like (magic, version,
checksum, encoding) is `to7-files`' `savestate`, as a `.k7`'s layout is
`to7-files`' and not `cassette.rs`'. Every piece of state is serialized by the
type that owns it, private fields included, which no crate outside could do.

**The fingerprint hash is hand-written.** A 64-bit FNV-1a is a dozen lines, and a
fingerprint does not need to resist an adversary, only to tell one ROM from
another, so the dependency rule argues against a crate. It is public because
`to7-files` checksums a save file with the same function rather than a second
one.

## Departures from MAME

MAME is the oracle the comparators score against, not an authority. These are
the places where `to7-core` knowingly differs:

- **The light pen aimed off the picture is `None` and never pulses**, where
  MAME clamps it to the screen.
- **An empty cartridge image is refused**, where MAME takes it as one bank.
- **The cassette's transitions are counted analytically** on the ideal wave
  rather than on 40 resampled points, so MAME's behaviour on a dirty signal is
  not reproduced.
- **A tape recorded here omits the silences** between blocks.
- **Unimplemented MC6846 timer modes stop the timer** and are reported, where
  MAME logs and stops. This is the same behaviour made visible.

## Known open questions

- **The bank-select encoding** (`~ddr_b` over the top five bits) is MAME's model
  of open bank-select lines and no hardware document corroborates it.
- **The `C2` strobe mode is not modelled.** A program that used a strobed `C2`
  for the cassette motor would see a motor that never starts, not a silent wrong
  answer.
- **`CP1` and the MC6846's external clock and gate input are not implemented**,
  nor are its comparison modes; only the timer's term of the composite interrupt
  flag can fire.
- **The extension I/O (`$E7D0-$E7FF` beside the gate array) is not built.**
- **The cassette's dirty-signal behaviour** is not reproduced and not tested
  against MAME.
