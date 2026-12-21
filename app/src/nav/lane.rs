//! One background job at a time; its result waits here.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use server::lock::LockExt;
use server::platform::Worker;

use crate::app::App;

/// Set as a job ends; the next frame draws it.
static FINISHED: AtomicBool = AtomicBool::new(false);

/// Set when a job found no thread; it tries again.
static REFUSED: AtomicBool = AtomicBool::new(false);

/// True once after a job ended.
pub fn take_finished() -> bool {
    FINISHED.swap(false, Ordering::Acquire)
}

/// Signals the screen loop that background data arrived.
pub fn mark_finished() {
    FINISHED.store(true, Ordering::Release);
}

/// True once after a job found no thread.
pub fn take_refused() -> bool {
    REFUSED.swap(false, Ordering::Relaxed)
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
        let slot = self.0.clone();
        let run = Box::new(move || {
            let busy = Busy(slot.clone());
            let done = job();
            slot.locked().done = Some(done);
            drop(busy);
            FINISHED.store(true, Ordering::Release);
        });
        let started = app.plat.spawn(worker, run).is_ok();
        if !started {
            self.0.locked().is_busy = false;
            REFUSED.store(true, Ordering::Relaxed);
        }
        started
    }
}
