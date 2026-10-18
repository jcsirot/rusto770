//! The photodetector on the end of a stylus.
//!
//! A light pen measures an instant: the beam sweeps past the point the pen is aimed
//! at, the pen sees the flash, and the machine reads its beam counter. This module
//! follows MAME's `to_video.cpp`, `thomson.cpp` and `thomson_m.cpp`.
//!
//! # The reading
//!
//! There is no latch. `to770_video_device::gatearray_r` computes
//! `get_lightpen_vsignal(m_lightpen_decal, m_lightpen_step - 1, 0)` at the moment of
//! the read, from the pen's aimed-at position, and returns that instead of the live
//! beam. [`LightPen::position`] is that reconstruction. It reduces to
//! `count = (y + step - 1) * 320 + x + 17`: pixel-exact horizontally, where the
//! beam counter reads to the nearest eight. The 17 is `TO7_LIGHTPEN_DECAL`, the
//! horizontal shift the monitor stores in `$60D2`.
//!
//! The system PIA's port A is not involved: on a `to770`, `to770_sys_porta_in` is
//! the keyboard only, and the position is read through the gate array alone.
//!
//! # The pulses
//!
//! `set_lightpen_steps(3)` means four pulses: `thomson_video_device::lightpen_step`
//! re-arms itself while `step < m_lightpen_nb`, so steps 0 to 3 fire, 64
//! microseconds (one scan line) apart. [`PULSES_PER_FRAME`] interrupts a frame; the
//! step number is the vertical offset of the reading, so the four interrupts of a
//! frame report four lines, one apart.
//!
//! `thomson_state::to7_lightpen_cb` is `cb1_w(1)` then `cb1_w(0)`: both edges, in
//! that order, so a PIA armed for either edge sees its flag set. The system PIA's
//! `IRQB` goes to `mainfirq`, so the pen reaches the CPU as `FIRQ`.
//!
//! The callback fires only while the pen is armed (`if (m_lightpen)`), that is
//! after a write of bit 0 of `$E7E4`. The schedule still runs; the pulse is
//! suppressed.
//!
//! # Events inside a tick
//!
//! [`LightPen::advance`] asks which pulse cycles a tick crossed, using
//! `crate::frame`'s `crossed`, the mechanism `INIT` uses.
//!
//! # Off the screen
//!
//! The aim is an [`Option`]. `None` never pulses and the counter reads zero. MAME's
//! `get_lightpen_pos` clamps the pen to the screen, so its pen always pulses; this
//! is the one departure from MAME in this module. See `docs/to7-core.md`.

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
/// `thomson.cpp`: the "horizontal lightpen shift, stored in `$60D2`".
pub const DECAL: u32 = 17;

/// How far above the aimed-at line the first pulse of a frame lands.
///
/// From `thom_vblank`: the timer is armed for
/// `64 * (THOM_BORDER_HEIGHT + l.line - 2) + 16` microseconds, where `l.line`
/// is one less than the aimed-at line (`get_lightpen_vsignal(0, -1, 0)` passes
/// `ydec = -1`), rounded down to an even line.
const LINES_EARLY: i32 = 2;

/// The 16 microseconds into that line at which the first pulse lands.
///
/// Transcribed from MAME.
const FIRST_PULSE_OFFSET: i32 = 16;

/// `l.line &= ~1` in `thom_vblank`. It runs for every machine, so on a TO7/70
/// the four pulses of a frame start on an even line.
const fn even(line: i32) -> i32 {
    line & !1
}

/// Where the pen is aimed, whether it is touching, and what the gate array
/// does about it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LightPen {
    /// Where it points, or `None` for a pen aimed off the picture. See the
    /// module docs.
    aim: Option<Point>,
    /// Whether the tip is in contact, reported by the MC6846's port bit 1. The
    /// pen pulses whether or not it is pressed.
    contact: bool,
    /// `m_lightpen`, set by writing bit 0 of `$E7E4`. It gates both the pulse
    /// and what the counter answers with.
    armed: bool,
    /// `m_lightpen_step`: which of the frame's four pulses fired last. It is
    /// the vertical offset of the reading and survives the frame boundary.
    step: u8,
    /// Where the pen was when the frame began.
    ///
    /// The schedule is fixed at the vertical blank (`thom_vblank`) while the
    /// reading uses wherever the pen is at the moment of the read.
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
    /// A tick crossing several pulse cycles fires several times; the last one's
    /// step is the one the reading uses.
    pub const fn advance(&mut self, before: u32, after: u32) -> u8 {
        if !self.armed {
            // `if (m_lightpen)` guards the callback: no pulse, and no step
            // recorded either. The schedule itself keeps running.
            return 0;
        }
        let mut fired = 0;
        let mut step = 0;
        while step <= STEPS {
            if let Some(cycle) = self.pulse_cycle(step)
                && crossed(before, after, cycle)
            {
                self.step = step;
                fired += 1;
            }
            step += 1;
        }
        fired
    }

    /// What the gate array reports while the pen is armed.
    ///
    /// `get_lightpen_vsignal(m_lightpen_decal, m_lightpen_step - 1, 0)`,
    /// transcribed. Two details differ from [`Position::at`]: `inil` compares
    /// against 41 here and 40 there, and a position outside the active window
    /// reports a count of zero.
    // `inil` and `init` are MAME's names.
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
    /// Written as the consumer's arithmetic, not the producer's: undo the 17-pixel shift and the step's line offset, and the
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
