//! One estimate of the time a running job still needs.

use std::time::Duration;

use super::Transfer;
use crate::json::Object;
use crate::lock::LockExt;
use crate::period::{ETA_BLOCK, ETA_MEMORY, ETA_SETTLE, ETA_STALL_AFTER, ETA_TURN_AFTER};

/// A block so many times faster or slower: another speed.
const TURN_FACTOR: f64 = 1.5;
/// The shown time stays while it is off by less.
const SLACK_SECONDS: f64 = 2.0;
/// The same, as a share of the time left.
const SLACK_SHARE: f64 = 0.1;
/// Most seconds it leans toward the estimate each second.
const LEAN: f64 = 0.5;

/// A job's counters at `elapsed`; no clock is read here.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Progress {
    pub elapsed: Duration,
    pub done: u64,
    pub total: u64,
    pub base: u64,
}

/// The transfers answer's time-left fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeLeft {
    /// Whole seconds, rounded up; null while unknown or stalled.
    pub seconds: Option<u64>,
    /// True after ten seconds without progress.
    pub is_stalled: bool,
}

impl TimeLeft {
    pub fn json(self, obj: Object) -> Object {
        obj.optional_number("eta", self.seconds).bool("eta_stalled", self.is_stalled)
    }
}

impl Transfer {
    /// One estimate shared by the console and transfers answer.
    pub fn time_left(&self) -> TimeLeft {
        let progress =
            Progress { elapsed: self.started().elapsed(), done: self.done(), total: self.total(), base: self.base() };
        self.eta.locked().update(progress)
    }

    /// The speed behind `time_left`, once it is known.
    pub fn steady_rate(&self) -> Option<f64> {
        self.eta.locked().rate
    }
}

/// The counter's value at a time of the job.
#[derive(Clone, Copy, Debug, Default)]
struct Mark {
    at: f64,
    done: u64,
}

impl Mark {
    /// Seconds and speed from here to `now`.
    fn until(self, now: Mark) -> (f64, f64) {
        let span = now.at - self.at;
        (span, now.done.saturating_sub(self.done) as f64 / span.max(f64::EPSILON))
    }
}

/// When a shown time may move whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Jump {
    Never,
    WhenFar,
    Now,
}

/// Counts a shown time down, moving it when far off.
#[derive(Debug, Default)]
pub struct Countdown {
    /// When it reaches zero, and the last reading.
    end: Option<f64>,
    read_at: f64,
}

impl Countdown {
    /// Seconds to show at `now`, for an estimate of `left`.
    pub fn show(&mut self, now: f64, left: f64, jump: Jump) -> f64 {
        let waited = now - std::mem::replace(&mut self.read_at, now);
        let aim = now + left;
        let is_far = |end: f64| (aim - end).abs() > SLACK_SECONDS + SLACK_SHARE * left;
        let end = match self.end {
            Some(end) if jump == Jump::Never || jump == Jump::WhenFar && !is_far(end) => {
                let settled = 1.0 - (-waited / ETA_SETTLE.as_secs_f64()).exp();
                end + ((aim - end) * settled).max(-LEAN * waited).min(LEAN * waited)
            }
            _ => aim,
        };
        self.end = Some(end);
        (end - now).max(0.0)
    }
}

/// Learns a lasting speed, block by block.
#[derive(Default)]
pub(crate) struct Eta {
    rate: Option<f64>,
    /// Seconds `rate` was learned over; none before a whole block.
    learned: f64,
    /// Where the block being measured began.
    block: Mark,
    /// The last progress seen.
    progress: Mark,
    /// Where another speed began, and whether it is faster.
    turn: Option<(Mark, bool)>,
    countdown: Countdown,
}

impl Eta {
    pub(crate) fn update(&mut self, progress: Progress) -> TimeLeft {
        let Progress { elapsed, done, total, base } = progress;
        let now = Mark { at: elapsed.as_secs_f64(), done };
        let patience = ETA_STALL_AFTER.as_secs_f64();
        if done < self.progress.done {
            *self = Eta { block: now, progress: now, ..Eta::default() };
        } else if self.progress.done < base {
            (self.block.done, self.progress.done) = (base, base);
        }
        let mut jump = Jump::WhenFar;
        if done > self.progress.done {
            // A stall that was watched tells nothing of the speed.
            let was_stalled = self.countdown.read_at - self.progress.at >= patience;
            self.progress = now;
            if was_stalled && self.rate.is_some() {
                (self.block, self.turn, jump) = (now, None, Jump::Now);
            } else if self.learn(now) {
                jump = Jump::Now;
            }
        }
        let rate = self.rate.filter(|rate| total > 0 && *rate > 0.0);
        let Some(rate) = rate else { return TimeLeft { seconds: None, is_stalled: false } };
        if self.turn.is_some() {
            // One slow block may be a hiccup.
            jump = Jump::Never;
        }
        let left = total.saturating_sub(done) as f64 / rate;
        let shown = self.countdown.show(now.at, left, jump);
        let is_over = done >= total;
        let is_stalled = !is_over && now.at - self.progress.at >= patience;
        // Zero is kept for the end.
        let seconds = if is_over { 0 } else { (shown.ceil() as u64).max(1) };
        TimeLeft { seconds: (!is_stalled).then_some(seconds), is_stalled }
    }

    /// Takes progress in; true when another speed has set in.
    fn learn(&mut self, now: Mark) -> bool {
        let (span, speed) = self.block.until(now);
        if self.learned == 0.0 && span > 0.0 {
            self.rate = Some(speed);
        }
        if span < ETA_BLOCK.as_secs_f64() {
            return false;
        }
        let from = std::mem::replace(&mut self.block, now);
        let Some(rate) = self.rate.filter(|_| self.learned > 0.0) else {
            self.learned = span;
            return false;
        };
        let is_faster = speed > rate * TURN_FACTOR;
        self.turn = match self.turn {
            _ if !is_faster && speed * TURN_FACTOR >= rate => None,
            Some((since, was_faster)) if was_faster == is_faster => Some((since, is_faster)),
            _ => Some((from, is_faster)),
        };
        if self.turn.is_some_and(|(since, _)| since.until(now).0 >= ETA_TURN_AFTER.as_secs_f64()) {
            // The first block may hold some of the old speed.
            (self.rate, self.learned, self.turn) = (Some(speed), span, None);
            return true;
        }
        self.learned += span;
        let share = (span / self.learned.min(ETA_MEMORY.as_secs_f64())).min(1.0);
        self.rate = Some(rate + share * (speed - rate));
        false
    }
}

#[cfg(test)]
mod tests;
