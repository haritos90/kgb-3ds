//! Options: Play later, the search and the check.

use server::config::Check;
use server::state::Checks;
use ui::Label;
use ui::model::{Bottom, Key, List, Menu, MenuRow, Opens, StoreSection, Tone};
use ui::screens::MENU_WINDOW;

use super::{Page, State};
use crate::app::App;
use crate::language;
use crate::nav::{Effect, Keys};

/// The rows of Options, top to bottom.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    /// Puts the game on Play later, or takes it off.
    Later,
    Search,
    ClearSearch,
    CheckNow,
}

const GAME_ACTS: [Act; 4] = [Act::Later, Act::Search, Act::ClearSearch, Act::CheckNow];
const LIST_ACTS: [Act; 3] = [Act::Search, Act::ClearSearch, Act::CheckNow];

/// What Play later's row offers for the selected game.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Later {
    Add,
    Remove,
    /// Installed games are not put on it.
    Installed,
    Full,
}

pub(super) fn menu_row(name: String, value: String, tone: Tone, opens: Opens, is_enabled: bool) -> MenuRow {
    MenuRow { name, value, note: String::new(), tone, opens, is_enabled }
}

/// A menu headed `title`; its note names where it opened.
pub(super) fn menu(title: Label, note: Label, rows: List<MenuRow>, shift: i32) -> Bottom {
    Bottom::Menu(Menu {
        title: language::string(title),
        note: language::string(note),
        has_back: true,
        rows,
        shift,
        actions: Vec::new(),
        header: None,
        picker: None,
    })
}

impl State {
    fn later(&self) -> Option<Later> {
        let line = self.games.line(self.games.chosen.cursor.cursor())?;
        Some(match &line.row {
            row if row.is_listed() => Later::Remove,
            row if row.is_installed() => Later::Installed,
            _ if self.games.is_later_full() => Later::Full,
            _ => Later::Add,
        })
    }

    fn acts(&self) -> &'static [Act] {
        if self.section == StoreSection::Games && self.has_item() { &GAME_ACTS } else { &LIST_ACTS }
    }

    /// The check that brings the section's table.
    fn table_check(&self) -> Check {
        match self.section {
            StoreSection::Homebrew => Check::List,
            StoreSection::Games => Check::Games,
        }
    }

    fn can(&self, app: &App, act: Act) -> bool {
        match act {
            Act::Later => matches!(self.later(), Some(Later::Add | Later::Remove)),
            Act::Search => true,
            Act::ClearSearch => self.chosen().search.is_active(),
            Act::CheckNow => !app.homebrew.is_running(),
        }
    }

    fn act(&self) -> Act {
        let acts = self.acts();
        acts.get(self.place.cursor()).copied().unwrap_or(Act::CheckNow)
    }

    /// Whether the row under the cursor may act.
    pub(super) fn can_choose(&self, app: &App) -> bool {
        self.can(app, self.act())
    }

    /// A chooses, B goes back; a tap chooses its row.
    pub(super) fn options_input(&mut self, app: &App, keys: &Keys) -> Effect {
        if keys.is_pressed(Key::B) {
            self.page = Page::Panel;
            return Effect::None;
        }
        let total = self.acts().len();
        self.place.step(keys.up_down, total, MENU_WINDOW);
        if let Some(row) = keys.row {
            self.place.tap(row, total, MENU_WINDOW);
        }
        let is_chosen = keys.row.is_some() || keys.is_pressed(Key::A);
        if !is_chosen || !self.can_choose(app) {
            return Effect::None;
        }
        self.page = Page::Panel;
        match self.act() {
            Act::Later => {
                if let Some(line) = self.games.line(self.games.chosen.cursor.cursor()) {
                    self.games.mark(app, line.row.id(), !line.row.is_listed());
                }
            }
            Act::Search => {
                // A closed keyboard comes back to Options.
                self.page = Page::Options;
                return self.ask_search();
            }
            Act::ClearSearch => {
                self.chosen_mut().search.clear();
            }
            Act::CheckNow => {
                let wanted = self.table_check();
                if let Some(checks) = Checks::of(|check| check == wanted) {
                    app.check_by_hand(checks);
                }
            }
        }
        Effect::None
    }

    fn later_row(&self) -> MenuRow {
        let row = |name: Label, why: Option<Label>| {
            let tone = if why.is_some() { Tone::Muted } else { Tone::Plain };
            let opens = if why.is_some() { Opens::Nothing } else { Opens::Page };
            menu_row(language::string(name), why.map_or_default(language::string), tone, opens, why.is_none())
        };
        match self.later() {
            Some(Later::Remove) => row(Label::StoreRemoveLater, None),
            Some(Later::Installed) => row(Label::StoreAddLater, Some(Label::StoreStandingInstalled)),
            Some(Later::Full) => row(Label::StoreAddLater, Some(Label::ValueFull)),
            Some(Later::Add) | None => row(Label::StoreAddLater, None),
        }
    }

    pub(super) fn options_bottom(&self, app: &App) -> Bottom {
        let acts = self.acts();
        let search = self.chosen().search.text();
        let searched = if search.is_empty() { String::new() } else { format!("“{search}”") };
        let plain = |act: Act, name: Label, value: &str, tone: Tone| {
            menu_row(language::string(name), value.to_string(), tone, Opens::Page, self.can(app, act))
        };
        let row = |at: usize| match acts[at] {
            Act::Later => self.later_row(),
            Act::Search => plain(Act::Search, Label::StoreSearch, &searched, Tone::Muted),
            Act::ClearSearch => plain(Act::ClearSearch, Label::StoreClearSearch, "", Tone::Plain),
            Act::CheckNow => plain(Act::CheckNow, Label::StoreCheckNow, "", Tone::Plain),
        };
        let rows = self.place.list(acts.len(), MENU_WINDOW, row);
        menu(Label::HeadStore, Label::HeadOptions, rows, self.place.shift(acts.len(), MENU_WINDOW))
    }
}
