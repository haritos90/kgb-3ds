//! Card work held behind a long job, started in order.

use std::collections::VecDeque;
use std::sync::Arc;

use super::{Active, Job, Reach, State, Transfer};

/// Work listed as a queued row until it may start.
struct Waiting<T> {
    row: Active,
    work: T,
}

/// Work waiting for the long job to end.
pub struct Queue<T> {
    waiting: VecDeque<Waiting<T>>,
}

impl<T> Default for Queue<T> {
    fn default() -> Queue<T> {
        Queue { waiting: VecDeque::new() }
    }
}

impl<T> Queue<T> {
    /// Whether new work waits: a long job runs, or others.
    pub fn is_holding(&self, state: &State) -> bool {
        !self.waiting.is_empty() || state.long_job().is_some()
    }

    /// Lists `work` as a queued row `reach` may cancel.
    pub fn push(&mut self, state: &Arc<State>, job: Job, reach: Reach, work: T) -> Arc<Transfer> {
        let row = state.queue(job, reach);
        let transfer = row.transfer.clone();
        self.add(row, work);
        transfer
    }

    /// `work` waits behind all others, listed as `row`.
    pub fn add(&mut self, row: Active, work: T) {
        self.waiting.push_back(Waiting { row, work });
    }

    /// What `next` gave is first in line again.
    pub fn put_back(&mut self, row: Active, work: T) {
        self.waiting.push_front(Waiting { row, work });
    }

    /// The first in line, if it may start.
    pub fn next(&mut self, state: &State, is_wanted: impl FnOnce(&T) -> bool) -> Option<(Active, T)> {
        if self.waiting.is_empty() {
            return None;
        }
        let (cancelled, kept): (VecDeque<_>, _) =
            self.waiting.drain(..).partition(|waiting| waiting.row.transfer.is_cancelled());
        self.waiting = kept;
        cancelled.into_iter().for_each(|waiting| waiting.row.end_unstarted());
        if state.long_job().is_some() {
            return None;
        }
        self.waiting.pop_front_if(|waiting| is_wanted(&waiting.work)).map(|waiting| (waiting.row, waiting.work))
    }
}

impl State {
    /// Whether anything writes, or waits behind a long job.
    pub fn is_writing_or_queued(&self) -> bool {
        self.with_transfers(|rows| rows.iter().any(|row| row.writes() || (row.is_queued() && !row.is_cancelled())))
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::config::Settings;
    use crate::state::{Finished, JobEnd, Kind, Subject};

    fn job(kind: Kind, name: &str) -> Job {
        Job::new(kind, Subject::Name(name.into()))
    }

    fn next(queue: &mut Queue<u32>, state: &State) -> Option<u32> {
        queue.next(state, |_| true).map(|(row, work)| {
            row.hand_over();
            work
        })
    }

    fn jobs(state: &State) -> Vec<Job> {
        state.transfers().iter().map(|transfer| transfer.job().clone()).collect()
    }

    #[test]
    fn work_waits_for_the_long_job_then_starts_in_order() {
        let state = State::new(Settings::default());
        let mut queue = Queue::default();
        assert!(!queue.is_holding(&state));
        let long = state.begin(job(Kind::Delete, "big.cci"), 0, Reach::Anywhere);
        long.transfer.set_long(true);
        assert!(queue.is_holding(&state));
        let row = queue.push(&state, job(Kind::Install, "FBI.cia"), Reach::Anywhere, 1);
        assert!(row.is_queued() && !row.writes());
        queue.push(&state, job(Kind::Copy, "a.zip"), Reach::Anywhere, 2);
        assert_eq!(next(&mut queue, &state), None);
        drop(long);
        assert_eq!(
            (next(&mut queue, &state), next(&mut queue, &state), next(&mut queue, &state)),
            (Some(1), Some(2), None)
        );
        assert!(state.transfers().is_empty() && !queue.is_holding(&state));
    }

    #[test]
    fn a_cancelled_row_ends_without_starting() {
        let state = State::new(Settings::default());
        let mut queue = Queue::default();
        let long = state.begin(job(Kind::Delete, "big.cci"), 0, Reach::Anywhere);
        long.transfer.set_long(true);
        let small = queue.push(&state, job(Kind::Delete, "small"), Reach::Anywhere, 1);
        queue.push(&state, job(Kind::Extract, "b.zip"), Reach::Anywhere, 2);
        assert!(state.cancel(small.id()));
        assert_eq!(next(&mut queue, &state), None);
        assert_eq!(jobs(&state), [job(Kind::Delete, "big.cci"), job(Kind::Extract, "b.zip")]);
        let ended = state.finished();
        assert!(matches!(ended.as_slice(), [Finished::Job(job)] if job.end == JobEnd::Cancelled));
        drop(long);
        assert_eq!(next(&mut queue, &state), Some(2));
    }

    #[test]
    fn a_waiting_row_keeps_who_may_cancel_it() {
        let state = State::new(Settings::default());
        let mut queue = Queue::default();
        assert!(queue.push(&state, job(Kind::Copy, "sys"), Reach::Console, 1).is_console_only());
        assert!(!queue.push(&state, job(Kind::Copy, "photos"), Reach::Anywhere, 2).is_console_only());
    }
}
