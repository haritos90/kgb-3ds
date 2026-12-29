//! Jobs for new threads, each run at most once.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use server::lock::LockExt;

pub type Job = Box<dyn FnOnce() + Send>;

/// Jobs no thread has begun, by the number it gets.
static WAITING: Mutex<Vec<(usize, Job)>> = Mutex::new(Vec::new());
static NEXT: AtomicUsize = AtomicUsize::new(0);

/// Taken by the thread or by its starter, never both.
fn take(number: usize) -> Option<Job> {
    let mut waiting = WAITING.locked();
    let at = waiting.iter().position(|(id, _)| *id == number)?;
    Some(waiting.swap_remove(at).1)
}

/// `create` starts a thread that calls `run` with the number.
pub fn start(job: Job, create: impl FnOnce(usize) -> bool) -> Result<(), Job> {
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    WAITING.locked().push((number, job));
    if create(number) {
        return Ok(());
    }
    // Gone, a thread ran it, whatever `create` says.
    take(number).map_or(Ok(()), Err)
}

/// Runs the job of `number` unless its starter took it.
pub fn run(number: usize) {
    if let Some(job) = take(number) {
        job();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;

    use super::*;

    /// A job, and how often it ran.
    fn counted() -> (Job, Arc<AtomicUsize>) {
        let runs = Arc::new(AtomicUsize::new(0));
        let ran = runs.clone();
        let job = move || {
            ran.fetch_add(1, Ordering::Relaxed);
        };
        (Box::new(job), runs)
    }

    #[test]
    fn a_thread_done_before_its_start_is_judged_ran_its_job_once() {
        for is_told_started in [false, true] {
            let (job, runs) = counted();
            let started = start(job, |number| {
                run(number);
                is_told_started
            });
            assert!(started.is_ok(), "a job that ran came back");
            assert_eq!(runs.load(Ordering::Relaxed), 1);
        }
    }

    #[test]
    fn a_job_no_thread_took_comes_back_and_no_late_thread_runs_it() {
        let ((job, runs), late) = (counted(), Cell::new(0));
        let back = start(job, |number| {
            late.set(number);
            false
        });
        run(late.get());
        assert_eq!(runs.load(Ordering::Relaxed), 0);
        assert!(back.map_err(|job| job()).is_err());
        assert_eq!(runs.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_thread_that_begins_late_still_finds_its_job() {
        let ((job, runs), number) = (counted(), Cell::new(0));
        let started = start(job, |given| {
            number.set(given);
            true
        });
        assert!(started.is_ok() && runs.load(Ordering::Relaxed) == 0);
        run(number.get());
        run(number.get());
        assert_eq!(runs.load(Ordering::Relaxed), 1);
    }
}
