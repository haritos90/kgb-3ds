//! A service that gives way to HOME and sleep.

use std::sync::{Condvar, Mutex};

use server::lock::{CondvarExt, LockExt};

/// Who has the console.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Here,
    /// HOME, sleep or a system screen.
    Away,
    /// The app has it until it ends.
    Closing,
}

/// Opens and closes a service only while here.
pub struct Lifecycle {
    /// Locked while the service opens or closes.
    stage: Mutex<Stage>,
    back: Condvar,
}

impl Lifecycle {
    pub const fn here() -> Lifecycle {
        Lifecycle { stage: Mutex::new(Stage::Here), back: Condvar::new() }
    }

    /// Runs `change` at once; none while away or closing.
    pub fn when_here<T>(&self, change: impl FnOnce() -> T) -> Option<T> {
        let stage = self.stage.locked();
        (*stage == Stage::Here).then(change)
    }

    /// Runs `change` once back, told whether the app closes.
    pub fn when_back<T>(&self, change: impl FnOnce(bool) -> T) -> T {
        let mut stage = self.stage.locked();
        while *stage == Stage::Away {
            stage = self.back.wait_locked(stage);
        }
        change(*stage == Stage::Closing)
    }

    /// Runs `stop` after any change; no other begins until back.
    pub fn suspend<T>(&self, stop: impl FnOnce() -> T) -> T {
        let mut stage = self.stage.locked();
        if *stage == Stage::Here {
            *stage = Stage::Away;
        }
        stop()
    }

    /// The app has the console again.
    pub fn resume(&self) {
        let mut stage = self.stage.locked();
        if *stage == Stage::Away {
            *stage = Stage::Here;
            self.back.notify_all();
        }
    }

    /// Nothing opens again; what waited goes on.
    pub fn close(&self) {
        *self.stage.locked() = Stage::Closing;
        self.back.notify_all();
    }
}

#[cfg(test)]
mod tests;
