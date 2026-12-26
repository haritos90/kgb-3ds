//! Keeps writing work from starting under the system keyboard.

use std::sync::{Arc, Condvar, Mutex};

use super::{Kind, State, Transfer};
use crate::failure::Failure;
use crate::lock::{CondvarExt, LockExt};

#[derive(Default)]
struct Door {
    is_open: bool,
    /// Requests that write, from their judging on.
    requests: u32,
    /// Writing work not listed yet; it waits while open.
    starting: u32,
}

/// The console sleeps under the keyboard, whatever is written.
#[derive(Default)]
pub(super) struct Keyboard {
    /// Never held while the keyboard has the screens.
    door: Mutex<Door>,
    closed: Condvar,
}

/// The system keyboard, open until this drops.
pub struct OpenKeyboard(Arc<State>);

impl Drop for OpenKeyboard {
    fn drop(&mut self) {
        let keyboard = &self.0.keyboard;
        keyboard.door.locked().is_open = false;
        keyboard.closed.notify_all();
    }
}

/// A request that writes; the keyboard stays shut for it.
pub(crate) struct WritingRequest<'a>(&'a Keyboard);

impl Drop for WritingRequest<'_> {
    fn drop(&mut self) {
        self.0.door.locked().requests -= 1;
    }
}

/// Work about to write; it drops this once listed.
pub(super) struct Starting<'a>(&'a Keyboard);

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        self.0.door.locked().starting -= 1;
    }
}

impl State {
    /// Opens the system keyboard; none while anything writes.
    pub fn open_keyboard(self: &Arc<Self>) -> Option<OpenKeyboard> {
        let mut door = self.keyboard.door.locked();
        // In one step: a start counts until it is listed.
        let writes = || self.transfers.locked().iter().any(|row| row.writes());
        if door.is_open || door.requests > 0 || door.starting > 0 || writes() {
            return None;
        }
        door.is_open = true;
        drop(door);
        Some(OpenKeyboard(self.clone()))
    }

    /// Lets a request write, and keeps the keyboard shut meanwhile.
    pub(crate) fn admit_writing(&self) -> Result<WritingRequest<'_>, Failure> {
        let mut door = self.keyboard.door.locked();
        if door.is_open {
            return Err(Failure::KeyboardOpen);
        }
        door.requests += 1;
        Ok(WritingRequest(&self.keyboard))
    }

    /// Holds a writing or fetching `transfer` until the keyboard closes.
    pub(super) fn starting(&self, transfer: &mut Transfer) -> Option<Starting<'_>> {
        let (kind, writes) = (transfer.job().kind, transfer.writes());
        // One that waits its turn does nothing yet.
        if transfer.is_queued() || kind == Kind::Queued {
            return None;
        }
        // Fetched by the console itself, a file or a list.
        let is_fetch = matches!(kind, Kind::Download | Kind::Check) && transfer.peer().is_none();
        if !writes && !is_fetch {
            return None;
        }
        let mut door = self.keyboard.door.locked();
        door.starting += u32::from(writes);
        if door.is_open {
            while door.is_open {
                door = self.keyboard.closed.wait_locked(door);
            }
            transfer.start_now();
        }
        drop(door);
        writes.then(|| Starting(&self.keyboard))
    }

    /// Whether work is about to be listed as writing.
    pub(super) fn is_starting(&self) -> bool {
        self.keyboard.door.locked().starting > 0
    }
}

#[cfg(test)]
mod tests;
