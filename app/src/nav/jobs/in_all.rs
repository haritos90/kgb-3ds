//! The time left for every job together.

use std::sync::Arc;
use std::time::Instant;

use server::state::{Countdown, Jump, Phase, Transfer};

#[derive(Default)]
pub struct InAll {
    /// When several jobs were first seen at once.
    since: Option<Instant>,
    /// Their speed together, kept while one takes over.
    rate: f64,
    countdown: Countdown,
    left: Option<u64>,
}

impl InAll {
    pub fn seconds(&self) -> Option<u64> {
        self.left
    }

    /// Reads the `jobs`; a single one shows its own.
    pub fn update(&mut self, jobs: &[&Arc<Transfer>]) {
        if let [] | [_] = jobs {
            *self = InAll { left: jobs.first().and_then(|only| only.whole_left()), ..InAll::default() };
            return;
        }
        let since = *self.since.get_or_insert_with(Instant::now);
        let running = jobs.iter().filter(|job| job.phase() == Phase::Running);
        let rate: f64 = running.filter_map(|job| job.time_left().seconds.and(job.steady_rate())).sum();
        if rate >= 1.0 {
            self.rate = rate;
        }
        let is_sized =
            |job: &Transfer| job.counts_bytes() && job.total() > 0 && !job.is_asking() && !job.has_more_steps();
        let is_known = self.rate >= 1.0 && jobs.iter().all(|job| is_sized(job));
        let bytes: u64 = jobs.iter().map(|job| job.total().saturating_sub(job.done())).sum();
        self.left = is_known.then(|| {
            let left = self.countdown.show(since.elapsed().as_secs_f64(), bytes as f64 / self.rate, Jump::WhenFar);
            (left.ceil() as u64).max(1)
        });
    }
}
