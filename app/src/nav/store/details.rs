//! All that is known of the selected row, scrolled.

use ui::Language;
use ui::model::{FactGroup, FactRow, Top};
use ui::screens::{PROPERTY_ROWS, PROPERTY_WINDOW, property_rows};

use crate::language;
use crate::nav::Keys;
use crate::nav::fact_page::{self, moved, scrolled};

/// The open row's facts, long values wrapped.
#[derive(Default)]
pub struct Details {
    /// What the rows were wrapped from.
    made: Option<(Language, Vec<FactGroup>)>,
    rows: Vec<FactRow>,
    /// Pixels scrolled.
    offset: i32,
}

impl Details {
    /// Goes back to the top, for another row.
    pub fn open(&mut self) {
        self.offset = 0;
    }

    /// Wraps `groups` again once they changed.
    pub fn fit(&mut self, groups: Vec<FactGroup>) {
        let made = Some((language::current(), groups));
        if self.made != made {
            self.rows = made.as_ref().map_or_default(|(_, groups)| property_rows(groups));
            self.made = made;
        }
    }

    /// Up and Down step rows, Left and Right pages.
    pub fn input(&mut self, keys: &Keys) {
        self.offset = scrolled(self.offset, keys, PROPERTY_WINDOW, self.rows.len());
    }

    /// Left and Right turn pages; Up and Down stay free.
    pub fn turn(&mut self, keys: &Keys) {
        self.offset = moved(self.offset, keys.side * PROPERTY_ROWS as i32, PROPERTY_WINDOW, self.rows.len());
    }

    /// Whether more rows wait than the screen shows.
    pub fn is_long(&self) -> bool {
        self.rows.len() > PROPERTY_ROWS
    }

    pub fn top(&self) -> Top {
        fact_page::top(&self.rows, self.offset)
    }

    /// The pixels scrolled and the page's rows.
    pub fn place(&self) -> (i32, usize) {
        (self.offset, self.rows.len())
    }
}
