//! In-flight replace set-aside tracking and journal locking.

use std::sync::{Condvar, Mutex, MutexGuard};

use crate::lock::{CondvarExt, LockExt};
use crate::paths;

#[derive(Default)]
struct Tracked {
    active: Vec<String>,
    sweeping: Vec<String>,
}

/// Whether either path lies inside the other.
fn is_nested(first: &str, second: &str) -> bool {
    let root_holds = |outer: &str, inner: &str| outer == "/" && inner.starts_with('/') && inner != "/";
    root_holds(first, second)
        || root_holds(second, first)
        || paths::is_inside(first, second)
        || paths::is_inside(second, first)
}

/// Whether `first` and `second` match or nest.
pub(crate) fn overlaps(first: &str, second: &str) -> bool {
    paths::is_same(first, second) || is_nested(first, second)
}

/// Coordinates active replaces, start-up sweeps and journal saves.
#[derive(Default)]
pub(crate) struct Asides {
    journal: Mutex<()>,
    tracked: Mutex<Tracked>,
    changed: Condvar,
}

impl Asides {
    /// Holds the journal file for one update at a time.
    pub(crate) fn journal(&self) -> MutexGuard<'_, ()> {
        self.journal.locked()
    }

    /// Waits for overlapping sweeps, then marks `path` as replacing.
    pub(crate) fn enter_active(&self, path: &str) {
        let mut tracked = self.tracked.locked();
        while tracked.sweeping.iter().any(|entry| overlaps(entry, path)) {
            tracked = self.changed.wait_locked(tracked);
        }
        tracked.active.push(path.to_string());
    }

    /// Whether another active replace matches `path`.
    pub(crate) fn has_other_active(&self, path: &str) -> bool {
        let tracked = self.tracked.locked();
        tracked.active.iter().filter(|entry| paths::is_same(entry, path)).count() > 1
    }

    /// Unmarks one active replace on `path`.
    pub(crate) fn leave_active(&self, path: &str) {
        let mut tracked = self.tracked.locked();
        if let Some(at) = tracked.active.iter().position(|entry| entry == path) {
            tracked.active.swap_remove(at);
        }
    }

    /// Marks `path` as sweeping if idle; false if busy.
    pub(crate) fn try_enter_sweep(&self, path: &str) -> bool {
        let mut tracked = self.tracked.locked();
        if tracked.active.iter().any(|entry| overlaps(entry, path))
            || tracked.sweeping.iter().any(|entry| overlaps(entry, path))
        {
            return false;
        }
        tracked.sweeping.push(path.to_string());
        true
    }

    /// Unmarks `path` as sweeping and wakes waiting replaces.
    pub(crate) fn leave_sweep(&self, path: &str) {
        {
            let mut tracked = self.tracked.locked();
            if let Some(at) = tracked.sweeping.iter().position(|entry| entry == path) {
                tracked.sweeping.swap_remove(at);
            }
        }
        self.changed.notify_all();
    }
}
