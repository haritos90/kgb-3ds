//! Holding workers back, and waiting for them to end.

use std::sync::{Arc, Condvar, Mutex};
use std::thread;

use server::lock::{CondvarExt, LockExt};
use server::platform::Worker;

use super::{PATIENCE, wait_until};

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
    /// Those of them that are screens' lanes.
    lanes: usize,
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
        self.pass_as(None);
    }

    /// As `pass`, on the thread `worker`.
    pub fn pass_as(&self, worker: Option<Worker>) {
        let lane = usize::from(worker == Some(Worker::Lane));
        let mut state = self.0.state.locked();
        (state.waiting, state.lanes) = (state.waiting + 1, state.lanes + lane);
        let mut state = self.0.wake.wait_timeout_while_locked(state, PATIENCE, |state| state.holders > 0);
        (state.waiting, state.lanes) = (state.waiting - 1, state.lanes - lane);
        state.is_waited_out |= state.holders > 0;
    }

    /// Whether a worker waits here now.
    pub fn is_reached(&self) -> bool {
        self.0.state.locked().waiting > 0
    }

    /// Lanes that wait here until the test lets go.
    fn held_lanes(&self) -> usize {
        let state = self.0.state.locked();
        if state.holders > 0 { state.lanes } else { 0 }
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
pub struct Workers(Arc<(Mutex<Vec<Worker>>, Condvar)>);

impl Workers {
    /// `worker` runs until the result drops.
    pub fn begin(&self, worker: Worker) -> Working {
        self.0.0.locked().push(worker);
        Working(self.clone(), worker)
    }

    /// How many run now.
    pub fn running(&self) -> usize {
        self.0.0.locked().len()
    }

    /// Waits until every worker has ended.
    #[track_caller]
    pub fn settle(&self) {
        let (running, ended) = &*self.0;
        let left = ended.wait_timeout_while_locked(running.locked(), PATIENCE, |running| !running.is_empty()).len();
        assert_eq!(left, 0, "workers never ended");
    }

    /// Waits until every lane ended or waits at `pause`.
    #[track_caller]
    pub fn settle_lanes(&self, pause: &Pause) {
        let lanes = || self.0.0.locked().iter().filter(|worker| **worker == Worker::Lane).count();
        wait_until(|| lanes() == pause.held_lanes(), "a lane never ended");
    }
}

pub struct Working(Workers, Worker);

impl Drop for Working {
    fn drop(&mut self) {
        let (running, ended) = &*self.0.0;
        let mut running = running.locked();
        let at = running.iter().position(|worker| *worker == self.1).expect("begun");
        running.swap_remove(at);
        drop(running);
        ended.notify_all();
    }
}
