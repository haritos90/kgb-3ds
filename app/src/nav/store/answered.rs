//! The games on screen, and the index held while typing.

use std::io;
use std::sync::Arc;
use std::time::Instant;

use server::games::{Overtaken, TitleIds};
use server::store::games::{Row, View};
use server::store::shelf::IndexHold;
use ui::model::Search;

use super::reading::{Answer, Line, Source};
use crate::app::App;
use crate::nav::lane::Lane;
use crate::period::RETRY_PAUSE;

/// What an answer was made from.
#[derive(Clone, PartialEq)]
pub struct Key {
    pub view: View,
    /// None while no title is listed.
    pub installed: Option<Arc<TitleIds>>,
    /// Moves with every change of Play later.
    pub later: u32,
    /// Moves when another table or index came.
    pub table: u32,
}

/// Whether only typing on leads from `older` to `view`.
pub fn leads_to(older: &View, view: &View) -> bool {
    view.text.starts_with(&older.text) && *view == View { text: view.text.clone(), ..older.clone() }
}

/// The rows on screen, old ones until the next answer.
pub struct Shown {
    pub key: Key,
    pub answer: Answer,
    /// The text its rows were last held against.
    text: String,
    /// The window's rows that match it; none when all do.
    matching: Option<Vec<usize>>,
}

impl Shown {
    pub fn new(key: Key, answer: Answer) -> Shown {
        Shown { text: key.view.text.clone(), key, answer, matching: None }
    }

    /// Leaves the rows `search` finds; false when nothing changed.
    pub fn hold_against(&mut self, search: &Search) -> bool {
        if self.text == search.text() {
            return false;
        }
        self.text = search.text().to_string();
        let finds = |row: &Row| search.matches(&[row.name(), row.game().map_or("", |game| &game.publisher)]);
        let lines = self.answer.window.iter().enumerate();
        // Less text keeps loaded window rows until top reloads.
        let is_back = self.key.view.text.starts_with(&self.text);
        self.matching = if !is_back {
            Some(lines.filter(|(_, line)| finds(&line.row)).map(|(at, _)| at).collect())
        } else if self.answer.first > 0 {
            Some((0..self.answer.window.len()).collect())
        } else {
            None
        };
        true
    }

    /// Puts back the full window of this answer.
    pub fn restore(&mut self) {
        self.text = self.key.view.text.clone();
        self.matching = None;
    }

    /// Whether the rows are all that the text typed finds.
    pub fn is_whole(&self) -> bool {
        self.text == self.key.view.text && self.matching.is_none()
    }

    /// Rows in the list, read or not.
    pub fn total(&self) -> usize {
        self.matching.as_ref().map_or_else(|| self.answer.rows.len(), Vec::len)
    }

    /// The row in place `at`; none until it is read.
    pub fn line(&self, at: usize) -> Option<&Line> {
        let at = match &self.matching {
            Some(matching) => *matching.get(at)?,
            None => at.checked_sub(self.answer.first)?,
        };
        self.answer.window.get(at)
    }

    /// Where the rows read hold game `id`.
    pub fn place(&self, id: u64) -> Option<usize> {
        let at = self.answer.window.iter().position(|line| line.row.id() == id)?;
        match &self.matching {
            Some(matching) => matching.iter().position(|own| *own == at),
            None => Some(self.answer.first + at),
        }
    }
}

/// Holds and loads the games index while search keys open.
#[derive(Default)]
pub struct IndexLoad {
    /// Whether the search keys are open on Games.
    is_open: bool,
    /// Keeps the index in memory while keys stay open.
    hold: Option<IndexHold>,
    /// Reads the index into memory while keys open.
    lane: Lane<io::Result<bool>>,
    /// Ends an unfinished index load once keys close.
    stop: Option<Overtaken>,
    /// The table generation last tried for loading.
    tried: Option<u32>,
    /// The earliest the next load start is tried.
    pause: Option<Instant>,
    /// Test cap on loading the index into memory.
    #[cfg(test)]
    pub(super) limit: Option<usize>,
}

impl IndexLoad {
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    pub fn open(&mut self) {
        self.is_open = true;
        self.tried = None;
        self.pause = None;
    }

    pub fn close(&mut self) {
        self.is_open = false;
        self.hold = None;
        self.tried = None;
        self.pause = None;
        if let Some(stop) = self.stop.take() {
            stop.raise();
        }
        drop(self.lane.take());
    }

    pub fn reset(&mut self) {
        self.hold = None;
        self.pause = None;
        if let Some(stop) = self.stop.take() {
            stop.raise();
        }
    }

    pub fn until(&self) -> Option<Instant> {
        self.pause
    }

    pub fn take(&mut self) {
        if let Some(result) = self.lane.take() {
            self.stop = None;
            // Refused memory or errors fall back to card search.
            drop(result);
        }
    }

    pub fn start(&mut self, app: &App, table: u32) {
        if !self.is_open || self.tried == Some(table) || !self.lane.is_free() {
            return;
        }
        if self.pause.is_some_and(|until| Instant::now() < until) {
            return;
        }
        self.pause = None;
        let shelf = app.state.shelf();
        let turn = self.hold.get_or_insert_with(|| shelf.hold_index()).turn();
        let stop = Overtaken::default();
        let source = Source::of(app, None).until(stop.clone());
        #[cfg(test)]
        let limit = self.limit;
        let job = move || {
            #[cfg(test)]
            if let Some(limit) = limit {
                return source.load_index_within(turn, limit);
            }
            source.load_index(turn)
        };
        if self.lane.start(app, job) {
            self.tried = Some(table);
            self.stop = Some(stop);
        } else {
            self.pause = Some(Instant::now() + RETRY_PAUSE);
        }
    }
}
