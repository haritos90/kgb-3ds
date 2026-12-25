//! The HOME Menu's door, shut during installs.

use std::sync::{Condvar, Mutex};
use std::time::Duration;

use server::failure::Failure;
use server::lock::{CondvarExt, LockExt};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// The main loop runs.
    Shown,
    Behind,
    Closing,
}

struct State {
    /// Installs that begin or run.
    holds: u32,
    /// The console refuses the HOME button now.
    is_shut: bool,
    place: Place,
}

impl State {
    /// Whether an install that begins has no answer yet.
    fn keeps_waiting(&self) -> bool {
        !self.is_shut && self.place != Place::Closing
    }
}

/// Installs ask; the main thread alone shuts it.
pub struct HomeDoor {
    state: Mutex<State>,
    changed: Condvar,
}

/// HOME stays away until this drops.
pub struct HomeHold<'a>(&'a HomeDoor);

impl HomeDoor {
    pub const fn open() -> HomeDoor {
        let state = State { holds: 0, is_shut: false, place: Place::Shown };
        HomeDoor { state: Mutex::new(state), changed: Condvar::new() }
    }

    /// Waits until HOME is away, or tells why not.
    pub fn hold(&self, patience: Duration) -> Result<HomeHold<'_>, Failure> {
        let mut state = self.state.locked();
        state.holds += 1;
        let mut state = self.changed.wait_timeout_while_locked(state, patience, |state| state.keeps_waiting());
        let refusal = match state.place {
            Place::Closing => Failure::Closing,
            _ if !state.is_shut => Failure::AppInBackground,
            Place::Shown | Place::Behind => return Ok(HomeHold(self)),
        };
        state.holds -= 1;
        Err(refusal)
    }

    /// The main thread shuts it while busy or held.
    pub fn settle(&self, is_busy: bool, allow_home: impl FnOnce(bool)) {
        let mut state = self.state.locked();
        let shuts = is_busy || state.holds > 0;
        allow_home(!shuts);
        if std::mem::replace(&mut state.is_shut, shuts) != shuts {
            self.changed.notify_all();
        }
    }

    /// Runs `jump`, back when it returns; false while held.
    pub fn leave(&self, jump: impl FnOnce()) -> bool {
        {
            let mut state = self.state.locked();
            if state.holds > 0 {
                return false;
            }
            (state.place, state.is_shut) = (Place::Behind, false);
        }
        jump();
        self.state.locked().place = Place::Shown;
        true
    }

    /// The app closes: no install begins again.
    pub fn close(&self) {
        self.state.locked().place = Place::Closing;
        self.changed.notify_all();
    }
}

impl Drop for HomeHold<'_> {
    fn drop(&mut self) {
        self.0.state.locked().holds -= 1;
    }
}

#[cfg(test)]
mod tests;
