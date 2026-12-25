//! How this crate's tests wait.

#[path = "../../../tools/patience.rs"]
mod patience;

use std::thread;
use std::time::{Duration, Instant};

pub use patience::{PATIENCE, is_silent, wait_some, wait_until};

/// A limit that only what waits it out ever meets.
pub const LONG: Duration = Duration::from_secs(240);

/// What `work` gives, without waiting a `LONG` limit out.
#[track_caller]
pub fn at_once<T>(work: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let given = work();
    assert!(started.elapsed() < PATIENCE / 4, "it waited");
    given
}

/// Lets `least` or more pass; more changes no result.
pub fn linger(least: Duration) {
    thread::sleep(least);
}
