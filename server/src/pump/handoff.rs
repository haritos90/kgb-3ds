//! A value passed once to a helper thread or back.

use std::sync::{Arc, Condvar, Mutex};

use crate::lock::{CondvarExt, LockExt};

struct Slot<T> {
    value: Option<T>,
    is_closed: bool,
}

struct Shared<T> {
    slot: Mutex<Slot<T>>,
    ready: Condvar,
}

pub(super) struct Handoff<T>(Arc<Shared<T>>);

impl<T> Clone for Handoff<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Handoff<T> {
    pub fn new() -> Self {
        Self(Arc::new(Shared { slot: Mutex::new(Slot { value: None, is_closed: false }), ready: Condvar::new() }))
    }

    pub fn put(&self, value: T) {
        self.0.slot.locked().value = Some(value);
        self.0.ready.notify_all();
    }

    /// The value, if it is there now.
    pub fn take_now(&self) -> Option<T> {
        self.0.slot.locked().value.take()
    }

    /// Waits for the value; none if the helper ended.
    pub fn wait(&self) -> Option<T> {
        let mut slot = self.0.slot.locked();
        while slot.value.is_none() && !slot.is_closed {
            slot = self.0.ready.wait_locked(slot);
        }
        slot.value.take()
    }

    /// Ends the other side's wait when dropped.
    pub fn closing(&self) -> Closing<T> {
        Closing(self.clone())
    }
}

pub(super) struct Closing<T>(Handoff<T>);

impl<T> Drop for Closing<T> {
    fn drop(&mut self) {
        self.0.0.slot.locked().is_closed = true;
        self.0.0.ready.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn a_value_arrives_or_the_wait_ends() {
        let back = Handoff::new();
        let sent = back.clone();
        std::thread::spawn(move || {
            let _closing = sent.closing();
            sent.put(7);
        });
        assert_eq!(back.wait(), Some(7));
        assert_eq!(back.wait(), None);
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn a_helper_that_ends_empty_releases_the_waiter() {
        let back = Handoff::<u8>::new();
        let closing = back.closing();
        std::thread::spawn(move || drop(closing));
        assert_eq!(back.wait(), None);
        assert_eq!(back.take_now(), None);
    }
}
