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
        self.finished.store(true, Ordering::Release);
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
    is_busy: bool,
    done: Option<T>,
}

/// Frees the lane even when a job panics.
struct Busy<T>(Arc<Mutex<Slot<T>>>);

impl<T> Drop for Busy<T> {
    fn drop(&mut self) {
        self.0.locked().is_busy = false;
    }
}

pub struct Lane<T>(Arc<Mutex<Slot<T>>>);

impl<T> Default for Lane<T> {
    fn default() -> Lane<T> {
        Lane(Arc::new(Mutex::new(Slot { is_busy: false, done: None })))
    }
}

impl<T: Send + 'static> Lane<T> {
    /// No job runs and no result waits.
    pub fn is_free(&self) -> bool {
        let slot = self.0.locked();
        !slot.is_busy && slot.done.is_none()
    }

    /// A job runs; what the last one left may wait.
    pub fn is_running(&self) -> bool {
        self.0.locked().is_busy
    }

    pub fn has_result(&self) -> bool {
        self.0.locked().done.is_some()
    }

    pub fn take(&self) -> Option<T> {
        self.0.locked().done.take()
    }

    /// Runs `job` on a thread; false when none was free.
    pub fn start(&self, app: &App, job: impl FnOnce() -> T + Send + 'static) -> bool {
        self.start_as(app, Worker::Lane, job)
    }

    /// As `start`, on the thread `worker`.
    pub fn start_as(&self, app: &App, worker: Worker, job: impl FnOnce() -> T + Send + 'static) -> bool {
        self.0.locked().is_busy = true;
        let (slot, signals) = (self.0.clone(), app.signals);
        let run = Box::new(move || {
            let busy = Busy(slot.clone());
            let done = job();
            slot.locked().done = Some(done);
            drop(busy);
            signals.mark_finished();
        });
        let started = app.plat.spawn(worker, run).is_ok();
        if !started {
            self.0.locked().is_busy = false;
            app.signals.refused.store(true, Ordering::Relaxed);
        }
        started
    }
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
