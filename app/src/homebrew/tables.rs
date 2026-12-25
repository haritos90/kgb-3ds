//! The tables' checks and indexes, in turn on one worker.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use server::failure::Fault;
use server::lock::LockExt;
use server::platform::Worker;
use server::state::Note;

use super::CheckState;
use super::claim::{JobCheck, Shared};
use super::run::TablesRun;

/// What the worker does for a claimed table.
pub(super) enum Work {
    Check,
    /// Makes the kept games' index; `was` stays the state.
    Index {
        was: CheckState,
    },
}

/// One table's work, and who asked for it.
pub(super) struct Order {
    pub(super) job: JobCheck,
    pub(super) work: Work,
    pub(super) shared: Shared,
}

/// The orders not started yet.
#[derive(Default)]
struct Waiting {
    orders: VecDeque<Order>,
    /// A worker takes them, one after the other.
    is_running: bool,
    /// They wait for the app's answer, at most until then.
    until: Option<Instant>,
}

/// The line of the tables' work, shared with its worker.
#[derive(Clone)]
pub(super) struct Tables {
    waiting: Arc<Mutex<Waiting>>,
    worker: TablesRun,
}

/// Frees the line when its worker breaks off.
struct Turn(Arc<Mutex<Waiting>>);

impl Drop for Turn {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.locked().is_running = false;
        }
    }
}

impl Tables {
    pub(super) fn new(worker: TablesRun) -> Tables {
        Tables { waiting: Arc::default(), worker }
    }

    /// Lines `orders` up, held until `until` or a start.
    pub(super) fn hold(&self, orders: Vec<Order>, until: Option<Instant>) {
        let mut waiting = self.waiting.locked();
        waiting.orders.extend(orders);
        waiting.until = until;
    }

    /// Whether orders wait that nobody else will start.
    pub(super) fn is_due(&self, now: Instant) -> bool {
        let waiting = self.waiting.locked();
        !waiting.is_running && !waiting.orders.is_empty() && waiting.until.is_none_or(|until| until <= now)
    }

    /// Starts the worker, unless it runs or nothing is left.
    pub(super) fn start(&self) {
        let mut waiting = self.waiting.locked();
        waiting.until = None;
        if waiting.is_running {
            return;
        }
        let orders = std::mem::take(&mut waiting.orders);
        let (over, left): (Vec<_>, Vec<_>) =
            orders.into_iter().partition(|order| order.job.is_over(&order.shared.state));
        waiting.orders = left.into();
        let shared = waiting.orders.front().map(|order| order.shared.clone());
        waiting.is_running = shared.is_some();
        drop(waiting);
        over.into_iter().for_each(|order| order.job.cancel());
        let (Some(shared), line) = (shared, self.clone()) else { return };
        if let Err(error) = shared.plat.spawn(Worker::UpdateCheck, Box::new(move || line.run())) {
            shared.state.log(Note::worker_not_started(Worker::UpdateCheck.as_str(), &error));
            self.waiting.locked().is_running = false;
            self.refuse(&Fault::of_io(&error));
        }
    }

    /// Fails what waits, as no thread is free for it.
    pub(super) fn refuse(&self, fault: &Fault) {
        let mut waiting = self.waiting.locked();
        if waiting.is_running {
            return;
        }
        let orders = std::mem::take(&mut waiting.orders);
        drop(waiting);
        orders.into_iter().for_each(|order| order.job.fail(&order.shared, fault));
    }

    /// The next order; without one the worker ends.
    fn next(&self) -> Option<Order> {
        let mut waiting = self.waiting.locked();
        let order = waiting.orders.pop_front();
        waiting.is_running = order.is_some();
        order
    }

    fn run(self) {
        let _turn = Turn(self.waiting.clone());
        while let Some(order) = self.next() {
            self.worker.work(order);
        }
    }
}
