//! One background job at a time; its result waits here.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use server::lock::LockExt;
use server::platform::Worker;

use crate::app::App;

/// What background jobs tell the screen loop.
#[derive(Default)]
pub struct Signals {
    /// Set as a job ends; the next frame draws it.
    finished: AtomicBool,
    /// Set when a job found no thread; it tries again.
    refused: AtomicBool,
}

/// The console's own.
pub static SIGNALS: Signals = Signals { finished: AtomicBool::new(false), refused: AtomicBool::new(false) };

impl Signals {
    /// Signals the screen loop that background data arrived.
    pub fn mark_finished(&self) {
        // A swap: one job's mark must not hide another's.
        self.finished.swap(true, Ordering::Release);
    }

    /// True once after a job ended.
    pub fn take_finished(&self) -> bool {
        self.finished.swap(false, Ordering::Acquire)
    }

    /// True once after a job found no thread.
    pub fn take_refused(&self) -> bool {
        self.refused.swap(false, Ordering::Relaxed)
    }
}

/// Signals the console's screen loop.
pub fn mark_finished() {
    SIGNALS.mark_finished();
}

struct Slot<T> {
    /// From a job's start until its result waits.
    is_busy: AtomicBool,
    /// Whether `done` holds one: a look takes no lock.
    has_done: AtomicBool,
    done: Mutex<Option<T>>,
}

impl<T> Slot<T> {
    fn leave(&self, result: T) {
        let mut done = self.done.locked();
        *done = Some(result);
        self.has_done.store(true, Ordering::Release);
    }
}

/// Frees the lane even when a job panics.
struct Busy<'a>(&'a AtomicBool);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub struct Lane<T>(Arc<Slot<T>>);

impl<T> Default for Lane<T> {
    fn default() -> Lane<T> {
        Lane(Arc::new(Slot {
            is_busy: AtomicBool::new(false),
            has_done: AtomicBool::new(false),
            done: Mutex::new(None),
        }))
    }
}

impl<T: Send + 'static> Lane<T> {
    /// No job runs and no result waits.
    pub fn is_free(&self) -> bool {
        // In this order: a job leaves its result, then ends.
        !self.is_running() && !self.has_result()
    }

    /// A job runs; what the last one left may wait.
    pub fn is_running(&self) -> bool {
        self.0.is_busy.load(Ordering::Acquire)
    }

    pub fn has_result(&self) -> bool {
        self.0.has_done.load(Ordering::Acquire)
    }

    pub fn take(&self) -> Option<T> {
        if !self.has_result() {
            return None;
        }
        let mut done = self.0.done.locked();
        self.0.has_done.store(false, Ordering::Release);
        done.take()
    }

    /// Runs `job` on a thread; false when none was free.
    pub fn start(&self, app: &App, job: impl FnOnce() -> T + Send + 'static) -> bool {
        self.start_as(app, Worker::Lane, job)
    }

    /// As `start`, on the thread `worker`.
    pub fn start_as(&self, app: &App, worker: Worker, job: impl FnOnce() -> T + Send + 'static) -> bool {
        let (slot, signals) = (self.0.clone(), app.signals);
        let run = move || {
            let busy = Busy(&slot.is_busy);
            slot.leave(job());
            drop(busy);
            signals.mark_finished();
        };
        launch(app, worker, &self.0.is_busy, Box::new(run))
    }
}

/// Runs a lane's job; one copy for every result.
fn launch(app: &App, worker: Worker, is_busy: &AtomicBool, run: Box<dyn FnOnce() + Send>) -> bool {
    is_busy.store(true, Ordering::Relaxed);
    let is_started = app.plat.spawn(worker, run).is_ok();
    if !is_started {
        is_busy.store(false, Ordering::Relaxed);
        app.signals.refused.store(true, Ordering::Relaxed);
    }
    is_started
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::tests::{Bench, Fake, card};

    #[test]
    fn a_new_app_hears_what_the_console_marks() {
        let app = App::new(Arc::new(Fake::new()), card("lane-console"));
        assert!(std::ptr::eq(app.signals, &raw const SIGNALS));
    }

    #[test]
    fn a_result_waits_until_it_is_taken() {
        let bench = Bench::new("lane-result", None);
        let lane = Lane::default();
        let told = |lane: &Lane<u8>| (lane.is_running(), lane.has_result(), lane.is_free());
        assert_eq!(told(&lane), (false, false, true));
        assert!(lane.start(&bench.app, || 1));
        assert_eq!(told(&lane), (false, true, false));
        // A result not taken gives way to the next.
        assert!(lane.start(&bench.app, || 2));
        assert_eq!((lane.take(), lane.take()), (Some(2), None));
        bench.fake.is_full.store(true, Ordering::Relaxed);
        assert!(!lane.start(&bench.app, || 3));
        assert_eq!(told(&lane), (false, false, true));
    }

    #[test]
    fn a_job_that_panics_frees_the_lane_and_leaves_nothing() {
        let bench = Bench::new("lane-panic", None);
        bench.fake.lanes_apart.store(true, Ordering::Relaxed);
        let lane = Lane::default();
        assert!(lane.start(&bench.app, || panic!("the job of the test")));
        bench.fake.workers.settle();
        assert_eq!((lane.is_free(), lane.take()), (true, None));
        assert!(lane.start(&bench.app, || 1));
        bench.fake.workers.settle();
        assert_eq!(lane.take(), Some(1));
    }

    #[test]
    fn a_job_tells_only_the_app_that_started_it() {
        let [one, other] = ["lane-one", "lane-other"].map(|name| Bench::new(name, None));
        let told = |bench: &Bench| (bench.app.signals.take_finished(), bench.app.signals.take_refused());
        // What the start itself told.
        let _ = [&one, &other].map(told);
        let lane = Lane::default();
        assert!(lane.start(&one.app, || ()));
        assert_eq!((told(&other), told(&one)), ((false, false), (true, false)));
        one.fake.is_full.store(true, Ordering::Relaxed);
        assert!(!lane.start(&one.app, || ()));
        assert_eq!((told(&other), told(&one)), ((false, false), (false, true)));
    }
}
