//! Card work held behind a long job, started in order.

use std::collections::VecDeque;
use std::sync::Arc;

use super::{Active, Job, JobEnd, Reach, State, Transfer};
use crate::failure::Failure;
use crate::state::Note;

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

    /// Ends the waiting work `is_dropped` picks; `why` says why.
    pub fn drop_where(&mut self, state: &State, why: Failure, is_dropped: impl Fn(&T) -> bool) {
        let is_picked = |waiting: &Waiting<T>| !waiting.row.transfer.is_cancelled() && is_dropped(&waiting.work);
        let (dropped, kept) = self.waiting.drain(..).partition(is_picked);
        self.waiting = kept;
        for waiting in dropped {
            state.log(Note::queued_dropped(waiting.row.transfer.job(), why));
            waiting.row.end(JobEnd::Dropped(why.into()));
        }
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
        let is_one = |row: &Arc<Transfer>| row.writes() || (row.is_queued() && !row.is_cancelled());
        self.is_starting() || self.with_transfers(|rows| rows.iter().any(is_one))
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::config::Settings;
    use crate::state::{Finished, Kind, Outcome, Subject};

    fn job(kind: Kind, name: &str) -> Job {
        Job::new(kind, Subject::Name(name.into()))
    }

    fn next<T>(queue: &mut Queue<T>, state: &State) -> Option<T> {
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
    fn dropped_work_ends_cancelled_with_its_reason_and_the_rest_waits_on() {
        let state = State::new(Settings::default());
        let mut queue = Queue::default();
        let long = state.begin(job(Kind::Delete, "big.cci"), 0, Reach::Anywhere);
        long.transfer.set_long(true);
        let kinds = [(Kind::Copy, "sys"), (Kind::Move, "sys"), (Kind::Copy, "photos")];
        let rows = kinds.map(|(kind, name)| queue.push(&state, job(kind, name), Reach::Console, name));
        assert!(state.cancel(rows[1].id()));
        queue.drop_where(&state, Failure::NandOff, |name| *name == "sys");
        let [Finished::Job(dropped)] = &state.finished()[..] else { panic!("one row ends") };
        assert_eq!((&dropped.job, dropped.outcome()), (rows[0].job(), Outcome::Neutral));
        assert_eq!(dropped.end, JobEnd::Dropped(Failure::NandOff.into()));
        let is_told = |note: &Note| state.with_log_since(0, |mut since| since.lines.any(|line| line.note == *note));
        assert!(is_told(&Note::queued_dropped(rows[0].job(), Failure::NandOff)));
        drop(long);
        let left = (next(&mut queue, &state), next(&mut queue, &state));
        assert_eq!(left, (Some("photos"), None), "one was cancelled before");
    }

    #[test]
    fn a_waiting_row_keeps_who_may_cancel_it() {
        let state = State::new(Settings::default());
        let mut queue = Queue::default();
        assert!(queue.push(&state, job(Kind::Copy, "sys"), Reach::Console, 1).is_console_only());
        assert!(!queue.push(&state, job(Kind::Copy, "photos"), Reach::Anywhere, 2).is_console_only());
    }
}
