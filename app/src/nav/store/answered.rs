//! The games on screen, held against the text typed since.

use std::sync::Arc;

use server::games::TitleIds;
use server::store::games::{Row, View};
use ui::model::Search;

use super::reading::{Answer, Line};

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
        // Less text finds every row that more of it did.
        self.matching = (!self.key.view.text.starts_with(&self.text))
            .then(|| lines.filter(|(_, line)| finds(&line.row)).map(|(at, _)| at).collect());
        true
    }

    /// Whether the rows are all that the text typed finds.
    pub fn is_whole(&self) -> bool {
        self.text == self.key.view.text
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
