//! Waiting for network threads to end.

use std::sync::{Condvar, Mutex};
use std::time::Instant;

use super::waits::STOP_TIMEOUT;
use crate::lock::{CondvarExt, LockExt};

/// Set by a thread as it ends.
#[derive(Default)]
pub struct Exited {
    exited: Mutex<bool>,
    changed: Condvar,
}

impl Exited {
    pub fn set(&self) {
        *self.exited.locked() = true;
        self.changed.notify_all();
    }

    pub fn is_set(&self) -> bool {
        *self.exited.locked()
    }

    /// Waits until the thread ended, or the stop timeout passed.
    pub fn wait(&self) {
        let deadline = Instant::now() + STOP_TIMEOUT;
        let mut exited = self.exited.locked();
        while !*exited && Instant::now() < deadline {
            exited = self.changed.wait_timeout_locked(exited, deadline.saturating_duration_since(Instant::now()));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn a_wait_ends_when_the_thread_does_or_times_out() {
        let exited = Arc::new(Exited::default());
        let thread = exited.clone();
        let started = Instant::now();
        std::thread::spawn(move || thread.set());
        exited.wait();
        assert!(started.elapsed() < STOP_TIMEOUT);
        assert!(exited.is_set());
        let started = Instant::now();
        Exited::default().wait();
        assert!(started.elapsed() >= STOP_TIMEOUT && !Exited::default().is_set());
    }
}
