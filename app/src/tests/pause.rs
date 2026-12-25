//! Holding workers back, and waiting for them to end.

use std::sync::{Arc, Condvar, Mutex};
use std::thread;

use server::lock::{CondvarExt, LockExt};

use super::PATIENCE;

/// Workers that pass it wait while a test holds it.
#[derive(Clone, Default)]
pub struct Pause(Arc<Latch>);

#[derive(Default)]
struct Latch {
    state: Mutex<Holding>,
    wake: Condvar,
}

#[derive(Default)]
struct Holding {
    holders: usize,
    waiting: usize,
    is_waited_out: bool,
}

impl Pause {
    /// Holds workers back until the result drops.
    pub fn hold(&self) -> Held {
        self.0.state.locked().holders += 1;
        Held(self.clone())
    }

    /// Waits while held; past `PATIENCE` the test fails.
    pub fn pass(&self) {
        let mut state = self.0.state.locked();
        state.waiting += 1;
        let mut state = self.0.wake.wait_timeout_while_locked(state, PATIENCE, |state| state.holders > 0);
        state.waiting -= 1;
        state.is_waited_out |= state.holders > 0;
    }

    /// Whether a worker waits here now.
    pub fn is_reached(&self) -> bool {
        self.0.state.locked().waiting > 0
    }
}

/// Lets the workers go when dropped.
pub struct Held(Pause);

impl Drop for Held {
    fn drop(&mut self) {
        let latch = &self.0.0;
        let mut state = latch.state.locked();
        state.holders -= 1;
        let is_waited_out = state.is_waited_out;
        drop(state);
        latch.wake.notify_all();
        assert!(!is_waited_out || thread::panicking(), "the test waited for a worker it held back");
    }
}

/// Counts running workers, so a test can await their end.
#[derive(Clone, Default)]
pub struct Workers(Arc<(Mutex<usize>, Condvar)>);

impl Workers {
    /// A worker runs until the result drops.
    pub fn begin(&self) -> Working {
        *self.0.0.locked() += 1;
        Working(self.clone())
    }

    /// How many run now.
    pub fn running(&self) -> usize {
        *self.0.0.locked()
    }

    /// Waits until every worker has ended.
    #[track_caller]
    pub fn settle(&self) {
        let (running, ended) = &*self.0;
        let left = *ended.wait_timeout_while_locked(running.locked(), PATIENCE, |running| *running > 0);
        assert_eq!(left, 0, "workers never ended");
    }
}

pub struct Working(Workers);

impl Drop for Working {
    fn drop(&mut self) {
        let (running, ended) = &*self.0.0;
        *running.locked() -= 1;
        ended.notify_all();
    }
}
