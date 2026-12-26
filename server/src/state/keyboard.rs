//! Keeps writing work from starting under the system keyboard.

use std::mem;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use super::{Kind, State, Transfer};
use crate::failure::Failure;
use crate::lock::{CondvarExt, LockExt};
use crate::period::WRITE_GAP;

#[derive(Default)]
struct Door {
    is_open: bool,
    /// Requests that write, from their judging on.
    requests: u32,
    /// Writing work not listed yet; it waits while open.
    starting: u32,
    /// Other work the keyboard stays shut for.
    others: u32,
    /// When the last request that writes ended.
    written: Option<Instant>,
    /// Whether a refusal was logged since the keyboard opened.
    is_told: bool,
}

impl Door {
    /// The count of writing work, or of the other work.
    fn count(&mut self, writes: bool) -> &mut u32 {
        if writes { &mut self.starting } else { &mut self.others }
    }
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
pub(crate) struct WritingRequest<'a>(&'a State);

impl Drop for WritingRequest<'_> {
    fn drop(&mut self) {
        let now = self.0.now();
        let mut door = self.0.keyboard.door.locked();
        door.requests -= 1;
        door.written = Some(now);
    }
}

/// Keeps the keyboard shut until it drops.
pub(crate) struct Shut<'a> {
    keyboard: &'a Keyboard,
    /// Whether it counts as writing, for HOME and sleep.
    writes: bool,
}

impl Drop for Shut<'_> {
    fn drop(&mut self) {
        *self.keyboard.door.locked().count(self.writes) -= 1;
    }
}

impl State {
    /// Opens the system keyboard; none while anything writes.
    pub fn open_keyboard(self: &Arc<Self>) -> Option<OpenKeyboard> {
        let now = self.now();
        let mut door = self.keyboard.door.locked();
        let is_between = door.written.is_some_and(|at| now.saturating_duration_since(at) < WRITE_GAP);
        // In one step: a start counts until it is listed.
        let is_busy = |row: &Arc<Transfer>| row.writes() || row.job().kind == Kind::Uninstall && !row.is_queued();
        let runs = || self.transfers.locked().iter().any(is_busy);
        if door.is_open || is_between || door.requests + door.starting + door.others > 0 || runs() {
            return None;
        }
        (door.is_open, door.is_told) = (true, false);
        drop(door);
        Some(OpenKeyboard(self.clone()))
    }

    /// Whether requests that write are refused now.
    pub(crate) fn is_keyboard_open(&self) -> bool {
        self.keyboard.door.locked().is_open
    }

    /// Lets a request write, and keeps the keyboard shut meanwhile.
    pub(crate) fn admit_writing(&self) -> Result<WritingRequest<'_>, Failure> {
        let mut door = self.keyboard.door.locked();
        if door.is_open {
            return Err(Failure::KeyboardOpen);
        }
        door.requests += 1;
        Ok(WritingRequest(self))
    }

    /// Whether this refusal is the first under this keyboard.
    pub(crate) fn is_first_refusal(&self) -> bool {
        !mem::replace(&mut self.keyboard.door.locked().is_told, true)
    }

    /// Holds a `transfer` the keyboard could cut until it closes.
    pub(super) fn starting(&self, transfer: &mut Transfer) -> Option<Shut<'_>> {
        let (kind, writes) = (transfer.job().kind, transfer.writes());
        // One that waits its turn does nothing yet.
        if transfer.is_queued() || kind == Kind::Queued {
            return None;
        }
        // Fetched by the console itself, a file or a list.
        let is_fetch = matches!(kind, Kind::Download | Kind::Check) && transfer.peer().is_none();
        if !writes && !is_fetch && kind != Kind::Uninstall {
            return None;
        }
        let (shut, has_waited) = self.shut(writes);
        if has_waited {
            transfer.start_now();
        }
        Some(shut)
    }

    /// Once it closed, keeps the keyboard shut for other work.
    pub(crate) fn keep_keyboard_shut(&self) -> Shut<'_> {
        self.shut(false).0
    }

    /// Keeps the keyboard shut; whether it had to close first.
    fn shut(&self, writes: bool) -> (Shut<'_>, bool) {
        let mut door = self.keyboard.door.locked();
        *door.count(writes) += 1;
        let has_waited = door.is_open;
        while door.is_open {
            door = self.keyboard.closed.wait_locked(door);
        }
        drop(door);
        (Shut { keyboard: &self.keyboard, writes }, has_waited)
    }

    /// Whether work is about to be listed as writing.
    pub(super) fn is_starting(&self) -> bool {
        self.keyboard.door.locked().starting > 0
    }
}

#[cfg(test)]
mod tests;
