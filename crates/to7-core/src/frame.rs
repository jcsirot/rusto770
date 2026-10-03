//! Where the beam is, and the 50 Hz signal that comes off it.
//!
//! This is the one part of the machine that moves on its own. Everything else
//! answers the CPU; this counts cycles whether anybody is looking or not, and
//! [`crate::Clocked`] is how the cycles reach it.
//!
//! # The geometry, and where the numbers come from
//!
//! MAME's `to_video.h` gives the picture's shape and `to_video.cpp` the timing
//! that hangs off it:
//!
//! ```text
//! THOM_BORDER_HEIGHT   47      lines of top border
//! THOM_ACTIVE_HEIGHT  200      lines of picture
//! 312 lines a frame, 64 us a line
//! ```
//!
//! 312 x 64 = 19 968 microseconds a frame — **50.08 Hz, not 50**. The `to770`
//! driver clocks its `MC6809E` at 1 MHz, so one microsecond is one CPU cycle
//! and [`CYCLES_PER_FRAME`] is that same 19 968.
//!
//! The frame's origin is the screen's vertical blank: `thom_vblank` resets
//! `m_video_timer` to zero there, and every position below is measured from
//! it.
//!
//! # The 16 MHz that is not here
//!
//! The video device is clocked at 16 MHz and `screen().set_raw` is given 1024
//! pixels a line, so it is tempting to think the beam counter counts at 16
//! times the CPU's rate. **It does not.** `get_vsignal` works in whole
//! microseconds — `video_elapsed()` divides down to them — and derives every
//! signal from that. The 16 MHz belongs to the screen's raster, not to the
//! counter the CPU can read. See [`Position::count`], where the unit is
//! pinned.
//!
//! # `INIT` is inverted between the wire and the register
//!
//! Two things in MAME are both called `init` and they are **opposites**:
//!
//! * the wire. `thom_vblank` arms `m_init_timer` for [`INIT_FALLS`] with no
//!   parameter, so `set_init` fires with `init = 0` and drives the callback
//!   low; it then re-arms for `64 * ACTIVE_HEIGHT - 24` later with `1 - init`,
//!   which drives it high again at [`INIT_RISES`]. The callback is wired
//!   straight to the system PIA's `CA1` — `thomson.cpp`, `to770` machine
//!   configuration — so **`CA1` is low across the active area**;
//! * the register bit. `get_vsignal` computes
//!   `init = gpl < 64 * ACTIVE_HEIGHT - 24` on a `gpl` measured *from*
//!   [`INIT_FALLS`], which is **true** across that same active area, and
//!   `gatearray_r` offset 3 returns it in bit 7.
//!
//! So the bit the CPU reads is the complement of the level on the pin. That
//! reads like a bug and may well be one, but MAME is the oracle here and both
//! halves are reproduced as they are. If a trace ever disagrees, this is the
//! paragraph to come back to.
//!
//! # From time to place, and back again
//!
//! [`Position::at`] answers "where is the beam at cycle *c*", which is what
//! the gate array reports. The light pen asks the other question — "at what
//! cycle does the beam reach the point this thing is aimed at" — and that is
//! [`Point::cycle`].
//!
//! **The two are not inverses everywhere, and the reason is in the geometry
//! rather than in the code.** A line is [`CYCLES_PER_LINE`] cycles long and
//! only [`VISIBLE_CYCLES_PER_LINE`] of them carry pixels, so the beam spends
//! the remaining 24 outside the picture while `count` keeps counting eight
//! pixels a cycle. `count` therefore runs past the end of its line and
//! collides with the start of the next: line 0 column 40 and line 1 column 0
//! are both 320. A `count` on its own cannot say which of the two it came
//! from, so [`Position::point`] reads it the only way it can — as a pixel of
//! the picture — and a cycle from the invisible tail of a line comes back 24
//! cycles later than it went in, on the line below.
//!
//! That is not a defect to correct. It is what the counter does, it is what
//! the round-trip test measures over a whole frame, and it is why a light pen
//! aimed at the picture is exact while the same arithmetic applied to the
//! blanking interval is not.

/// Cycles in one scanline, at the 1 MHz the `to770` gives its CPU.
pub const CYCLES_PER_LINE: u32 = 64;

/// Lines in one frame, border included. `screen().set_raw(..., 312, ...)`.
pub const LINES_PER_FRAME: u32 = 312;

/// Cycles in one frame: 19 968, and therefore 50.08 Hz.
pub const CYCLES_PER_FRAME: u32 = CYCLES_PER_LINE * LINES_PER_FRAME;

/// Lines of border above the picture. `THOM_BORDER_HEIGHT`.
pub const BORDER_HEIGHT: u32 = 47;

/// Lines of picture. `THOM_ACTIVE_HEIGHT`.
pub const ACTIVE_HEIGHT: u32 = 200;

/// Pixels across one line of picture. `THOM_ACTIVE_WIDTH`.
pub const ACTIVE_WIDTH: u32 = 320;

/// How many pixels the beam covers in one cycle: eight.
///
/// `v.count = v.line * 320 + (gpl & 63) * 8` in `get_vsignal` — the eight is
/// there, and it is the whole reason the pen's horizontal resolution is a
/// character cell rather than a pixel.
pub const PIXELS_PER_CYCLE: u32 = 8;

/// How many of a line's cycles carry picture: 320 / 8 = 40.
///
/// The other 24 are blanking, and they are what makes [`Position::at`] and
/// [`Point::cycle`] inverses only inside the picture. See the module docs.
pub const VISIBLE_CYCLES_PER_LINE: u32 = ACTIVE_WIDTH / PIXELS_PER_CYCLE;

/// Where in the frame `CA1` goes low: `64 * THOM_BORDER_HEIGHT + 7`.
///
/// The seven is MAME's and unexplained there; it is transcribed rather than
/// rounded off.
pub const INIT_FALLS: u32 = CYCLES_PER_LINE * BORDER_HEIGHT + 7;

/// Where it goes high again: `64 * THOM_ACTIVE_HEIGHT - 24` later.
pub const INIT_RISES: u32 = INIT_FALLS + CYCLES_PER_LINE * ACTIVE_HEIGHT - 24;

/// How far ahead of ours MAME's frame clock runs, in cycles.
///
/// **Measured, not derived.** Our frame's origin is the CPU's reset; MAME's is
/// its screen's vertical blank, and nothing makes the two coincide by
/// construction. So the offset was asked of the oracle: MAME's four gate-array
/// registers were dumped at a known cycle and compared against ours, twice,
/// with the BASIC cartridge in the slot.
///
/// | configuration | at cycle | how far MAME's beam was ahead |
/// |---|---|---|
/// | BASIC 1.0 | 1 536 010 | 1 cycle |
/// | BASIC 1.0 | 2 048 009 | 1 cycle |
/// | empty slot | 2 048 011 | 1 cycle |
///
/// Half a million cycles apart, two configurations, and the same answer: it is
/// a phase and not a drift — the two clocks run at the same rate, as they must,
/// both being 19 968 cycles of the same 1 MHz. With it applied, all four
/// registers agree exactly at all three points.
///
/// **The mechanism is not known.** The reset MAME charges before the first
/// instruction is four cycles, not one, so that is not it. What is known is
/// that applying this puts the beam exactly where the oracle has it, and that
/// it moves the two `INIT` edges by the same cycle — which is the right thing
/// for a single clock that was uniformly late. `to7-dev-tools`' `video` command
/// re-measures it on every capture and says so if it ever moves.
pub const MAME_PHASE: u32 = 1;

/// The four signals the gate array exposes, at one instant.
///
/// Named as MAME names them, because that is what makes them checkable
/// against `get_vsignal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    /// Where the beam is, **in pixels from the top-left of the picture**,
    /// counting 320 to the line: `line * 320 + column * 8`.
    ///
    /// Eight per cycle, not sixteen and not one — a line is 64 cycles and 320
    /// pixels wide. It runs to just over 100 000 and therefore does not fit in
    /// the two registers that report it; the chip returns the low sixteen
    /// bits, and so does [`Position::gatearray`].
    pub count: u32,
    /// Whether the beam is inside a line's active window: `(gpl & 63) <= 40`.
    pub inil: bool,
    /// The register's sense of `INIT`: true across the active area, and
    /// therefore the **complement** of the level on `CA1`. See the module
    /// docs.
    pub init: bool,
    /// Bit 3 of the position within the line, as a flag: `gpl & 8`.
    pub lt3: bool,
}

impl Position {
    /// Where the beam is at `cycle` cycles into the frame.
    ///
    /// `get_vsignal`, transcribed: the position is measured from
    /// [`INIT_FALLS`] rather than from the frame's start, wrapping into the
    /// previous frame's tail for the border above it.
    ///
    /// A free function of the cycle rather than a method on [`Timing`],
    /// because that is what it is: two machines at the same cycle have the
    /// same beam, and [`Timing::position`] is this called with the clock's
    /// own cycle.
    #[must_use]
    pub const fn at(cycle: u32) -> Self {
        // MAME's `gpl`: microseconds since the top border ended, and one
        // microsecond is one cycle here.
        let gpl = (cycle + CYCLES_PER_FRAME - INIT_FALLS) % CYCLES_PER_FRAME;
        let column = gpl % CYCLES_PER_LINE;
        let line = gpl / CYCLES_PER_LINE;
        Self {
            count: line * ACTIVE_WIDTH + column * PIXELS_PER_CYCLE,
            inil: column <= 40,
            init: gpl < CYCLES_PER_LINE * ACTIVE_HEIGHT - 24,
            lt3: gpl & 8 != 0,
        }
    }

    /// Which pixel of the picture [`Position::count`] names, if any.
    ///
    /// Reading the counter back as a pixel is the only thing that can be done
    /// with it — 320 to the line is the whole of its structure — and it is
    /// therefore **not** an inverse of [`Position::at`] outside the picture.
    /// A count taken from a line's blanking tail decodes as a pixel of the
    /// line below, and a count from the border decodes as nothing at all.
    /// The module docs say why, and the round-trip test measures it.
    #[must_use]
    pub const fn point(&self) -> Option<Point> {
        Point::new(
            (self.count % ACTIVE_WIDTH) as u16,
            (self.count / ACTIVE_WIDTH) as u16,
        )
    }

    /// One of the gate array's four registers, `offset` being the address's
    /// low two bits — `$E7E4` to `$E7E7`.
    ///
    /// `to770_video_device::gatearray_r`, with the light pen unplugged: MAME
    /// answers from the beam whenever `m_lightpen` is clear, and nothing on
    /// this machine sets it.
    #[must_use]
    pub const fn gatearray(&self, offset: u16) -> u8 {
        match offset & 3 {
            0 => ((self.count >> 8) & 0xFF) as u8,
            1 => (self.count & 0xFF) as u8,
            2 => ((self.lt3 as u8) << 7) | ((self.inil as u8) << 6),
            _ => (self.init as u8) << 7,
        }
    }
}

/// A pixel of the picture, and the instant the beam is there.
///
/// The picture only: a `Point` cannot hold a coordinate outside it, which is
/// what [`Point::new`] returning `None` is for. A light pen aimed at the
/// border or off the screen entirely is not a `Point` with odd numbers in it
/// — it is no `Point` at all, and the thing holding one says so with an
/// `Option`.
///
/// A save state reads one back through [`Point::new`], so that promise holds
/// for a point that came out of a file too: a coordinate off the picture is a
/// refusal, not a `Point`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "RawPoint")]
pub struct Point {
    x: u16,
    y: u16,
}

/// A [`Point`] as it comes off the wire, before anyone has checked it.
#[derive(serde::Deserialize)]
pub(crate) struct RawPoint {
    pub(crate) x: u16,
    pub(crate) y: u16,
}

/// A [`Timing`] as it comes off the wire, before anyone has checked it.
#[derive(serde::Deserialize)]
pub(crate) struct RawTiming {
    pub(crate) cycle: u32,
    pub(crate) init: bool,
}

impl TryFrom<RawTiming> for Timing {
    type Error = &'static str;

    fn try_from(raw: RawTiming) -> Result<Self, Self::Error> {
        if raw.cycle < CYCLES_PER_FRAME {
            Ok(Self {
                cycle: raw.cycle,
                init: raw.init,
            })
        } else {
            Err("a beam past the end of its frame")
        }
    }
}

impl TryFrom<RawPoint> for Point {
    type Error = &'static str;

    fn try_from(raw: RawPoint) -> Result<Self, Self::Error> {
        Self::new(raw.x, raw.y).ok_or("a light pen point outside the picture")
    }
}

impl Point {
    /// A pixel of the picture, or `None` if that is not where it is.
    #[must_use]
    pub const fn new(x: u16, y: u16) -> Option<Self> {
        if (x as u32) < ACTIVE_WIDTH && (y as u32) < ACTIVE_HEIGHT {
            Some(Self { x, y })
        } else {
            None
        }
    }

    /// Pixels from the left of the picture, below [`ACTIVE_WIDTH`].
    #[must_use]
    pub const fn x(&self) -> u16 {
        self.x
    }

    /// Lines from the top of the picture, below [`ACTIVE_HEIGHT`].
    #[must_use]
    pub const fn y(&self) -> u16 {
        self.y
    }

    /// Where in the frame the beam covers this pixel, in cycles from the
    /// frame's origin.
    ///
    /// The inverse of [`Position::at`], and the whole geometry of the light
    /// pen. It is exact in one direction and quantised in the other: the beam
    /// covers [`PIXELS_PER_CYCLE`] pixels in one cycle, so every eight
    /// horizontally adjacent points share a cycle, and a round trip through
    /// [`Position::at`] comes back at the left edge of that group of eight.
    ///
    /// Nothing here can wrap into another frame's worth of cycles: a point of
    /// the picture is inside the active area by construction, and the active
    /// area is one contiguous run of [`INIT_FALLS`] onwards.
    #[must_use]
    pub const fn cycle(&self) -> u32 {
        let gpl = self.y as u32 * CYCLES_PER_LINE + self.x as u32 / PIXELS_PER_CYCLE;
        (gpl + INIT_FALLS) % CYCLES_PER_FRAME
    }
}

/// The frame clock: one counter, and everything derived from it.
///
/// It holds no state but the cycle within the frame, so two machines at the
/// same cycle have the same signals — there is nothing here to drift.
///
/// It is also everything a save state needs of the beam: two plain fields, and
/// nothing cached. A cycle at or past [`CYCLES_PER_FRAME`] is refused on the
/// way back in, because every method here assumes it cannot happen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "RawTiming")]
pub struct Timing {
    /// Cycles since the start of the frame, always below [`CYCLES_PER_FRAME`].
    cycle: u32,
    /// The level on `CA1`, held rather than derived. See
    /// [`Timing::init_line`].
    init: bool,
}

impl Timing {
    /// A frame clock at its origin, which is the vertical blank, with `CA1`
    /// low — the level MAME's PIA holds before the video device has driven it.
    ///
    /// The origin, not the machine's power-on: a TO7/70 starts at
    /// [`MAME_PHASE`], and [`Timing::at`] is how it says so. Everything in
    /// this module that is pure geometry is measured from here.
    #[must_use]
    pub const fn new() -> Self {
        Self::at(0)
    }

    /// A frame clock started `cycle` cycles into the frame.
    #[must_use]
    pub const fn at(cycle: u32) -> Self {
        Self {
            cycle: cycle % CYCLES_PER_FRAME,
            init: false,
        }
    }

    /// Where we are in the frame.
    #[must_use]
    pub const fn cycle(&self) -> u32 {
        self.cycle
    }

    /// Advances the beam by `cycles`, driving `CA1` at the edges it crosses.
    ///
    /// The modulo is what makes this a *clock* rather than a counter: a frame
    /// ends and the next begins, and nothing outside has to know when.
    pub const fn advance(&mut self, cycles: u32) {
        let before = self.cycle;
        self.cycle = (before + cycles % CYCLES_PER_FRAME) % CYCLES_PER_FRAME;

        if cycles >= CYCLES_PER_FRAME {
            // A whole frame in one step crosses both edges, and which came
            // last is just where the beam ended up.
            self.init = self.steady_level();
            return;
        }
        if crossed(before, self.cycle, INIT_FALLS) {
            self.init = false;
        }
        if crossed(before, self.cycle, INIT_RISES) {
            self.init = true;
        }
    }

    /// The level on `CA1` right now: **low across the active area**.
    ///
    /// The wire, not the register bit — see the module docs for why those are
    /// not the same thing.
    ///
    /// Held rather than computed, and the difference shows exactly once. MAME
    /// drives this pin from two scheduled callbacks, so between power-on and
    /// the first falling edge the pin has **never been driven** and the PIA's
    /// own `ca1` is still low — even though the beam is in the top border,
    /// where the steady level is high. A machine that computed the level from
    /// the beam would raise `CA1` on its very first instruction and hand the
    /// system PIA a rising edge that the real one never sees. After that first
    /// falling edge the two agree for ever.
    #[must_use]
    pub const fn init_line(&self) -> bool {
        self.init
    }

    /// What the level would be if the pin had always been driven: high outside
    /// the active area.
    const fn steady_level(self) -> bool {
        !(self.cycle >= INIT_FALLS && self.cycle < INIT_RISES)
    }

    /// Everything the gate array can be asked about the beam, right now.
    ///
    /// The arithmetic is [`Position::at`]'s; this only supplies the cycle.
    #[must_use]
    pub const fn position(&self) -> Position {
        Position::at(self.cycle)
    }
}

/// Whether advancing from `before` to `after` passed `edge`.
///
/// Half-open at the start and closed at the end — an advance that lands
/// exactly on the edge has crossed it — and it wraps, because a frame does.
///
/// Visible to the crate because the light pen crosses edges of its own and
/// must do it the same way: a tick advances the beam in one lump, so anything
/// that happens at a cycle *inside* the tick has to be noticed as an edge that
/// was passed rather than as a state evaluated at the end.
pub(crate) const fn crossed(before: u32, after: u32, edge: u32) -> bool {
    let span = (after + CYCLES_PER_FRAME - before) % CYCLES_PER_FRAME;
    let distance = (edge + CYCLES_PER_FRAME - before) % CYCLES_PER_FRAME;
    distance != 0 && distance <= span
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two edges are where MAME's two timer arms put them, and a frame is
    /// 19 968 cycles.
    #[test]
    fn the_two_edges_are_where_mames_arithmetic_puts_them() {
        assert_eq!(CYCLES_PER_FRAME, 19_968);
        assert_eq!(INIT_FALLS, 3015, "64 * 47 + 7");
        assert_eq!(INIT_RISES, 15_791, "3015 + 64 * 200 - 24");
    }

    /// A frame's worth of positions, checked against the level rule rather
    /// than against a second copy of the arithmetic: `CA1` is low from the
    /// falling edge up to but excluding the rising one, and high everywhere
    /// else — **from the second frame on**. The first is the exception the
    /// held level exists for, and the test below is about that.
    #[test]
    fn ca1_is_low_across_the_active_area_and_high_around_it() {
        let mut t = Timing::new();
        t.advance(CYCLES_PER_FRAME);
        for cycle in 0..CYCLES_PER_FRAME {
            let active = (INIT_FALLS..INIT_RISES).contains(&cycle);
            assert_eq!(t.init_line(), !active, "at cycle {cycle}");
            t.advance(1);
        }
        assert_eq!(t.cycle(), 0, "and the frame has come round");
    }

    /// Power-on to the first falling edge: the pin has never been driven, so
    /// it is low even though the beam is in the top border. Getting this wrong
    /// hands the system PIA a rising edge on the machine's first instruction,
    /// which MAME never produces.
    #[test]
    fn ca1_stays_low_until_the_first_falling_edge_has_driven_it() {
        let mut t = Timing::new();
        assert!(!t.init_line(), "undriven at power-on");
        for cycle in 1..=INIT_RISES {
            t.advance(1);
            assert_eq!(
                t.init_line(),
                cycle >= INIT_RISES,
                "the first frame is low all through, up to the rising edge at \
                 cycle {cycle}"
            );
        }
    }

    /// Several frames, not one: an off-by-one-frame error is invisible in a
    /// single period, and the point of the modulo is that it repeats.
    #[test]
    fn the_edges_repeat_every_frame_for_several_frames() {
        let mut t = Timing::new();
        let mut falling = Vec::new();
        let mut rising = Vec::new();
        let mut before = t.init_line();
        for cycle in 1..=5 * CYCLES_PER_FRAME {
            t.advance(1);
            let now = t.init_line();
            if before && !now {
                falling.push(cycle);
            }
            if !before && now {
                rising.push(cycle);
            }
            before = now;
        }

        // The first falling edge changes nothing — the pin was already low —
        // so the falls counted here start with the second frame's.
        let expected_falls: Vec<u32> = (1..5).map(|f| f * CYCLES_PER_FRAME + INIT_FALLS).collect();
        let expected_rises: Vec<u32> = (0..5).map(|f| f * CYCLES_PER_FRAME + INIT_RISES).collect();
        assert_eq!(falling, expected_falls);
        assert_eq!(rising, expected_rises);
    }

    /// The beam's position at a cycle the geometry can be checked by hand:
    /// one line into the picture, eight cycles along.
    #[test]
    fn the_beam_is_where_the_geometry_says() {
        let mut t = Timing::new();
        t.advance(INIT_FALLS);
        assert_eq!(t.position().count, 0, "the top-left of the picture");

        t.advance(CYCLES_PER_LINE);
        assert_eq!(t.position().count, ACTIVE_WIDTH, "one line down");

        t.advance(8);
        assert_eq!(
            t.position().count,
            ACTIVE_WIDTH + 64,
            "eight cycles is eight times eight pixels"
        );
    }

    /// It wraps with the frame, and the border above the picture reads as the
    /// tail of the previous one — which is what measuring from the falling
    /// edge means.
    #[test]
    fn the_position_wraps_with_the_frame() {
        let mut t = Timing::new();
        let at_origin = t.position();
        t.advance(CYCLES_PER_FRAME);
        assert_eq!(t.position(), at_origin, "a whole frame changes nothing");

        // Cycle zero is 3015 cycles *before* the falling edge, so it sits at
        // the end of the wrapped range: 19968 - 3015 = 16953 in, which is
        // line 264.
        assert_eq!(at_origin.count, 264 * ACTIVE_WIDTH + 57 * 8);
    }

    /// The four registers, against `gatearray_r` read arm by arm.
    #[test]
    fn the_four_gate_array_registers_report_the_position() {
        let mut t = Timing::new();
        // A cycle inside the picture, chosen so that every field is
        // distinguishable: two lines down, four columns along.
        t.advance(INIT_FALLS + 2 * CYCLES_PER_LINE + 4);
        let p = t.position();
        assert_eq!(p.count, 2 * ACTIVE_WIDTH + 32);
        assert!(p.inil, "column 4 is inside the active window");
        assert!(p.init, "and inside the active area");
        assert!(!p.lt3, "bit 3 of column 4 is clear");

        assert_eq!(p.gatearray(0), ((p.count >> 8) & 0xFF) as u8);
        assert_eq!(p.gatearray(1), (p.count & 0xFF) as u8);
        assert_eq!(p.gatearray(2), 0x40, "inil alone");
        assert_eq!(p.gatearray(3), 0x80, "init alone");
    }

    /// `inil` marks the 41 columns of the active window, and `lt3` is bit 3
    /// of the column — both checked across a whole line rather than sampled.
    #[test]
    fn inil_and_lt3_follow_the_column_across_a_line() {
        let mut t = Timing::new();
        t.advance(INIT_FALLS);
        for column in 0..CYCLES_PER_LINE {
            let p = t.position();
            assert_eq!(p.inil, column <= 40, "at column {column}");
            assert_eq!(p.lt3, column & 8 != 0, "at column {column}");
            t.advance(1);
        }
    }

    /// The register's `INIT` is the complement of the line's, everywhere.
    /// This is the inversion the module docs argue about, pinned so that
    /// nobody "fixes" one half alone.
    #[test]
    fn the_register_bit_is_the_complement_of_the_line() {
        let mut t = Timing::new();
        // Past the first frame, where the line has not been driven yet.
        t.advance(CYCLES_PER_FRAME);
        for cycle in 0..CYCLES_PER_FRAME {
            assert_eq!(
                t.position().init,
                !t.init_line(),
                "the two senses of INIT disagree at cycle {cycle}"
            );
            t.advance(1);
        }
    }

    /// The round trip, over every cycle of a whole frame.
    ///
    /// `cycle -> Position -> Point -> cycle` is the identity **inside the
    /// picture**, which is the claim the light pen rests on: aim it at a
    /// pixel, work out when the beam gets there, read the counter then, and
    /// the pixel comes back. Twenty thousand cases and no sampling, because
    /// an off-by-one in this geometry is what would put the pen a character
    /// cell to the left and nothing else would notice.
    ///
    /// Outside the picture the trip is **not** the identity, and the exact
    /// amount by which it is not is pinned here rather than left as a
    /// disclaimer: a cycle from a line's 24 blanking cycles comes back 24
    /// cycles later, as a pixel of the line below. See the module docs.
    #[test]
    fn the_round_trip_is_exact_inside_the_picture_and_pins_its_aliasing_outside() {
        let mut inside = 0;
        let mut aliased = 0;
        let mut nowhere = 0;

        for cycle in 0..CYCLES_PER_FRAME {
            let gpl = (cycle + CYCLES_PER_FRAME - INIT_FALLS) % CYCLES_PER_FRAME;
            let (line, column) = (gpl / CYCLES_PER_LINE, gpl % CYCLES_PER_LINE);
            // The definition, not a second copy of the arithmetic: the beam
            // is on a pixel exactly when it is on one of the picture's lines
            // and in the part of that line that carries pixels.
            let visible = line < ACTIVE_HEIGHT && column < VISIBLE_CYCLES_PER_LINE;

            match Position::at(cycle).point() {
                Some(point) if visible => {
                    assert_eq!(
                        point.cycle(),
                        cycle,
                        "the round trip is not the identity at cycle {cycle}"
                    );
                    assert_eq!(u32::from(point.x()), column * PIXELS_PER_CYCLE);
                    assert_eq!(u32::from(point.y()), line);
                    inside += 1;
                }
                Some(point) => {
                    // The blanking tail of a line that has a line below it.
                    assert!(column >= VISIBLE_CYCLES_PER_LINE);
                    assert_eq!(u32::from(point.y()), line + 1, "at cycle {cycle}");
                    assert_eq!(
                        point.cycle(),
                        cycle + CYCLES_PER_LINE - VISIBLE_CYCLES_PER_LINE,
                        "the aliasing is 24 cycles, at cycle {cycle}"
                    );
                    aliased += 1;
                }
                None => {
                    assert!(
                        !visible,
                        "cycle {cycle} is on a pixel and decoded as nothing"
                    );
                    nowhere += 1;
                }
            }
        }

        assert_eq!(
            inside,
            ACTIVE_HEIGHT * VISIBLE_CYCLES_PER_LINE,
            "8000 cycles carry pixels"
        );
        assert_eq!(
            aliased,
            (ACTIVE_HEIGHT - 1) * (CYCLES_PER_LINE - VISIBLE_CYCLES_PER_LINE),
            "every picture line but the last has 24 that alias onto the next"
        );
        assert_eq!(
            inside + aliased + nowhere,
            CYCLES_PER_FRAME,
            "and every cycle of the frame was accounted for"
        );
    }

    /// The other direction, over every pixel of the picture: a point has a
    /// cycle, and the beam at that cycle is on that point — to within the
    /// eight pixels a cycle covers.
    ///
    /// That quantisation is the light pen's horizontal resolution, and it is
    /// the hardware's rather than ours: `count` counts eight to the cycle.
    #[test]
    fn every_pixel_has_a_cycle_and_comes_back_as_its_group_of_eight() {
        for y in 0..ACTIVE_HEIGHT as u16 {
            for x in 0..ACTIVE_WIDTH as u16 {
                let point = Point::new(x, y).expect("a pixel of the picture");
                let position = Position::at(point.cycle());
                assert_eq!(
                    position.count,
                    u32::from(y) * ACTIVE_WIDTH + u32::from(x & !7),
                    "the counter at ({x}, {y})"
                );
                assert_eq!(
                    position.point(),
                    Point::new(x & !7, y),
                    "({x}, {y}) comes back at the left edge of its cell"
                );
                assert!(position.init, "and the beam is in the active area");
                assert!(position.inil, "and inside the line's active window");
            }
        }
    }

    /// A `Point` is a pixel of the picture and nothing else, so that "off the
    /// screen" cannot be smuggled in as a coordinate.
    #[test]
    fn a_point_refuses_everything_outside_the_picture() {
        assert!(Point::new(0, 0).is_some());
        assert!(Point::new(319, 199).is_some());
        assert!(Point::new(320, 199).is_none(), "one pixel too far right");
        assert!(Point::new(319, 200).is_none(), "one line too far down");
        assert!(Point::new(u16::MAX, u16::MAX).is_none());
    }

    /// The top-left of the picture is the falling edge, which is where the
    /// whole geometry is anchored.
    #[test]
    fn the_first_pixel_is_the_falling_edge_and_the_last_is_where_it_should_be() {
        assert_eq!(Point::new(0, 0).unwrap().cycle(), INIT_FALLS);
        assert_eq!(
            Point::new(319, 199).unwrap().cycle(),
            INIT_FALLS + 199 * CYCLES_PER_LINE + 39,
            "the last pixel of the last line, in the 40th of its cycles"
        );
    }

    /// A tick longer than a frame is not something an instruction can do, but
    /// the arithmetic must not overflow if one ever does.
    #[test]
    fn advancing_by_more_than_a_frame_still_lands_in_one() {
        let mut t = Timing::new();
        t.advance(3 * CYCLES_PER_FRAME + 100);
        assert_eq!(t.cycle(), 100);
        t.advance(u32::MAX);
        assert!(t.cycle() < CYCLES_PER_FRAME);
    }
}
