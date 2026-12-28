//! All that is known of the selected row, scrolled.

use ui::Language;
use ui::model::{Bottom, FactGroup, FactRow, StoreItem, StoreSection, Top};
use ui::screens::{PROPERTY_ROWS, PROPERTY_WINDOW, property_rows};

use super::options::Target;
use super::{Page, State, card, game_card};
use crate::language;
use crate::nav::fact_page::{self, Head, moved, scrolled};
use crate::nav::{Frame, Keys};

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
    /// Clears cached rows and scrolls back to the top.
    pub fn open(&mut self) {
        self.made = None;
        self.rows.clear();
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

impl State {
    /// The opened row's item; none while seeking a game.
    fn detail_item(&self, frame: &Frame) -> Option<StoreItem> {
        match self.section {
            StoreSection::Homebrew => self.item(frame),
            StoreSection::Games => {
                if matches!(self.opened, Some(Target::Game(id)) if self.games.is_seeking(id)) {
                    return None;
                }
                let line = self.acted_game()?;
                Some(StoreItem::Game(game_card::detail(line, self.games.has_table(), frame.settings.date)))
            }
        }
    }

    /// The facts of the row under the cursor.
    fn groups(&self, frame: &Frame) -> Option<Vec<FactGroup>> {
        Some(match self.detail_item(frame)? {
            StoreItem::App(mut app) => {
                if let Some(from) = self.store_group(Some(frame)) {
                    if self.added.waits_for_words() {
                        // Its row stands before the words come.
                        app.description = language::PENDING.into();
                    }
                    card::groups_from(&app, self.told_more(), from, self.twin(self.chosen().cursor.cursor()))
                } else {
                    let made = self.acted().map_or_default(|listed| card::made(listed.release));
                    card::groups(&app, made, self.told_more())
                }
            }
            StoreItem::Game(game) => game_card::groups(self.acted_game()?, &game),
        })
    }

    /// Follows the row's facts while Details is open.
    pub(super) fn fit_details(&mut self, frame: &Frame) {
        if matches!(self.page, Page::Details { .. })
            && let Some(groups) = self.groups(frame)
        {
            self.details.fit(groups);
        }
    }

    pub(super) fn details_bottom(&self, frame: &Frame) -> Bottom {
        let head = match self.detail_item(frame) {
            Some(StoreItem::App(app)) => Head { name: app.name, detail: app.author, icon: app.icon },
            Some(StoreItem::Game(game)) => Head { name: game.name, detail: game.publisher, icon: None },
            None => Head::default(),
        };
        let (offset, total) = self.details.place();
        self.with_run(frame.app, fact_page::bottom(head, offset, total))
    }
}
