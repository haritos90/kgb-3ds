//! Play later's changes: shown at once, written one by one.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

use server::failure::Result;
use server::games::{TitleIds, play_later};
use server::state::Note;
use server::storage::PLAY_LATER_FILE;
use server::toast::Toast;

use super::reading::Source;
use crate::app::App;
use crate::language;
use crate::nav::lane::Lane;
use crate::period::RETRY_PAUSE;

/// Game `id` joins Play later, or leaves it.
struct Mark {
    id: u64,
    is_wanted: bool,
    /// The list's turn once it holds the change.
    written: Option<u32>,
}

/// The changes that the rows on screen still lack.
#[derive(Default)]
pub struct Marks {
    /// First one first; the running one leads the unwritten.
    queue: VecDeque<Mark>,
    lane: Lane<Result<()>>,
    /// No thread was free: the next try waits.
    pause: Option<Instant>,
}

impl Marks {
    pub fn push(&mut self, id: u64, is_wanted: bool) {
        self.queue.push_back(Mark { id, is_wanted, written: None });
    }

    /// What was last asked for game `id`.
    pub fn wanted(&self, id: u64) -> Option<bool> {
        self.queue.iter().rev().find(|mark| mark.id == id).map(|mark| mark.is_wanted)
    }

    /// Forgets what a reading at turn `read` holds.
    pub fn forget_read(&mut self, read: u32) {
        self.queue.retain(|mark| mark.written.is_none_or(|written| written > read));
    }

    /// Takes the ended write; a failed one goes back.
    fn take_written(&mut self, app: &App) {
        let Some(result) = self.lane.take() else { return };
        let Some(at) = self.queue.iter().position(|mark| mark.written.is_none()) else { return };
        match result {
            Ok(()) => self.queue[at].written = Some(play_later::turn()),
            Err(fault) => {
                self.queue.remove(at);
                app.refusals.toast(Toast::NotChanged, &[&language::cause(&fault)]);
            }
        }
    }

    /// Takes the ended write and starts the next.
    pub fn follow(&mut self, app: &App, installed: &Arc<TitleIds>) {
        self.take_written(app);
        if self.pause.is_some_and(|until| Instant::now() < until) || !self.lane.is_free() {
            return;
        }
        let Some(&Mark { id, is_wanted, .. }) = self.queue.iter().find(|mark| mark.written.is_none()) else { return };
        let source = Source::of(app, installed.clone());
        let has_started = self.lane.start(app, move || source.mark(id, is_wanted));
        self.pause = (!has_started).then(|| Instant::now() + RETRY_PAUSE);
    }

    /// Writes what still waits, on this thread, for closing.
    pub fn keep(&mut self, app: &App, installed: &Arc<TitleIds>) {
        self.take_written(app);
        // The running write ends on its own thread.
        let running = usize::from(!self.lane.is_free());
        let source = Source::of(app, installed.clone());
        for mark in self.queue.drain(..).filter(|mark| mark.written.is_none()).skip(running) {
            if let Err(fault) = source.mark(mark.id, mark.is_wanted) {
                app.state.log(Note::save_failed(PLAY_LATER_FILE, fault));
            }
        }
    }
}
