//! Retries that double their wait, up to a limit.

use std::time::{Duration, Instant};

/// When to try next; each try doubles the wait.
#[derive(Clone, Copy, Debug)]
pub struct Backoff {
    first: Duration,
    most: Duration,
    wait: Duration,
    /// None tries at once.
    next: Option<Instant>,
}

impl Backoff {
    pub const fn new(first: Duration, most: Duration) -> Backoff {
        Backoff { first, most, wait: first, next: None }
    }

    /// Whether to try now; a try counts as made.
    pub fn is_due(&mut self, now: Instant) -> bool {
        if self.next.is_some_and(|next| now < next) {
            return false;
        }
        self.next = Some(now + self.wait);
        self.wait = (self.wait * 2).min(self.most);
        true
    }

    /// Starts over: the next look tries at once.
    pub fn reset(&mut self) {
        (self.wait, self.next) = (self.first, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn tries_wait_twice_as_long_up_to_the_limit_until_reset() {
        let mut backoff = Backoff::new(SECOND * 30, SECOND * 100);
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let tried: Vec<u64> = (0..=400).filter(|seconds| backoff.is_due(at(*seconds))).collect();
        assert_eq!(tried, [0, 30, 90, 190, 290, 390]);
        assert!(!backoff.is_due(at(401)));
        backoff.reset();
        assert!(backoff.is_due(at(401)) && !backoff.is_due(at(430)) && backoff.is_due(at(431)));
    }
}
