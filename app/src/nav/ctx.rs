//! What handlers and screen builders read in one frame.

use std::time::{Duration, Instant};

use server::config::Settings;
use server::undo;

use crate::app::App;
use crate::view::{Rates, Status, View};

/// With less free, a new undo entry may not fit.
const UNDO_ENTRY_BYTES: u64 = 1 << 20;

/// What the undo space could take as a question opens.
#[derive(Clone, Copy)]
pub struct UndoRoom {
    /// The space's size; nothing while off.
    pub limit: u64,
    /// The card is full, and no old entry can leave.
    pub is_full: bool,
}

pub struct Frame<'a> {
    pub app: &'a App,
    pub status: &'a Status,
    pub rates: &'a Rates,
    /// Until idle screens go dark; none when they never do.
    pub dark_in: Option<Duration>,
    /// One reading, so a frame agrees with itself.
    pub settings: Settings,
    /// When the frame is built; slides stand as of then.
    pub now: Instant,
}

impl<'a> Frame<'a> {
    pub fn new(app: &'a App, view: &'a View) -> Frame<'a> {
        let (status, rates, dark_in) = (&view.status, &view.rates, view.dark_in);
        Frame { app, status, rates, dark_in, settings: app.state.settings(), now: app.state.now() }
    }

    pub fn undo_room(&self) -> UndoRoom {
        let has_no_room = self.status.sd.is_some_and(|sd| sd.free < UNDO_ENTRY_BYTES);
        // Moves free nothing; ticket copies never leave unasked.
        let kept = self.app.state.undo_snapshot().filter(|_| has_no_room);
        let is_full = kept.is_some_and(|entries| entries.iter().all(|entry| entry.tickets > 0 || entry.bytes == 0));
        UndoRoom { limit: undo::limit(&self.settings), is_full }
    }
}
