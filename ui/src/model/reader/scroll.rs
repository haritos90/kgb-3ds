//! A column scrolled smoothly: held keys, the Circle Pad, glides.

use std::time::{Duration, Instant};

use crate::model::Window;

/// Offsets count sixteenths of a pixel.
const SUBPIXELS: i64 = 16;
const MICROS_PER_SECOND: i64 = 1_000_000;
/// Held-key pace in pixels a second: reading, then faster.
const HOLD_SLOW: i64 = 64;
const HOLD_FAST: i64 = 192;
/// The Circle Pad: still near rest, fastest pushed fully.
pub const STICK_REST: i64 = 20;
const STICK_FULL: i64 = 150;
const STICK_FAST: i64 = 480;
/// A glide covers a quarter of the rest each frame.
const GLIDE_FRAMES: i64 = 4;

/// One frame's steering: the pad, the stick and a drag.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Steer {
    /// The offset a drag or flick puts the column at.
    pub scroll: Option<i32>,
    /// D-pad Up or Down held: 1 down, -1 up.
    pub hold: i32,
    /// A D-pad Up or Down that let go before repeating.
    pub tap: i32,
    /// Pages to go: Left and Right.
    pub side: i32,
    /// The Circle Pad's height, up positive.
    pub stick: i16,
}

/// How smooth scrolling paces itself, in the app's periods.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ScrollPace {
    /// One frame, and the longest step a slow frame takes.
    pub frame: Duration,
    pub step_most: Duration,
    /// A held key's pace rises after this, over `ramp`.
    pub ramp_after: Duration,
    pub ramp: Duration,
}

/// Where a column stands, and where it is going.
#[derive(Clone, Default, Debug)]
pub struct Scroll {
    /// Sixteenths of a pixel scrolled.
    at: i64,
    /// Where a tap or a page glides to, in pixels.
    target: Option<i32>,
    /// When Up or Down began to be held.
    held_since: Option<Instant>,
    last_step: Option<Instant>,
}

impl Scroll {
    /// Pixels scrolled.
    pub fn offset(&self) -> i32 {
        i32::try_from(self.at / SUBPIXELS).unwrap_or_default()
    }

    /// Stands at `offset`, as a drag puts it; glides end.
    pub fn set(&mut self, offset: i32) {
        self.at = i64::from(offset) * SUBPIXELS;
        self.target = None;
    }

    /// Where a glide under way ends.
    pub fn target(&self) -> Option<i32> {
        self.target
    }

    /// The end moved `before` to `after`; a view there follows.
    pub fn extend(&mut self, before: i32, after: i32) {
        let is_following = self.offset() >= before || self.target == Some(before);
        if after > before && is_following {
            self.target = Some(after);
        }
    }

    /// The column lost `by` pixels above: same text and motion.
    pub fn rebase(&mut self, by: i32) {
        self.at = (self.at - i64::from(by) * SUBPIXELS).max(0);
        self.target = self.target.map(|target| (target - by).max(0));
    }

    /// Follows one frame's steering over `total` rows; whether it moved.
    pub fn follow(&mut self, steer: &Steer, (window, total): (Window, usize), pace: &ScrollPace, now: Instant) -> bool {
        let before = self.offset();
        let step = self.last_step.map_or(pace.frame, |last| now.saturating_duration_since(last).min(pace.step_most));
        self.last_step = Some(now);
        if let Some(offset) = steer.scroll {
            self.set(offset);
        }
        let end = window.end(total);
        match self.speed(steer, pace, now) {
            0 => {
                self.aim(steer, window, end);
                self.glide(step, pace);
            }
            speed => {
                self.target = None;
                self.at += speed * SUBPIXELS * micros(step) / MICROS_PER_SECOND;
            }
        }
        self.at = self.at.clamp(0, i64::from(end) * SUBPIXELS);
        self.offset() != before
    }

    /// Pixels a second asked by the stick or held key.
    fn speed(&mut self, steer: &Steer, pace: &ScrollPace, now: Instant) -> i64 {
        let stick = i64::from(steer.stick);
        if stick.abs() > STICK_REST {
            self.held_since = None;
            let push = (stick.abs() - STICK_REST).min(STICK_FULL - STICK_REST);
            return -stick.signum() * STICK_FAST * push / (STICK_FULL - STICK_REST);
        }
        if steer.hold == 0 {
            self.held_since = None;
            return 0;
        }
        let since = *self.held_since.get_or_insert(now);
        let rising = now.saturating_duration_since(since).saturating_sub(pace.ramp_after).min(pace.ramp);
        let pace = HOLD_SLOW + (HOLD_FAST - HOLD_SLOW) * micros(rising) / micros(pace.ramp).max(1);
        i64::from(steer.hold) * pace
    }

    /// Taps aim one row on; Left and Right a page.
    fn aim(&mut self, steer: &Steer, window: Window, end: i32) {
        let (pitch, from) = (window.pitch, self.target.unwrap_or_else(|| self.offset()));
        let row = match steer.tap {
            1.. => Some((from.div_euclid(pitch) + 1) * pitch),
            ..0 => Some((from - 1).div_euclid(pitch) * pitch),
            0 => None,
        };
        let page = (window.rows as i32 - 1) * pitch;
        if let Some(to) = row.or((steer.side != 0).then(|| from + steer.side * page)) {
            self.target = Some(to.clamp(0, end));
        }
    }

    /// Moves towards the target, a pixel a frame at least.
    fn glide(&mut self, step: Duration, pace: &ScrollPace) {
        let Some(target) = self.target else { return };
        let left = i64::from(target) * SUBPIXELS - self.at;
        let share = left * micros(step) / (GLIDE_FRAMES * micros(pace.frame)).max(1);
        let moved = if left > 0 { share.max(SUBPIXELS).min(left) } else { share.min(-SUBPIXELS).max(left) };
        self.at += moved;
        if moved == left {
            self.target = None;
        }
    }
}

fn micros(span: Duration) -> i64 {
    i64::try_from(span.as_micros()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests;
