//! A service that gives way to HOME and sleep.

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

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

/// The service's opening or closing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Over,
    Runs,
    /// It outlasted a wait; nobody waits for it again.
    Late,
}

struct State {
    stage: Stage,
    change: Change,
}

impl State {
    /// Whether HOME, sleep and closing still wait for a change.
    fn is_awaited(&self) -> bool {
        self.change == Change::Runs
    }
}

/// Opens and closes a service only while here.
pub struct Lifecycle {
    /// Never held over a call of the service.
    state: Mutex<State>,
    changed: Condvar,
    /// The longest wait for a change that runs.
    patience: Duration,
}

/// Tells of a change's end, even by a panic.
struct Running<'a>(&'a Lifecycle);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.state.locked().change = Change::Over;
        self.0.changed.notify_all();
    }
}

impl Lifecycle {
    pub const fn here(patience: Duration) -> Lifecycle {
        let state = State { stage: Stage::Here, change: Change::Over };
        Lifecycle { state: Mutex::new(state), changed: Condvar::new(), patience }
    }

    /// Whether the app has the console, and stays.
    pub fn is_here(&self) -> bool {
        self.state.locked().stage == Stage::Here
    }

    /// Runs `open` now; none while away, closing or changing.
    pub fn open_if_here<T>(&self, open: impl FnOnce() -> T) -> Option<T> {
        let state = self.state.locked();
        if state.stage != Stage::Here || state.change != Change::Over {
            return None;
        }
        Some(self.run(state, open))
    }

    /// Opens once back; none, and shut again, if closing.
    pub fn open_when_back<T>(&self, open: impl FnOnce() -> T) -> Option<T> {
        let state = self.wait_until_back();
        if state.stage == Stage::Closing {
            return None;
        }
        let opened = self.run(state, open);
        // Whoever took the console may not have waited.
        let is_closing = self.wait_until_back().stage == Stage::Closing;
        (!is_closing).then_some(opened)
    }

    /// Runs `close` once back, or as the app closes.
    pub fn close_when_back(&self, close: impl FnOnce()) {
        self.run(self.wait_until_back(), close);
    }

    /// Runs `stop`, told whether a change still runs; none begins.
    pub fn suspend<T>(&self, stop: impl FnOnce(bool) -> T) -> T {
        let mut state = self.state.locked();
        if state.stage == Stage::Here {
            state.stage = Stage::Away;
        }
        stop(self.outlasts(state))
    }

    /// The app has the console again.
    pub fn resume(&self) {
        let mut state = self.state.locked();
        if state.stage == Stage::Away {
            state.stage = Stage::Here;
            self.changed.notify_all();
        }
    }

    /// Nothing opens again; what waited goes on.
    pub fn close(&self) {
        let mut state = self.state.locked();
        state.stage = Stage::Closing;
        self.changed.notify_all();
        self.outlasts(state);
    }

    fn run<T>(&self, mut state: MutexGuard<'_, State>, change: impl FnOnce() -> T) -> T {
        state.change = Change::Runs;
        drop(state);
        let _running = Running(self);
        change()
    }

    fn wait_until_back(&self) -> MutexGuard<'_, State> {
        let mut state = self.state.locked();
        while state.stage == Stage::Away || state.change != Change::Over {
            state = self.changed.wait_locked(state);
        }
        state
    }

    /// Waits for a change; true if it is late.
    fn outlasts(&self, state: MutexGuard<'_, State>) -> bool {
        let mut state = self.changed.wait_timeout_while_locked(state, self.patience, |state| state.is_awaited());
        if state.is_awaited() {
            state.change = Change::Late;
        }
        state.change == Change::Late
    }
}

#[cfg(test)]
mod tests;
