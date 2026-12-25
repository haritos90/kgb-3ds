//! How tests wait: for an event, however busy the machine.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

/// Only a hang lasts so long.
pub const PATIENCE: Duration = Duration::from_secs(300);
/// Time in which a wrong program shows itself.
const MOMENT: Duration = Duration::from_millis(150);

/// Polls until `done` holds; a hang fails the test with `what`.
#[track_caller]
pub fn wait_until(mut done: impl FnMut() -> bool, what: &str) {
    wait_some(|| done().then_some(()), what);
}

/// Polls until `value` comes, as `wait_until`.
#[track_caller]
pub fn wait_some<T>(mut value: impl FnMut() -> Option<T>, what: &str) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(value) = value() {
            return value;
        }
        assert!(Instant::now() < deadline, "gave up waiting: {what}");
        thread::sleep(Duration::from_millis(1));
    }
}

/// Whether no event comes while the test holds back its cause.
///
/// A slow machine never fails this: what is held back cannot come.
pub fn is_silent<T>(events: &Receiver<T>) -> bool {
    matches!(events.recv_timeout(MOMENT), Err(RecvTimeoutError::Timeout))
}
