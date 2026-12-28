//! Options: the row's actions, the search and the check.

use server::config::Check;
use server::failure::Failure;
use server::state::Checks;
use server::store::Standing;
use server::store::homebrew::App as Listed;
use server::store::words::named;
use server::toast::Toast;
use ui::Label;
use ui::model::{Bottom, Command, Key, List, Menu, MenuRow, Opens, Pager, Place, StoreSection, Tone};
use ui::screens::{MENU_WINDOW, STORE_LIST_ROWS};

use super::homebrew::{Running, is_broken, wanted};
use super::orders::{Told, Wanted};
use super::reading::Line;
use super::sheet::{Every, Forget, Kind, Remove, Run};
use super::{Page, State};
use crate::app::App;
use crate::language;
use crate::nav::fact_page::NONE;
use crate::nav::{Ask, Control, Effect, Keys};

/// The rows of Options, top to bottom.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// Opens all that is known of the row.
    Details,
    /// Installs the app, updates it, or installs it again.
    Run,
    /// Removes what the Store placed.
    Remove,
    /// Opens its screenshots.
    Shots,
    /// Updates every app that has a newer version.
    UpdateAll,
    /// Puts the game on Play later, or takes it off.
    Later,
    Search,
    ClearSearch,
    CheckNow,
    /// Takes the added store off.
    Forget,
}

/// The rows Options opened with; whether each may act now.
#[derive(Default)]
pub struct Options {
    acts: Vec<(Act, bool)>,
}

/// What Options or Details opened on.
pub enum Target {
    App(String),
    Game(u64),
}

const LIST_ACTS: [Act; 3] = [Act::Search, Act::ClearSearch, Act::CheckNow];

/// What Play later's row offers for the selected game.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Later {
    Add,
    Remove,
    /// Installed games are not put on it.
    Installed,
    /// The game may be installed: no title is listed yet.
    Unknown,
    Full,
}

pub(super) fn menu_row(name: String, value: String, tone: Tone, opens: Opens, is_enabled: bool) -> MenuRow {
    MenuRow { name, value, note: String::new(), tone, opens, is_enabled }
}

/// A menu headed `title`; its note names where it opened.
pub(super) fn menu(title: String, note: Label, rows: List<MenuRow>, shift: i32) -> Bottom {
    Bottom::Menu(Menu {
        title,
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
    /// Opens `page` on the row under the cursor.
    pub(super) fn open_on_row(&mut self, page: Page) {
        let at = self.chosen().cursor.cursor();
        self.opened = match self.section {
            StoreSection::Homebrew => self.apps().app(at).map(|app| Target::App(app.release.name.clone())),
            StoreSection::Games => self.games.line(at).map(|line| Target::Game(line.row.id())),
        };
        self.page = page;
    }

    /// Opens Details on the table's homebrew app called `name`.
    pub fn show_homebrew(&mut self, name: String) {
        self.enter(StoreSection::Homebrew);
        self.show_at(0);
        self.homebrew.show(name.clone());
        self.details.open();
        (self.page, self.opened) = (Page::Details { is_from_options: false }, Some(Target::App(name)));
    }

    /// Opens Details on the games table's title `id`.
    pub fn show_game(&mut self, id: u64) {
        self.enter(StoreSection::Games);
        self.games.show(id);
        self.details.open();
        (self.page, self.opened) = (Page::Details { is_from_options: false }, Some(Target::Game(id)));
    }

    /// Keeps the cursor on the page's row; closes without it.
    pub(super) fn follow_opened(&mut self) {
        if !matches!(self.page, Page::Options | Page::Details { .. } | Page::Shots { .. }) {
            return;
        }
        let place = match &self.opened {
            None => return,
            Some(Target::App(name)) => self.apps().place(name),
            Some(Target::Game(id)) => {
                if self.games.is_seeking(*id) {
                    return;
                }
                self.games.place(*id)
            }
        };
        let total = self.total();
        match place {
            Some(at) => self.chosen_mut().cursor.follow(at, total, STORE_LIST_ROWS),
            None => self.page = Page::Panel,
        }
        self.select();
    }

    /// The app that Options or Details opened on.
    pub(super) fn acted(&self) -> Option<Listed<'_>> {
        let Some(Target::App(name)) = &self.opened else { return None };
        self.apps().find(name)
    }

    /// The game they opened on, while it is listed.
    pub(super) fn acted_game(&self) -> Option<&Line> {
        let Some(Target::Game(id)) = self.opened else { return None };
        self.games.line(self.games.place(id)?)
    }

    /// The name of what Options opened on, else the tab's.
    pub(super) fn options_head(&self) -> String {
        match (self.acted(), self.acted_game()) {
            (Some(app), _) => app.release.name.clone(),
            (None, Some(line)) => line.row.name().to_string(),
            (None, None) => {
                let label = if self.section == StoreSection::Homebrew { Label::HeadHomebrew } else { Label::HeadStore };
                language::string(label)
            }
        }
    }

    fn later(&self) -> Option<Later> {
        let line = self.acted_game()?;
        Some(match &line.row {
            _ if line.is_listed() => Later::Remove,
            row if row.is_installed() => Later::Installed,
            _ if self.games.is_unmarked() => Later::Unknown,
            _ if self.games.is_later_full() => Later::Full,
            _ => Later::Add,
        })
    }

    /// Opens Options on the row under the cursor.
    pub(super) fn open_options(&mut self, app: &App) {
        self.open_on_row(Page::Options);
        self.place = Place::default();
        self.options.acts = self.offers(app).into_iter().map(|act| (act, self.can(app, act))).collect();
    }

    /// Notes, once a frame, which rows may act now.
    pub(super) fn follow_options(&mut self, app: &App) {
        if self.page == Page::Options {
            self.options.acts = self.options.acts.iter().map(|(act, _)| (*act, self.can(app, *act))).collect();
        }
    }

    /// What Options offers on its row.
    fn offers(&self, app: &App) -> Vec<Act> {
        let own = match self.section {
            StoreSection::Games => vec![(Act::Later, self.opened.is_some())],
            StoreSection::Homebrew => {
                let wanted = self.selected(app).filter(|wanted| !wanted.is_running);
                let is_placed = wanted.as_ref().is_some_and(|wanted| self.work.is_placed(&wanted.origin, &wanted.app));
                let has_updates = self.apps().updates().nth(1).is_some();
                vec![
                    (Act::Run, wanted.is_some()),
                    (Act::Remove, is_placed),
                    (Act::Shots, self.opened.is_some()),
                    (Act::UpdateAll, has_updates),
                ]
            }
        };
        let forget = self.added_id().map(|_| Act::Forget);
        let details = (Act::Details, self.opened.is_some());
        [details]
            .into_iter()
            .chain(own)
            .filter(|(_, is_shown)| *is_shown)
            .map(|(act, _)| act)
            .chain(LIST_ACTS)
            .chain(forget)
            .collect()
    }

    /// `listed` as its store offers it.
    fn wanted(&self, listed: Listed, running: Running) -> Wanted {
        let place = listed.place;
        self.added.offering(wanted(listed, running), place)
    }

    fn selected(&self, app: &App) -> Option<Wanted> {
        self.acted().map(|listed| self.wanted(listed, Running::of(app)))
    }

    /// `old` as its store lists it now; none once gone.
    pub(super) fn relisted(&self, app: &App, old: &Wanted) -> Option<Wanted> {
        let open_origin = self
            .added
            .id()
            .map_or(server::store::note::Origin::Table, server::store::sources::identity::StoreId::origin);
        if open_origin != old.origin {
            return Some(old.clone());
        }
        self.apps().find(&old.app).map(|listed| self.wanted(listed, Running::of(app)))
    }

    /// The selected app, unless unknown, running or worked on.
    fn free_app(&self, app: &App) -> Option<Wanted> {
        let is_under_way = self.work.under_way(app);
        let known = self.selected(app).filter(|wanted| wanted.standing != Standing::Unknown);
        known.filter(|wanted| !wanted.is_running && !is_under_way(&wanted.origin, &wanted.app))
    }

    /// The same, when the store has scripts for it.
    fn runnable(&self, app: &App) -> Option<Wanted> {
        self.free_app(app).filter(|wanted| wanted.told != Told::Nowhere)
    }

    /// The updates that no run brings already.
    fn free_updates(&self, app: &App) -> Vec<Wanted> {
        let (is_under_way, running) = (self.work.under_way(app), Running::of(app));
        let updates = self.apps().updates().map(|listed| self.wanted(listed, running));
        updates.filter(|wanted| !is_under_way(&wanted.origin, &wanted.app)).collect()
    }

    /// Whether an update may run that no run brings already.
    fn has_free_update(&self, app: &App) -> bool {
        let (is_under_way, running) = (self.work.under_way(app), Running::of(app));
        let origin = self.origin();
        let is_free = |listed: &Listed| !is_under_way(&origin, &named(&listed.release.name));
        self.apps().updates().any(|listed| !running.is(listed.release) && is_free(&listed))
    }

    fn open_sheet(&mut self, kind: Kind) -> Effect {
        Effect::Ask(Ask::Store(self.work.sheet(kind)))
    }

    /// The sheet before the selected app's install or update.
    pub(super) fn run_sheet(&mut self, app: &App) -> Effect {
        if self.section != StoreSection::Homebrew {
            return Effect::None;
        }
        match self.runnable(app) {
            Some(wanted) => return self.open_sheet(Kind::Run(Run::new(wanted, None))),
            None => self.refuse_second(app),
        }
        Effect::None
    }

    /// Says that work on the selected app goes on already.
    fn refuse_second(&self, app: &App) {
        let is_under_way = self.work.under_way(app);
        if self.acted().is_some_and(|listed| is_under_way(&self.origin(), &named(&listed.release.name))) {
            app.refusals.because(Toast::NotStarted, Failure::AlreadyRunning);
        }
    }

    /// What taking the open store off ends, and what stays.
    fn forget_sheet(&mut self, app: &App) -> Effect {
        let Some((id, from)) = self.added.id().zip(self.store_group(None)) else { return Effect::None };
        let forget = Forget::new(app, &self.work, id, from);
        self.open_sheet(Kind::Forget(forget))
    }

    /// Install, Update or Install again, as the app stands.
    fn run_label(&self) -> Label {
        match self.acted().filter(|app| !is_broken(app)).map(|app| app.standing) {
            Some(Standing::Installed | Standing::Ahead) => Label::StoreInstallAgain,
            Some(Standing::Update) => Label::StoreUpdate,
            Some(Standing::Absent | Standing::New | Standing::Unknown) | None => Label::StoreInstall,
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
            Act::Shots => !self.extras.shots().is_empty(),
            Act::Remove => self.free_app(app).is_some(),
            Act::UpdateAll => self.has_free_update(app),
            Act::Later => matches!(self.later(), Some(Later::Add | Later::Remove)),
            Act::Details | Act::Search | Act::Forget => true,
            Act::ClearSearch => self.chosen().search.is_active(),
            Act::CheckNow => match self.added_id() {
                Some(id) => !self.added.is_fetching(id),
                None => !app.homebrew.is_busy(self.table_check()),
            },
        }
    }

    /// The act under the cursor, if it may act now.
    pub(super) fn ready_act(&self) -> Option<Act> {
        self.options.acts.get(self.place.cursor()).filter(|(_, can_act)| *can_act).map(|(act, _)| *act)
    }

    /// A chooses, B goes back; a tap chooses its row.
    pub(super) fn options_input(&mut self, app: &App, keys: &Keys) -> Effect {
        if keys.is_pressed(Key::B) {
            self.page = Page::Panel;
            return Effect::None;
        }
        let total = self.options.acts.len();
        self.place.step(keys.up_down, total, MENU_WINDOW);
        self.place.scroll(keys.scroll, total, MENU_WINDOW);
        if let Some(row) = keys.row {
            self.place.tap(row, total, MENU_WINDOW);
        }
        let is_chosen = keys.row.is_some() || keys.is_pressed(Key::A);
        let at_cursor = self.options.acts.get(self.place.cursor());
        let Some((act, can_act)) = at_cursor.copied().filter(|_| is_chosen) else { return Effect::None };
        if !can_act {
            if matches!(act, Act::Run | Act::Remove) {
                self.refuse_second(app);
            }
            return Effect::None;
        }
        let effect = self.act_on(app, act);
        // A closed keyboard comes back to Options.
        if !matches!(act, Act::Search | Act::Details | Act::Shots) {
            self.page = Page::Panel;
        }
        effect
    }

    /// Reads again a kept table that shows no app.
    fn read_unshown(&self, app: &App) {
        let is_unshown = self.section == StoreSection::Homebrew && self.homebrew.has_table() != Some(true);
        if is_unshown && app.homebrew.last_checked(Check::List).is_some() {
            app.state.ask_card_read();
        }
    }

    fn act_on(&mut self, app: &App, act: Act) -> Effect {
        match act {
            Act::Details => {
                self.details.open();
                self.page = Page::Details { is_from_options: true };
            }
            Act::Run => return self.run_sheet(app),
            Act::Shots => self.open_shots(),
            Act::Remove => {
                let wanted = self.free_app(app);
                return wanted.map_or(Effect::None, |wanted| self.open_sheet(Kind::Remove(Remove::new(wanted))));
            }
            Act::UpdateAll => {
                let updates = self.free_updates(app);
                return self.open_sheet(Kind::Every(Every::new(updates)));
            }
            Act::Later => {
                if let Some((id, is_listed)) = self.acted_game().map(|line| (line.row.id(), line.is_listed())) {
                    self.games.mark(app, id, !is_listed);
                }
            }
            Act::Search => return Effect::Search,
            Act::ClearSearch => {
                self.chosen_mut().search.clear();
            }
            Act::Forget => return self.forget_sheet(app),
            Act::CheckNow if self.added_id().is_some() => self.check_added(app),
            Act::CheckNow => {
                let wanted = self.table_check();
                if let Some(checks) = Checks::of(|check| check == wanted) {
                    app.check_by_hand(checks);
                }
                self.read_unshown(app);
            }
        }
        Effect::None
    }

    /// How many screenshots the app has, once told.
    fn shots_count(&self) -> String {
        match self.extras.found() {
            None => language::PENDING.into(),
            Some(Ok(extra)) if extra.shots.is_empty() => language::string(Label::ValueNone),
            Some(Ok(extra)) => language::count(extra.shots.len() as u64),
            Some(Err(_)) => NONE.into(),
        }
    }

    fn later_row(&self) -> MenuRow {
        let (name, why) = match self.later() {
            Some(Later::Remove) => (Label::StoreRemoveLater, None),
            Some(Later::Installed) => (Label::StoreAddLater, Some(Label::StoreStandingInstalled)),
            Some(Later::Unknown) => (Label::StoreAddLater, Some(Label::StoreStandingUnknown)),
            Some(Later::Full) => (Label::StoreAddLater, Some(Label::ValueFull)),
            Some(Later::Add) | None => (Label::StoreAddLater, None),
        };
        let (tone, opens) = if why.is_some() { (Tone::Muted, Opens::Nothing) } else { (Tone::Plain, Opens::Page) };
        menu_row(language::string(name), why.map_or_default(language::string), tone, opens, why.is_none())
    }

    pub(super) fn options_bottom(&self, app: &App) -> Bottom {
        let acts = &self.options.acts;
        let search = self.chosen().search.text();
        let searched = if search.is_empty() { String::new() } else { format!("“{search}”") };
        let doing = self.acted().and_then(|listed| self.doing(&listed.release.name)).map(|line| line.text);
        let doing = doing.unwrap_or_else(|| language::string(Label::JobQueued));
        let row = |at: usize| {
            let (act, can_act) = acts[at];
            let plain = |name: Label, value: &str, tone: Tone| {
                menu_row(language::string(name), value.to_string(), tone, Opens::Page, can_act)
            };
            let run = |name: Label| {
                let is_offered =
                    act != Act::Run || self.free_app(app).is_none_or(|wanted| wanted.told != Told::Nowhere);
                let why = match (can_act, is_offered) {
                    (true, _) => String::new(),
                    _ if self.apps().is_unmarked() => language::string(Label::StoreStandingUnknown),
                    (false, true) => doing.clone(),
                    (false, false) => language::string(Label::ValueNotOffered),
                };
                plain(name, &why, Tone::Muted)
            };
            match act {
                Act::Details => plain(Label::StoreDetails, "", Tone::Plain),
                Act::Run => run(self.run_label()),
                Act::Shots => plain(Label::StoreShots, &self.shots_count(), Tone::Muted),
                Act::Remove => run(Label::StoreRemove),
                Act::UpdateAll => run(Label::StoreUpdateAll),
                Act::Later => self.later_row(),
                Act::Search => plain(Label::StoreSearch, &searched, Tone::Muted),
                Act::ClearSearch => plain(Label::StoreClearSearch, "", Tone::Plain),
                Act::CheckNow => plain(Label::StoreCheckNow, "", Tone::Plain),
                Act::Forget => plain(Label::StoreForget, "", Tone::Plain),
            }
        };
        let rows = self.place.list(acts.len(), MENU_WINDOW, row);
        menu(self.options_head(), Label::HeadOptions, rows, self.place.shift(acts.len(), MENU_WINDOW))
    }
}
