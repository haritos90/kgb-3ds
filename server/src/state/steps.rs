//! A script's steps on its row, and any job's share.

use super::Transfer;
use super::eta::{Progress, TimeLeft};
use crate::json::Object;
use crate::lock::LockExt;

/// The most percent told before a job's end.
const MOST_SHARE: u64 = 99;

/// What a script's row says it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    Download,
    Unpack,
    Install,
}

impl StepKind {
    pub fn as_str(self) -> &'static str {
        match self {
            StepKind::Download => "download",
            StepKind::Unpack => "unpack",
            StepKind::Install => "install",
        }
    }
}

/// A step among those of its kind in a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Leg {
    pub kind: StepKind,
    /// Its place among them, from zero.
    pub at: u8,
    pub of: u8,
    /// No step of another kind follows.
    pub is_last: bool,
}

/// The running step, and what the ones before it moved.
#[derive(Debug, Default)]
pub(super) struct Steps {
    leg: Option<Leg>,
    moved: u64,
}

impl Transfer {
    /// Counts `leg` from zero; its total is not known yet.
    pub(crate) fn begin_step(&self, leg: Leg) {
        let mut steps = self.steps.locked();
        steps.leg = Some(leg);
        steps.moved += self.done();
        self.set_total(0);
        self.set_done(0);
        self.begin_estimate();
    }

    /// What its script does now.
    pub fn step(&self) -> Option<StepKind> {
        self.steps.locked().leg.map(|leg| leg.kind)
    }

    /// Whether steps of another kind, of unknown size, follow.
    pub fn has_more_steps(&self) -> bool {
        self.steps.locked().leg.is_some_and(|leg| !leg.is_last)
    }

    /// The bytes of all its steps.
    pub fn moved(&self) -> u64 {
        // Held so that no step begins between the two.
        let steps = self.steps.locked();
        steps.moved + self.done()
    }

    /// Percent done of its step or itself, once known.
    pub fn share(&self) -> Option<u8> {
        let steps = self.steps.locked();
        let (done, total) = self.progress();
        let (at, of) = steps.leg.map_or((0, 1), |leg| (u64::from(leg.at), u64::from(leg.of.max(1))));
        // A scan finds more to read as it goes.
        if self.job().kind.is_scan() || (total == 0 && at == 0) {
            return None;
        }
        let part = (done.min(total) * 100).checked_div(total).unwrap_or(0);
        Some(((at * 100 + part) / of).min(MOST_SHARE) as u8)
    }

    /// Learns the speed anew from what is done now.
    pub(super) fn begin_estimate(&self) {
        let (elapsed, done) = (self.started().elapsed(), self.done());
        let mut eta = self.eta.locked();
        // Only a count that falls starts an estimate over.
        for done in [done + 1, done] {
            eta.update(Progress { elapsed, done, total: 0, base: 0 });
        }
    }

    /// The time its step needs; none while a person decides.
    pub fn step_left(&self) -> TimeLeft {
        if self.is_asking() { TimeLeft { seconds: None, is_stalled: false } } else { self.time_left() }
    }

    /// Seconds to its end; none while unknown steps follow.
    pub fn whole_left(&self) -> Option<u64> {
        self.step_left().seconds.filter(|_| !self.has_more_steps())
    }

    /// Its step and share, as the transfers answer tells them.
    pub(crate) fn step_json(&self, obj: Object) -> Object {
        obj.optional_string("step", self.step().map(StepKind::as_str))
            .optional_number("share", self.share().map(u64::from))
            .bool("asking", self.is_asking())
            .bool("more_steps", self.has_more_steps())
    }
}

#[cfg(test)]
mod tests;
