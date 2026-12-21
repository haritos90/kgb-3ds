//! One estimate of the time a running job still needs.

use std::time::Duration;

use super::Transfer;
use crate::json::Object;
use crate::lock::LockExt;
use crate::period::{ETA_STALL_AFTER, ETA_TAU_GROWTH, ETA_TAU_MAX, ETA_TAU_MIN};

/// Lifetime extrapolation's share of a new target.
const AVERAGE_WEIGHT: f64 = 0.10;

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
}

fn response_seconds(elapsed: Duration) -> f64 {
    let share = (elapsed.as_secs_f64() / ETA_TAU_GROWTH.as_secs_f64()).min(1.0);
    ETA_TAU_MIN.as_secs_f64() + (ETA_TAU_MAX.as_secs_f64() - ETA_TAU_MIN.as_secs_f64()) * share
}

/// The last speed and counters; updated by elapsed time.
#[derive(Default)]
pub(crate) struct Eta {
    rate: Option<f64>,
    done: u64,
    total: u64,
    at: Duration,
    progress_at: Duration,
}

impl Eta {
    pub(crate) fn update(&mut self, progress: Progress) -> TimeLeft {
        let Progress { elapsed, done, total, base } = progress;
        if done < self.done || total < self.total {
            self.rate = None;
            self.progress_at = elapsed;
        }
        let changed = done != self.done || total != self.total;
        let progressed = done > self.done;
        let had_rate = self.rate;
        let recent = (progressed && elapsed > self.at)
            .then(|| (done - self.done) as f64 / elapsed.saturating_sub(self.at).as_secs_f64());
        let moved = done.saturating_sub(base);
        if changed && total > 0 && moved > 0 && !elapsed.is_zero() {
            let average = moved as f64 / elapsed.as_secs_f64();
            let target = recent.map_or(average, |recent| AVERAGE_WEIGHT * average + (1.0 - AVERAGE_WEIGHT) * recent);
            self.rate = Some(self.rate.map_or(average, |previous| {
                let interval = elapsed.saturating_sub(self.at).as_secs_f64();
                let weight = 1.0 - (-interval / response_seconds(elapsed)).exp();
                previous + weight * (target - previous)
            }));
        }
        if progressed {
            self.progress_at = elapsed;
        }
        if changed {
            (self.done, self.total) = (done, total);
            if progressed || had_rate.is_none() {
                self.at = elapsed;
            }
        }
        let left =
            (total > 0 && moved > 0).then(|| self.rate.map(|rate| total.saturating_sub(done) as f64 / rate)).flatten();
        let is_stalled = left.is_some() && done < total && elapsed.saturating_sub(self.progress_at) >= ETA_STALL_AFTER;
        TimeLeft { seconds: (!is_stalled).then(|| left.map(|left| left.ceil() as u64)).flatten(), is_stalled }
    }
}

#[cfg(test)]
mod tests;
