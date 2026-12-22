//! Options: the row's actions, the search and the check.

use server::config::Check;
use server::state::Checks;
use server::store::Standing;
use ui::Label;
use ui::model::{Bottom, Command, Key, List, Menu, MenuRow, Opens, Pager, StoreSection, Tone};
use ui::screens::MENU_WINDOW;

use super::homebrew::{Running, wanted};
use super::orders::Wanted;
use super::sheet::{Every, Kind, Remove, Run};
use super::{Page, State};
use crate::app::App;
use crate::language;
use crate::nav::{Ask, Control, Effect, Keys};

/// The rows of Options, top to bottom.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// Installs the app, updates it, or installs it again.
    Run,
    /// Removes what the Store placed.
    Remove,
    /// Updates every app that has a newer version.
    UpdateAll,
    /// Puts the game on Play later, or takes it off.
    Later,
    Search,
    ClearSearch,
    CheckNow,
}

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

    /// What Options offers on the row under the cursor.
    pub(super) fn acts(&self, app: &App) -> Vec<Act> {
        let own = match self.section {
            StoreSection::Games => vec![(Act::Later, self.has_item())],
            StoreSection::Homebrew => {
                let wanted = self.selected(app).filter(|wanted| !wanted.is_running);
                let is_placed = wanted.as_ref().is_some_and(|wanted| self.work.is_placed(&wanted.app));
                let has_updates = self.homebrew.updates().nth(1).is_some();
                vec![(Act::Run, wanted.is_some()), (Act::Remove, is_placed), (Act::UpdateAll, has_updates)]
            }
        };
        own.into_iter().filter(|(_, is_shown)| *is_shown).map(|(act, _)| act).chain(LIST_ACTS).collect()
    }

    fn selected(&self, app: &App) -> Option<Wanted> {
        let listed = self.homebrew.app(self.homebrew.chosen.cursor.cursor());
        listed.map(|listed| wanted(listed, Running::of(app)))
    }

    /// The selected app, unless it runs or is worked on.
    fn free_app(&self, app: &App) -> Option<Wanted> {
        let is_under_way = self.work.under_way(app);
        self.selected(app).filter(|wanted| !wanted.is_running && !is_under_way(&wanted.origin, &wanted.app))
    }

    /// The same, when the store has scripts for it.
    fn runnable(&self, app: &App) -> Option<Wanted> {
        self.free_app(app).filter(|wanted| !wanted.file.is_empty())
    }

    /// The updates that no run brings already.
    fn free_updates(&self, app: &App) -> Vec<Wanted> {
        let (is_under_way, running) = (self.work.under_way(app), Running::of(app));
        let updates = self.homebrew.updates().map(|listed| wanted(listed, running));
        updates.filter(|wanted| !is_under_way(&wanted.origin, &wanted.app)).collect()
    }

    fn open_sheet(&mut self, kind: Kind) -> Effect {
        Effect::Ask(Ask::Store(self.work.sheet(kind)))
    }

    /// The sheet before the selected app's install or update.
    pub(super) fn run_sheet(&mut self, app: &App) -> Effect {
        let wanted = self.runnable(app).filter(|_| self.section == StoreSection::Homebrew);
        wanted.map_or(Effect::None, |wanted| self.open_sheet(Kind::Run(Run::new(wanted, None))))
    }

    /// Install, Update or Install again, as the app stands.
    fn run_label(&self) -> Label {
        let app = self.homebrew.app(self.homebrew.chosen.cursor.cursor());
        match app.map(|app| app.standing) {
            Some(Standing::Installed) => Label::StoreInstallAgain,
            Some(Standing::Update) => Label::StoreUpdate,
            Some(Standing::Absent | Standing::New) | None => Label::StoreInstall,
        }
    }

    /// Details' own key for it, where it can run.
    pub(super) fn run_control(&self, app: &App) -> Option<Control> {
        let is_open = self.section == StoreSection::Homebrew && self.runnable(app).is_some();
        is_open.then(|| Control::hint(&[Key::A], language::text(self.run_label())))
    }

    /// `page` with the app's action in its header.
    pub(super) fn with_run(&self, app: &App, page: Bottom) -> Bottom {
        match page {
            Bottom::Pager(pager) if self.run_control(app).is_some() => {
                let header = Some(Command::new(Key::A, language::string(self.run_label())));
                Bottom::Pager(Pager { header, ..pager })
            }
            other => other,
        }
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
            Act::Run => self.runnable(app).is_some(),
            Act::Remove => self.free_app(app).is_some(),
            Act::UpdateAll => self.free_updates(app).iter().any(|wanted| !wanted.is_running),
            Act::Later => matches!(self.later(), Some(Later::Add | Later::Remove)),
            Act::Search => true,
            Act::ClearSearch => self.chosen().search.is_active(),
            Act::CheckNow => !app.homebrew.is_running(),
        }
    }

    fn act(&self) -> Act {
        self.acts.get(self.place.cursor()).copied().unwrap_or(Act::CheckNow)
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
        let total = self.acts.len();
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
            Act::Run => return self.run_sheet(app),
            Act::Remove => {
                let wanted = self.free_app(app);
                return wanted.map_or(Effect::None, |wanted| self.open_sheet(Kind::Remove(Remove::new(wanted))));
            }
            Act::UpdateAll => {
                let updates = self.free_updates(app);
                return self.open_sheet(Kind::Every(Every::new(updates)));
            }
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
        let acts = &self.acts;
        let search = self.chosen().search.text();
        let searched = if search.is_empty() { String::new() } else { format!("“{search}”") };
        let plain = |act: Act, name: Label, value: &str, tone: Tone| {
            menu_row(language::string(name), value.to_string(), tone, Opens::Page, self.can(app, act))
        };
        let run = |act: Act, name: Label| {
            let is_offered = act != Act::Run || self.runnable(app).is_some() || self.free_app(app).is_none();
            let why = match (self.can(app, act), is_offered) {
                (true, _) => String::new(),
                (false, true) => language::string(Label::JobQueued),
                (false, false) => language::string(Label::ValueNotOffered),
            };
            plain(act, name, &why, Tone::Muted)
        };
        let row = |at: usize| match acts[at] {
            Act::Run => run(Act::Run, self.run_label()),
            Act::Remove => run(Act::Remove, Label::StoreRemove),
            Act::UpdateAll => run(Act::UpdateAll, Label::StoreUpdateAll),
            Act::Later => self.later_row(),
            Act::Search => plain(Act::Search, Label::StoreSearch, &searched, Tone::Muted),
            Act::ClearSearch => plain(Act::ClearSearch, Label::StoreClearSearch, "", Tone::Plain),
            Act::CheckNow => plain(Act::CheckNow, Label::StoreCheckNow, "", Tone::Plain),
        };
        let rows = self.place.list(acts.len(), MENU_WINDOW, row);
        menu(Label::HeadStore, Label::HeadOptions, rows, self.place.shift(acts.len(), MENU_WINDOW))
    }
}
