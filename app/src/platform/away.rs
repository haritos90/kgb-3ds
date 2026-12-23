//! What had the screens while the app was away.

use std::time::Duration;

use crate::period::{HOME_PEEK, TYPING};

/// Who had them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behind {
    /// The HOME Menu, or sleep.
    Home,
    /// The system keyboard, which tells of no sleep.
    Keyboard,
}

impl Behind {
    /// Whether `away` was long enough to hide a sleep.
    pub fn may_have_slept(self, away: Duration) -> bool {
        match self {
            Behind::Home => away > HOME_PEEK,
            Behind::Keyboard => away > TYPING,
        }
    }
}

/// The last stay away from the screens, in system time.
#[derive(Clone, Copy, Debug)]
pub struct Away {
    since: i64,
    behind: Behind,
}

impl Away {
    pub const NEVER: Away = Away { since: 0, behind: Behind::Home };

    /// Something took the screens at `now`.
    pub fn left(&mut self, now: i64) {
        *self = Away { since: now, behind: Behind::Home };
    }

    /// The keyboard was what took them.
    pub fn typed(&mut self) {
        self.behind = Behind::Keyboard;
    }

    /// How long it lasted by `now`, and behind what.
    pub fn told(self, now: i64) -> (Duration, Behind) {
        let milliseconds = now.saturating_sub(self.since).max(0).unsigned_abs();
        (Duration::from_millis(milliseconds), self.behind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stay_behind_the_home_menu_after_typing_counts_as_one() {
        let mut away = Away::NEVER;
        away.left(1000);
        away.typed();
        assert_eq!(away.told(6000), (Duration::from_secs(5), Behind::Keyboard));
        // HOME pressed at the keyboard goes on right after it.
        away.left(7000);
        assert_eq!(away.told(12_000), (Duration::from_secs(5), Behind::Home));
    }
}
