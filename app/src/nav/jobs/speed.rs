//! The speed of all jobs together, over the last minute.

#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::time::Instant;

use server::state::{Phase, State, Transfer};
use ui::model::AllSpeed;

use crate::period::{HISTORY_SAMPLES, SPEED_APART};
use crate::view::Rates;

/// Whether bytes move while it runs.
fn moves_bytes(transfer: &Transfer) -> bool {
    transfer.phase() == Phase::Running && transfer.counts_bytes()
}

pub struct Speed {
    /// The bytes each job had done at the last sample.
    seen: Vec<(u32, u64)>,
    at: Instant,
    /// Bytes per second, oldest first.
    history: VecDeque<u32>,
}

impl Speed {
    pub fn new() -> Speed {
        Speed { seen: Vec::new(), at: Instant::now(), history: VecDeque::new() }
    }

    /// Adds a sample, unless the last one is too recent.
    pub fn sample(&mut self, state: &State, now: Instant) {
        let apart = now.saturating_duration_since(self.at);
        if apart < SPEED_APART {
            return;
        }
        let moving = |list: &[std::sync::Arc<Transfer>]| {
            let moving = list.iter().filter(|transfer| moves_bytes(transfer));
            moving.map(|transfer| (transfer.id(), transfer.done(), transfer.base())).collect::<Vec<_>>()
        };
        let jobs = state.with_transfers(moving);
        let before =
            |id: u32, base: u64| self.seen.iter().find(|(seen, _)| *seen == id).map_or(base, |(_, done)| *done);
        let moved: u64 = jobs.iter().map(|(id, done, base)| done.saturating_sub(before(*id, *base))).sum();
        self.history.push_back((moved as f64 / apart.as_secs_f64()) as u32);
        while self.history.len() > HISTORY_SAMPLES {
            self.history.pop_front();
        }
        self.seen = jobs.into_iter().map(|(id, done, _)| (id, done)).collect();
        self.at = now;
    }

    /// The speed now, as each job's own line has it.
    pub fn shown(&self, state: &State, rates: &Rates) -> AllSpeed {
        let now = state.with_transfers(|list| {
            list.iter().filter(|transfer| moves_bytes(transfer)).map(|transfer| rates.get(transfer.id())).sum::<f64>()
        }) as u64;
        let fastest = self.history.iter().copied().max().unwrap_or_default();
        AllSpeed { now, peak: u64::from(fastest).max(now), history: self.history.iter().copied().collect() }
    }
}
