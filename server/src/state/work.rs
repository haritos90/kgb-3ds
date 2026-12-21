//! Work running and work ended, for the LED.

use std::sync::atomic::Ordering;

use super::finished::Outcome;
use super::{Kind, State, Weight};
use crate::lock::LockExt;

/// How many jobs ended well, and how many failed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ended {
    pub ok: u32,
    pub failed: u32,
}

impl Ended {
    /// What ended after `base`, an earlier reading.
    pub fn since(self, base: Ended) -> Ended {
        Ended { ok: self.ok.wrapping_sub(base.ok), failed: self.failed.wrapping_sub(base.failed) }
    }
}

impl State {
    /// Major jobs running or waiting; minor ones are no work.
    pub fn work_count(&self) -> usize {
        self.transfers.locked().iter().filter(|transfer| transfer.job().kind.weight() == Weight::Major).count()
    }

    /// The ends so far, as the LED counts them.
    pub fn work_ended(&self) -> Ended {
        Ended { ok: self.ended_ok.load(Ordering::Relaxed), failed: self.ended_failed.load(Ordering::Relaxed) }
    }

    /// Counts an end; cancels and minor work count for neither.
    pub(super) fn count_end(&self, kind: Kind, outcome: Outcome) {
        let counter = match outcome {
            Outcome::Success => &self.ended_ok,
            Outcome::Failure => &self.ended_failed,
            Outcome::Warning | Outcome::Neutral => return,
        };
        if kind.weight() == Weight::Major {
            counter.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests;
