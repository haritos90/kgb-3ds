//! Waiting for network threads to end.

use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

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

    /// Waits until the thread ended, `limit` at most.
    pub fn wait(&self, limit: Duration) {
        let deadline = Instant::now() + limit;
        let mut exited = self.exited.locked();
        while !*exited && Instant::now() < deadline {
            exited = self.changed.wait_timeout_locked(exited, deadline.saturating_duration_since(Instant::now()));
        }
    }
}

#[cfg(test)]
impl Exited {
    /// While held, a wait for the thread cannot even begin.
    pub(crate) fn held(&self) -> std::sync::MutexGuard<'_, bool> {
        self.exited.locked()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::tests::waiting::{LONG, at_once};

    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn a_wait_ends_when_the_thread_does_or_times_out() {
        let exited = Arc::new(Exited::default());
        let thread = exited.clone();
        std::thread::spawn(move || thread.set());
        at_once(|| exited.wait(LONG));
        assert!(exited.is_set());
        let (never, limit, started) = (Exited::default(), Duration::from_millis(20), Instant::now());
        never.wait(limit);
        assert!(started.elapsed() >= limit && !never.is_set());
    }
}
