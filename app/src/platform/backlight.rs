//! The backlight as ordered, through HOME, sleep and the exit.

use std::sync::atomic::{AtomicBool, Ordering};

use super::relay::{Answer, Relay};

/// The backlight; the applet and panic hooks reach it too.
pub struct Backlight {
    relay: Relay<bool>,
    /// The app wants the screens dark while it has them.
    is_dark: AtomicBool,
}

impl Backlight {
    pub const fn lit() -> Backlight {
        Backlight { relay: Relay::new(true), is_dark: AtomicBool::new(false) }
    }

    /// Notes an order; a repeat counts, as calls get lost.
    pub fn order(&self, is_on: bool) {
        self.is_dark.store(!is_on, Ordering::Relaxed);
        self.relay.want_again(is_on);
    }

    /// Sends what is ordered.
    pub fn send(&self, call: impl FnMut(bool) -> Answer) {
        self.relay.send(call);
    }

    /// How the newest order ended, told once.
    pub fn take_answer(&self) -> Option<Answer> {
        let answer = self.relay.take_answer()?;
        if answer.is_err() {
            self.is_dark.store(!self.relay.sent(), Ordering::Relaxed);
        }
        Some(answer)
    }

    /// HOME, sleep and the exit need the screens lit.
    pub fn cover(&self, call: impl FnMut(bool) -> Answer) {
        self.again(self.is_dark.load(Ordering::Relaxed), true, call);
    }

    /// Back from HOME: dark again, if so ordered.
    pub fn uncover(&self, call: impl FnMut(bool) -> Answer) {
        self.again(self.is_dark.load(Ordering::Relaxed), false, call);
    }

    /// Leaves the screens lit for what comes next.
    pub fn clear(&self, call: impl FnMut(bool) -> Answer) {
        // The last call to light them may have failed.
        self.again(self.is_dark.swap(false, Ordering::Relaxed) || !self.relay.sent(), true, call);
    }

    fn again(&self, is_dark: bool, is_on: bool, call: impl FnMut(bool) -> Answer) {
        if is_dark {
            self.relay.want_again(is_on);
        }
        self.relay.send(call);
    }
}

#[cfg(test)]
mod tests;
