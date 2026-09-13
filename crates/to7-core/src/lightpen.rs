//! The photodetector on the end of a stylus.
//!
//! A light pen does not measure a position. It measures an **instant**: the
//! beam sweeps past the point the pen is aimed at, the pen sees the flash, and
//! the machine reads its beam counter. The position is inferred from *when* in
//! the frame the pulse arrived, which is why [`crate::frame`] had to exist
//! first.
//!
//! # What MAME actually does on a TO7/70, which is not what one expects
//!
//! Three things were looked up in `to_video.cpp`, `thomson.cpp` and
//! `thomson_m.cpp` rather than assumed, and each of them came back different
//! from the obvious guess.
//!
//! **There is no latch.** The natural design is to record where the beam was
//! when the pen fired and report that. MAME does not: `to770_video_device::
//! gatearray_r` computes `get_lightpen_vsignal(m_lightpen_decal,
//! m_lightpen_step - 1, 0)` at the moment of the *read*, from the pen's
//! aimed-at position, and returns that instead of the live beam. So what the
//! counter reports while the pen is armed is where the pen is pointing,
//! reconstructed — not a memory of an instant. [`LightPen::position`] is that
//! reconstruction, transcribed.
//!
//! It reduces to something simple. With `xdec = 17` and `xdec2 = 0` the three
//! terms of MAME's `count` collapse to
//! **`count = (y + step - 1) * 320 + x + 17`**: the pen reads *pixel*-exact
//! horizontally, where the beam counter reads to the nearest eight. The 17 is
//! `TO7_LIGHTPEN_DECAL`, which `thomson.cpp` says is "horizontal lightpen
//! shift, stored in `$60D2`" — a calibration constant of the real pen, not an
//! emulator's fudge.
//!
//! **The system PIA's port A is not involved.** `to7_sys_porta_in` returns the
//! pen's position instead of the keyboard when the pen is active, and it is
//! tempting to carry that over. It is the **TO7**, not the TO7/70: the
//! `to770` machine configuration wires `to770_sys_porta_in`, which is the
//! keyboard and only ever the keyboard, and its `CB2` handler is the video
//! overlay rather than the pen. On this machine the position is read through
//! the gate array and nowhere else.
//!
//! **`set_lightpen_steps(3)` means four pulses, not three.**
//! `thomson_video_device::lightpen_step` re-arms itself while
//! `step < m_lightpen_nb`, so steps 0, 1, 2 and 3 all fire, 64 microseconds
//! — one scan line — apart. A real pen responds over more than one line, and
//! this is how that is modelled: [`PULSES_PER_FRAME`] interrupts a frame,
//! sweeping the four lines around the one aimed at. And because the step
//! number is the vertical offset the reading is computed with, **the four
//! interrupts of one frame report four different lines**, one apart. The
//! monitor's routine gets a small spread rather than one number, which is
//! what a real photodetector gives it.
//!
//! # The pulse, and what it is wired to
//!
//! `thomson_state::to7_lightpen_cb` is two lines: `cb1_w(1)` then `cb1_w(0)`.
//! Both edges happen, in that order, in no time at all — so a PIA armed for
//! either edge sees its flag set, and which edge the monitor selects does not
//! change whether it fires. The system PIA's `IRQB` goes to `mainfirq`, so the
//! pen arrives at the CPU as **`FIRQ`**, the same line the 50 Hz signal uses
//! through `CA1`.
//!
//! The callback fires only while the pen is armed — `if (m_lightpen)` guards
//! it — so a program that has not written bit 0 of `$E7E4` gets no interrupts
//! at all. The timer still re-arms; it is the pulse that is suppressed, not
//! the schedule.
//!
//! # An event inside a tick
//!
//! Everything else on this machine either answers the CPU or advances
//! smoothly. The pen is the first thing that has to happen at a *particular
//! cycle within a tick*, and a catch-up tick steps over that cycle in one
//! lump. So [`LightPen::advance`] asks which pulse cycles the tick **crossed**
//! rather than what is true at its end, using `crate::frame`'s own `crossed`
//! — the same mechanism `INIT` already uses, shared rather than reinvented.
//!
//! # Off the screen is a state, and it is ours rather than MAME's
//!
//! MAME's `get_lightpen_pos` clamps the pen to the screen, so its pen is
//! always somewhere and always pulses. That is an artefact of reading a
//! mouse through an `IPT_LIGHTGUN` port, not a fact about the hardware: a
//! photodetector aimed at nothing never sees a flash. Here the aim is an
//! [`Option`], `None` does not pulse, and the counter reads zero. This is the
//! one place in this module that departs from the oracle, and it departs
//! deliberately.

use crate::frame::{
    ACTIVE_HEIGHT, BORDER_HEIGHT, CYCLES_PER_FRAME, CYCLES_PER_LINE, PIXELS_PER_CYCLE, Point,
    Position, crossed,
};

/// `set_lightpen_steps(3)`: the last step number the timer re-arms for.
pub const STEPS: u8 = 3;

/// How many times the pen fires in one frame: four, because step 0 fires and
/// then re-arms for 1, 2 and 3.
pub const PULSES_PER_FRAME: u8 = STEPS + 1;

/// `TO7_LIGHTPEN_DECAL`, in pixels.
///
/// `thomson.cpp` calls it the "horizontal lightpen shift, stored in `$60D2`",
/// which makes it a calibration constant the monitor knows about rather than
/// an arbitrary offset.
pub const DECAL: u32 = 17;

/// How far above the aimed-at line the first pulse of a frame lands.
///
/// From `thom_vblank`: the timer is armed for
/// `64 * (THOM_BORDER_HEIGHT + l.line - 2) + 16` microseconds, and `l.line` is
/// already one less than the aimed-at line — `get_lightpen_vsignal(0, -1, 0)`
/// passes `ydec = -1` — and then rounded down to an even line.
const LINES_EARLY: i32 = 2;

/// The 16 microseconds into that line at which the first pulse lands.
///
/// MAME's, unexplained there, and transcribed rather than rounded off — the
/// same treatment [`crate::frame::INIT_FALLS`]' seven gets.
const FIRST_PULSE_OFFSET: i32 = 16;

/// `l.line &= ~1` in `thom_vblank`, commented there as a "hack (avoid lock in
/// MO6 palette selection)".
///
/// It is not an MO6-only hack in effect: the same code runs for every machine,
/// so on a TO7/70 the four pulses of a frame start on an **even** line
/// whatever the pen is aimed at. Pinned rather than tidied away, because
/// tidying it would move the pen by a line for half the screen.
const fn even(line: i32) -> i32 {
    line & !1
}

/// Where the pen is aimed, whether it is touching, and what the gate array
/// does about it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LightPen {
    /// Where it points, or `None` for a pen aimed off the picture — at the
    /// border, or off the screen entirely. See the module docs.
    aim: Option<Point>,
    /// Whether the tip is in contact. The MC6846's port bit 1 reports it, and
    /// nothing else on this machine cares: the pen pulses whether or not it is
    /// pressed, exactly as MAME's does.
    contact: bool,
    /// `m_lightpen`, set by writing bit 0 of `$E7E4`. It gates both the pulse
    /// and what the counter answers with.
    armed: bool,
    /// `m_lightpen_step`: which of the frame's four pulses fired last. It is
    /// the vertical offset the reading is computed with, it survives the frame
    /// boundary, and MAME's `device_reset` does not clear it.
    step: u8,
    /// Where the pen was when the frame began.
    ///
    /// The schedule is fixed at the vertical blank — `thom_vblank` reads the
    /// pen once and arms the timer from it — while the *reading* uses wherever
    /// the pen is at the moment of the read. Two different instants, and
    /// keeping them apart is the difference between a pen that moves smoothly
    /// and one whose interrupts arrive on lines it has already left.
    scheduled: Option<Point>,
}

impl LightPen {
    /// A pen aimed at nothing, not touching, and not armed.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            aim: None,
            contact: false,
            armed: false,
            step: 0,
            scheduled: None,
        }
    }

    /// Points the pen at a pixel of the picture, or at nothing.
    pub const fn aim(&mut self, at: Option<Point>, contact: bool) {
        self.aim = at;
        self.contact = contact;
    }

    /// Where it points.
    #[must_use]
    pub const fn aimed_at(&self) -> Option<Point> {
        self.aim
    }

    /// Whether the tip is in contact.
    #[must_use]
    pub const fn contact(&self) -> bool {
        self.contact
    }

    /// Whether the gate array is answering from the pen rather than the beam.
    #[must_use]
    pub const fn armed(&self) -> bool {
        self.armed
    }

    /// Which of the four pulses fired last.
    #[must_use]
    pub const fn step(&self) -> u8 {
        self.step
    }

    /// `gatearray_w` offset 0: bit 0 and nothing else, at `$E7E4` and nowhere
    /// else.
    pub const fn arm(&mut self, value: u8) {
        self.armed = value & 1 != 0;
    }

    /// Fixes the frame's schedule to where the pen is now.
    ///
    /// The machine calls this when the frame clock comes round, which is
    /// where `thom_vblank` does its work.
    pub const fn start_frame(&mut self) {
        self.scheduled = self.aim;
    }

    /// The cycle in the frame at which pulse `step` fires, if the pen was
    /// aimed at the picture when the frame began.
    ///
    /// `thom_vblank` arms the first for
    /// `64 * (BORDER_HEIGHT + line - 2) + 16` microseconds after the vertical
    /// blank, and each of the three that follow one line — 64 microseconds —
    /// later. Our frame's origin is that same vertical blank and one
    /// microsecond is one cycle, so this is MAME's arithmetic unchanged.
    #[must_use]
    pub const fn pulse_cycle(&self, step: u8) -> Option<u32> {
        let Some(point) = self.scheduled else {
            return None;
        };
        // `l.line` is the aimed-at line less one, rounded down to an even
        // line; the pulse then starts two lines above that.
        let line = even(point.y() as i32 - 1) - LINES_EARLY + BORDER_HEIGHT as i32;
        let cycle = CYCLES_PER_LINE as i32 * (line + step as i32) + FIRST_PULSE_OFFSET;
        // Never negative and never past the frame: the earliest line is
        // 47 - 2 - 2 and the latest is 47 + 198 + 3, both inside 312.
        debug_assert!(cycle >= 0 && cycle < CYCLES_PER_FRAME as i32);
        Some(cycle as u32)
    }

    /// Advances the pen across one tick, and says how many times it fired.
    ///
    /// The count rather than the cycles, because that is all the machine needs
    /// to know: each pulse is one `CB1` transition pair, and they are
    /// indistinguishable once they reach the PIA.
    ///
    /// A tick crossing several pulse cycles fires several times, and the last
    /// of them is the one whose step the reading is computed with — which is
    /// what a chain of one-shot timers does.
    pub const fn advance(&mut self, before: u32, after: u32) -> u8 {
        if !self.armed {
            // `if (m_lightpen)` guards the callback: no pulse, and no step
            // recorded either. The schedule itself keeps running.
            return 0;
        }
        let mut fired = 0;
        let mut step = 0;
        while step <= STEPS {
            if let Some(cycle) = self.pulse_cycle(step) {
                if crossed(before, after, cycle) {
                    self.step = step;
                    fired += 1;
                }
            }
            step += 1;
        }
        fired
    }

    /// What the gate array reports while the pen is armed.
    ///
    /// `get_lightpen_vsignal(m_lightpen_decal, m_lightpen_step - 1, 0)`,
    /// transcribed. Two details differ from the beam's own
    /// [`Position::at`] and both are MAME's: `inil` compares against 41 here
    /// and 40 there, and a position outside the active window reports a
    /// **count of zero** rather than wherever the arithmetic landed.
    // `inil` and `init` are MAME's names for two different signals, and they
    // are one letter apart in its source as well as here. Renaming either
    // would break the correspondence that makes this checkable.
    #[allow(clippy::similar_names)]
    #[must_use]
    pub fn position(&self) -> Position {
        let Some(point) = self.aim else {
            // Not MAME's, because MAME's pen cannot be aimed at nothing. See
            // the module docs.
            return Position {
                count: 0,
                inil: false,
                init: false,
                lt3: false,
            };
        };

        let x = u32::from(point.x()) + DECAL;
        let line = i32::from(point.y()) + i32::from(self.step) - 1;
        let gpl = (x / PIXELS_PER_CYCLE) as i32 + line * CYCLES_PER_LINE as i32;
        // `if (gpl < 0) gpl += 19968;` — the pen on the first line, read with
        // a step that puts it above the picture.
        let gpl = if gpl < 0 {
            (gpl + CYCLES_PER_FRAME as i32) as u32
        } else {
            gpl as u32
        };

        let inil = gpl % CYCLES_PER_LINE <= 41;
        let init = gpl <= CYCLES_PER_LINE * ACTIVE_HEIGHT - 24;
        Position {
            // The three terms are MAME's — line, cycle within the line, pixel
            // within the cycle — and together they are `line * 320 + x`.
            count: if inil && init {
                (gpl / CYCLES_PER_LINE) * crate::frame::ACTIVE_WIDTH
                    + (gpl % CYCLES_PER_LINE) * PIXELS_PER_CYCLE
                    + x % PIXELS_PER_CYCLE
            } else {
                0
            },
            inil,
            init,
            lt3: gpl & 8 != 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::ACTIVE_WIDTH;

    /// A pen armed and aimed at a pixel, with a chosen step already recorded.
    fn pen(x: u16, y: u16, step: u8) -> LightPen {
        let mut pen = LightPen::new();
        pen.aim(Point::new(x, y), false);
        pen.arm(1);
        pen.start_frame();
        pen.step = step;
        pen
    }

    /// The round trip through the pen, over every pixel and every step.
    ///
    /// This is the self-consistency claim the milestone rests on, and it is
    /// deliberately written as the **consumer's** arithmetic rather than the
    /// producer's: undo the 17-pixel shift and the step's line offset, and the
    /// point aimed at must come back exactly. That is what the monitor's
    /// routine has to do, and it is independent of how [`LightPen::position`]
    /// computes the number.
    ///
    /// 256 000 cases and no sampling.
    #[test]
    fn the_reading_inverts_back_to_the_point_aimed_at() {
        let (mut above, mut last_column, mut past_init) = (0, 0, 0);
        for y in 0..ACTIVE_HEIGHT as u16 {
            for x in 0..ACTIVE_WIDTH as u16 {
                for step in 0..=STEPS {
                    let count = pen(x, y, step).position().count;
                    if count == 0 {
                        // Classified by cause, in the order MAME's own
                        // conditions apply them.
                        if y + u16::from(step) == 0 {
                            above += 1;
                        } else if x == ACTIVE_WIDTH as u16 - 1 {
                            last_column += 1;
                        } else {
                            past_init += 1;
                        }
                        continue;
                    }
                    let flat = count - DECAL;
                    assert_eq!(
                        flat % ACTIVE_WIDTH,
                        u32::from(x),
                        "x at ({x}, {y}) step {step}"
                    );
                    assert_eq!(
                        flat / ACTIVE_WIDTH,
                        u32::from(y) + u32::from(step) - 1,
                        "y at ({x}, {y}) step {step}"
                    );
                }
            }
        }

        // Three ways a reading can be dark, all of them MAME's and none of
        // them ours. Counted separately, because a change to any one of the
        // three conditions should show up as itself rather than as a moved
        // total.
        assert_eq!(
            above, ACTIVE_WIDTH,
            "the whole first line at step 0: the step's -1 offset puts the \
             reading above the picture, and MAME's `gpl < 0` sends it into \
             the previous frame, where `init` is false"
        );
        assert_eq!(
            last_column,
            4 * ACTIVE_HEIGHT - 1,
            "x = 319 at every step but the one already counted above: the \
             pen's `inil` cuts off at 41 and (319 + 17) / 8 is 42, so the \
             rightmost pixel of the screen has no reading at all"
        );
        assert_eq!(
            past_init, 981,
            "past `init`: the three step-and-line combinations that land on \
             screen lines 200 and 201, plus the right-hand end of line 199"
        );
    }

    /// The reading is pixel-exact horizontally, where the beam's own counter
    /// is quantised to eight. Two adjacent pixels give two adjacent counts.
    #[test]
    fn the_pen_reads_to_the_pixel_and_the_beam_reads_to_the_cell() {
        let here = pen(100, 50, 1).position().count;
        let next = pen(101, 50, 1).position().count;
        assert_eq!(next, here + 1, "one pixel is one count");
        assert_eq!(here, 50 * ACTIVE_WIDTH + 100 + DECAL);
    }

    /// A pen aimed at nothing reads zero and says it is nowhere.
    #[test]
    fn a_pen_aimed_at_nothing_reads_nothing() {
        let mut p = LightPen::new();
        p.arm(1);
        let position = p.position();
        assert_eq!(position.count, 0);
        assert!(!position.init, "and not in the active area either");
        assert!(!position.inil);
    }

    /// The four pulse cycles: one scan line apart, starting two lines above
    /// the aimed-at line rounded down to an even one.
    ///
    /// The rounding is `l.line &= ~1` in `thom_vblank`, which MAME comments as
    /// a hack for the MO6's palette selection and applies to every machine. It
    /// has a visible consequence here: for an **even** line the four pulses
    /// all fall above the line aimed at, and for an odd one the last of them
    /// lands on it. Pinned rather than smoothed over.
    #[test]
    fn the_four_pulses_are_consecutive_lines_around_the_aim() {
        // Worked out by hand from `64 * (47 + ((y - 1) & ~1) - 2) + 16`.
        for (y, first) in [
            (0_u16, 2768_u32),
            (1, 2896),
            (2, 2896),
            (100, 9168),
            (199, 15568),
        ] {
            let p = pen(0, y, 0);
            for step in 0..=STEPS {
                assert_eq!(
                    p.pulse_cycle(step),
                    Some(first + u32::from(step) * CYCLES_PER_LINE),
                    "line {y}, step {step}"
                );
            }
        }

        for y in 0..ACTIVE_HEIGHT as u16 {
            let p = pen(0, y, 0);
            let first = p.pulse_cycle(0).expect("aimed at the picture");
            assert_eq!(
                (first - FIRST_PULSE_OFFSET as u32) % CYCLES_PER_LINE,
                0,
                "a pulse starts 16 cycles into a line"
            );
            let line = (first - FIRST_PULSE_OFFSET as u32) / CYCLES_PER_LINE;
            assert_eq!(
                line,
                (BORDER_HEIGHT as i32 + even(i32::from(y) - 1) - LINES_EARLY) as u32
            );
            assert!(
                line % 2 == 1,
                "an even picture line plus an odd border height: the schedule \
                 always starts on an odd screen line at line {y}"
            );
        }
    }

    /// A pen aimed at nothing has no schedule, and neither has one whose aim
    /// arrived after the frame began.
    #[test]
    fn the_schedule_is_fixed_at_the_frame_boundary() {
        let mut p = LightPen::new();
        p.arm(1);
        assert_eq!(p.pulse_cycle(0), None, "aimed at nothing");

        p.aim(Point::new(160, 100), false);
        assert_eq!(
            p.pulse_cycle(0),
            None,
            "aimed mid-frame, and the frame's schedule was fixed at its start"
        );

        p.start_frame();
        assert!(p.pulse_cycle(0).is_some(), "and the next frame has it");
    }

    /// An unarmed pen fires nothing and records no step, and a tick that
    /// crosses a pulse cycle fires exactly once.
    #[test]
    fn the_armed_bit_gates_the_pulse_and_the_step_it_records() {
        let mut p = pen(160, 100, 0);
        let at = p.pulse_cycle(2).expect("a schedule");

        p.arm(0);
        assert_eq!(p.advance(at - 1, at + 1), 0, "unarmed");
        assert_eq!(p.step(), 0, "and no step recorded");

        p.arm(1);
        assert_eq!(p.advance(at - 1, at + 1), 1);
        assert_eq!(p.step(), 2, "the step of the pulse that fired");

        // A tick wide enough to cross all four fires four times, and the last
        // one is the step that stands.
        let mut p = pen(160, 100, 0);
        let first = p.pulse_cycle(0).expect("a schedule");
        assert_eq!(
            p.advance(first - 1, first + 4 * CYCLES_PER_LINE),
            PULSES_PER_FRAME
        );
        assert_eq!(p.step(), STEPS);
    }
}
