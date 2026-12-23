//! The Titles tab: games, system and homebrew, the selected below.

mod backups;
mod card;
mod encryption;
mod export;
pub mod facts;
mod firm;
mod homebrew;
mod icons;
mod launch;
mod menu;
mod mods;
mod page;
mod panel;
mod patching;
mod played;
mod properties;
pub mod release;
mod rom;
mod saves;
mod search;
mod tickets;
pub mod uninstall;
mod view;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

pub use self::launch::{
    Launch, Launching, NotedJumps, Outcome as LaunchOutcome, Prep as LaunchPrep, finish as finish_launch,
};
use server::config::{Filter, View};
use server::sources;
use server::store::homebrew::Apps;
use server::store::sources::standing::Here;
use server::titles::homebrew::HomebrewFile;
use server::titles::play_time::Played;
use server::titles::rows::{self, Row, RowId};
use server::titles::{self as families, Family};
use ui::Label;
use ui::model::controls;
use ui::model::{Key, Place};
use ui::pace::Glide;
use ui::screens::{self, TITLE_LIST_ROWS};

use self::backups::Backups;
pub use self::backups::Restore;
use self::encryption::Encryptions;
pub use self::export::Export;
use self::export::Exporting;
use self::homebrew::{Cached, Homebrew};
use self::icons::LargeIcon;
use self::mods::ModsFolders;
use self::page::{Origin, Page};
use self::played::History;
use self::properties::Properties;
use self::saves::Saves;
use self::tickets::Tickets;
use super::lane::Lane;
use super::{Ask, Control, Effect, Frame, Keys, RowCursor};
use crate::app::App;
use crate::language;
use crate::period::{RETRY_PAUSE, SLIDE, SLIDE_STEP};

/// The last reading, its files gathered from the rows.
fn known(cached: &Cached, shown: &[Row], hidden: &[HomebrewFile]) -> Cached {
    let files = shown.iter().filter_map(Row::file).chain(hidden).cloned().collect();
    Cached { files, ..cached.clone() }
}

fn own_id(app: &App) -> Option<u64> {
    app.plat.own_title().map(|(id, _)| id)
}

/// What the list on screen was built from.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Built {
    /// Moves with every row of the title list.
    stamp: u32,
    /// Moves when a title comes or goes.
    turn: u32,
    view: View,
    /// Readings of the homebrew files and releases.
    homebrew: u32,
    /// Moves with every change of the search.
    search: u32,
    /// Someone added a store, whose apps are looked for.
    has_added: bool,
}

pub struct State {
    view: View,
    title: RowCursor,
    /// The rows on screen, and each one's look.
    shown: Vec<Row>,
    looks: Vec<panel::Look>,
    /// Titles each filter shows.
    counts: [usize; Filter::ALL.len()],
    /// Homebrew titles behind their latest release, once scanned.
    outdated: Option<usize>,
    /// The homebrew table's apps as they stand here.
    apps: Option<Arc<Apps>>,
    /// What finds added stores' apps; none without a store.
    here: Option<Arc<Here>>,
    /// Files of rows the filter hides, for the next build.
    hidden: Vec<HomebrewFile>,
    /// The FIRMs, app versions and release list, as last read.
    cached: Cached,
    /// The earliest the title list is asked for again.
    list_pause: Option<Instant>,
    built: Option<Built>,
    /// The row under the cursor, which the cursor follows.
    selected: Option<RowId>,
    saves: Saves,
    backups: Backups,
    /// Removes what an uninstall sheet ticked; failures are logged.
    removal: Lane<std::io::Result<()>>,
    /// Reads `.3dsx` side files off-thread before uninstalling.
    sheet_lane: Lane<Ask>,
    wanted_sheet: Option<uninstall::Wanted>,
    exporting: Exporting,
    page: Page,
    search: search::Narrowed,
    /// The actions menu's row.
    action: Place,
    tickets: Tickets,
    mods: ModsFolders,
    played: History,
    patching: patching::Patching,
    homebrew: Homebrew,
    large_icon: LargeIcon,
    encryptions: Encryptions,
    properties: Properties,
    /// The filter pills above and the chips below, sliding.
    pills: Glide,
    chips: Glide,
}

impl State {
    /// Shown as `view` until View or a filter changes it.
    pub fn new(view: View) -> Box<State> {
        Box::new(State {
            view,
            title: RowCursor::default(),
            shown: Vec::new(),
            looks: Vec::new(),
            counts: [0; Filter::ALL.len()],
            outdated: None,
            apps: None,
            here: None,
            hidden: Vec::new(),
            cached: Cached::default(),
            list_pause: None,
            built: None,
            selected: None,
            saves: Saves::default(),
            backups: Backups::default(),
            removal: Lane::default(),
            sheet_lane: Lane::default(),
            wanted_sheet: None,
            exporting: Exporting::default(),
            page: Page::Panel,
            search: search::Narrowed::default(),
            action: Place::default(),
            tickets: Tickets::default(),
            mods: ModsFolders::default(),
            played: History::default(),
            patching: patching::Patching::default(),
            homebrew: Homebrew::default(),
            large_icon: LargeIcon::default(),
            encryptions: Encryptions::default(),
            properties: Properties::default(),
            pills: Glide::new(SLIDE, SLIDE_STEP),
            chips: Glide::new(SLIDE, SLIDE_STEP),
        })
    }

    pub fn view(&self) -> View {
        self.view
    }

    /// When a resting cursor's work starts, or a slide steps.
    pub fn until(&self) -> Option<Instant> {
        [self.saves.until(), self.pills.until(), self.chips.until()].into_iter().flatten().min()
    }

    /// Slides the filters toward the one in use.
    fn slide_filters(&mut self, now: Instant) {
        let (locale, filter) = (language::locale(), panel::filter(self.view.filter));
        let search = self.search.text.text();
        let pills = screens::title_pills_rest(locale, &self.counts, filter, search, self.pills.target());
        let chips = screens::title_chips_rest(locale.language, filter, self.chips.target());
        self.pills.aim(pills, now);
        self.chips.aim(chips, now);
        self.pills.build(now);
        self.chips.build(now);
    }

    /// What the rows would be built from now.
    fn key(&self, app: &App) -> Built {
        let (stamp, turn) = (app.plat.titles_stamp(), app.plat.titles_turn());
        let (homebrew, search) = (self.homebrew.readings(), self.search.text.stamp());
        Built { stamp, turn, view: self.view, homebrew, search, has_added: !app.stores.list().is_empty() }
    }

    /// Whether the rows lag the title list, as when busy.
    pub fn is_behind(&self, app: &App) -> bool {
        app.plat.has_titles() && self.built != Some(self.key(app))
    }

    /// Reads the list again; a finished install leaves no stamp.
    pub fn reload(&mut self) {
        self.built = None;
        self.forget();
        self.homebrew.reload();
    }

    /// Reads the `.3dsx` files and the release list again.
    pub fn reload_homebrew(&mut self) {
        self.homebrew.reload();
    }

    /// Facts that may have changed with the list.
    fn forget(&mut self) {
        self.saves.forget();
        self.tickets.forget();
        self.mods.forget();
        self.large_icon.forget();
        self.encryptions.forget();
    }

    /// Rebuilds the rows when the lists or the view changed.
    pub fn follow(&mut self, app: &App) {
        let key = self.key(app);
        if self.built == Some(key) {
            return;
        }
        let facts = app.plat.title_facts();
        // The old list stays shown while a new one loads.
        let Some(mut found) = app.plat.with_titles_now(|all| families::families(all.to_vec(), &facts)) else {
            self.follow_unlisted(app);
            return self.keep_listed(app);
        };
        // Files from a new reading, else from the old rows.
        let files = if let Some(files) = self.homebrew.take_into(&mut self.cached) {
            self.shown.clear();
            self.hidden.clear();
            files
        } else {
            let mut files = rows::into_files(std::mem::take(&mut self.shown));
            files.append(&mut self.hidden);
            files
        };
        sources::apply(&mut found, &self.cached.sourced);
        let releases = &self.cached.table.releases.releases;
        let listed = rows::rows(found, files, &self.cached.firms, &self.cached.games.roms, releases, self.view.order);
        self.outdated = (key.homebrew > 0).then(|| rows::outdated(&listed));
        self.follow_apps(&listed, &key);
        let search = &self.search.text;
        let (listed, mut unmatched) = rows::searched(listed, |row| search.matches(&[row.name()]));
        self.counts = rows::counts(&listed);
        let (shown, mut hidden) = rows::filtered(listed, self.view.filter);
        hidden.append(&mut unmatched);
        self.hidden = hidden;
        if self.built.is_some_and(|built| built.turn != key.turn) {
            self.forget();
        }
        if self.built.is_some_and(|built| built.homebrew != key.homebrew) {
            self.large_icon.forget();
        }
        self.played.follow(key.turn);
        self.looks = shown.iter().map(panel::look).collect();
        self.shown = shown;
        let is_same_view = self.built.is_some_and(|built| (built.view, built.search) == (key.view, key.search));
        self.built = Some(key);
        if let Some(at) = self.selected.as_ref().and_then(|id| self.shown.iter().position(|row| row.is(id))) {
            // A row named meanwhile leaves the selected one in place.
            if is_same_view {
                self.title.follow(at, self.shown.len(), TITLE_LIST_ROWS);
            } else {
                self.title.jump(at, self.shown.len(), TITLE_LIST_ROWS);
            }
        }
        self.select(self.title.cursor());
    }

    /// Keeps the cursor off sections, in view, and noted.
    fn select(&mut self, at: usize) {
        let at = rows::settle(&self.shown, at);
        let is_headed = at.checked_sub(1).and_then(|above| self.shown.get(above)).is_some_and(Row::is_section);
        self.title.jump_headed(at, self.shown.len(), TITLE_LIST_ROWS, is_headed);
        let row = self.shown.get(self.title.cursor());
        if !row.zip(self.selected.as_ref()).is_some_and(|(row, id)| row.is(id)) {
            self.selected = row.and_then(Row::id);
            self.cancel_sheet();
            self.page = self.page.without_row();
        }
    }

    /// Forgets the program whose question is still to open.
    pub fn cancel_sheet(&mut self) {
        self.wanted_sheet = None;
    }

    fn current_row(&self) -> Option<&Row> {
        self.shown.get(self.title.cursor()).filter(|row| !row.is_section())
    }

    /// The family under the cursor, if it is one.
    fn current(&self) -> Option<&Family> {
        match self.current_row() {
            Some(Row::Title { family, .. }) => Some(family),
            _ => None,
        }
    }

    /// The `.3dsx` or FIRM file's path under the cursor.
    fn current_path(&self) -> Option<&str> {
        match self.current_row() {
            Some(Row::File { file, .. }) => Some(&file.path),
            Some(Row::Firm { firm, .. }) => firm.file().map(|file| file.path.as_str()),
            Some(Row::Rom { rom, .. }) => Some(&rom.path),
            _ => None,
        }
    }

    /// The selected family's ID, for its tickets.
    fn selected_family(&self) -> Option<u64> {
        match self.selected {
            Some(RowId::Family(id)) => Some(id),
            _ => None,
        }
    }

    /// To the card once the save pages' game is gone.
    fn keep_page(&mut self) {
        if matches!(self.page, Page::SaveData | Page::Backups) && self.is_save_game_gone() {
            self.page = Page::Panel;
        }
    }

    pub fn input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        let page = self.page;
        self.follow(frame.app);
        self.keep_page();
        // A key meant for a page just closed does nothing.
        if self.page != page {
            return Effect::None;
        }
        match self.page {
            Page::Panel => return self.panel_input(keys),
            Page::Menu => return self.menu_input(frame, keys),
            Page::Tickets => self.tickets_input(keys),
            Page::View { at, from } => self.view_input(keys, at, from),
            Page::Properties { from } => self.properties_input(keys, from),
            Page::SaveData => return self.save_data_input(frame, keys),
            Page::Backups => return self.backups_input(frame, keys),
        }
        Effect::None
    }

    /// Up and Down move; Left, Right and chips filter.
    fn panel_input(&mut self, keys: &Keys) -> Effect {
        self.select(rows::step(&self.shown, self.title.cursor(), keys.up_down));
        let turned = (keys.side != 0).then(|| super::cycle(&Filter::ALL, self.view.filter, keys.side));
        if let Some(filter) = keys.chip.and_then(|i| Filter::ALL.get(i).copied()).or(turned) {
            // The cursor stays on its row while it is shown.
            self.view.filter = filter;
        }
        let has_row = self.current_row().is_some();
        if keys.is_pressed(Key::B) {
            self.clear_search();
        } else if keys.is_search {
            return self.search_touched();
        } else if keys.is_chord {
            return self.ask_search();
        } else if keys.is_pressed(controls::titles::VIEW.key) {
            self.open_view(Origin::Panel);
        } else if has_row && keys.is_pressed(controls::titles::OPTIONS.key) {
            self.open_menu();
        } else if has_row && keys.is_pressed(controls::titles::PROPERTIES.key) {
            self.open_properties(Origin::Panel);
        }
        Effect::None
    }

    /// The bottom line: A and B where they act.
    pub fn controls(&self, frame: &Frame) -> Vec<Control> {
        let text = |label: Label| language::text(label);
        let back = Control::hint(&[Key::B], text(Label::HintBack));
        let choose = Control::hint(&[Key::A], text(Label::HintChoose));
        match self.page {
            Page::Panel => {
                let open = Control::bound(&controls::titles::OPTIONS);
                let clear = Control::named(&[Key::B], Label::ControlClearSearch);
                let has_row = self.current_row().is_some();
                let search = Control::chord(&[Key::L, Key::R], Label::ControlSearch);
                has_row
                    .then_some(open)
                    .into_iter()
                    .chain(self.is_searching().then_some(clear))
                    .chain([search])
                    .collect()
            }
            Page::Menu => self.can_choose(frame.app).then_some(choose).into_iter().chain([back]).collect(),
            Page::SaveData | Page::Backups => {
                self.can_choose_save().then_some(choose).into_iter().chain([back]).collect()
            }
            Page::View { .. } => vec![choose, back],
            Page::Tickets | Page::Properties { .. } => vec![back],
        }
    }

    /// Whether the start scan is over, read or cancelled.
    pub fn has_read(&self) -> bool {
        self.homebrew.has_ended()
    }

    /// A visit reads what a cancelled start scan left unread.
    pub fn visit(&mut self) {
        self.homebrew.read_unread();
    }

    /// Outdated homebrew count once the start scan finishes.
    pub fn outdated_homebrew(&self) -> Option<usize> {
        self.outdated
    }

    /// Cached play tallies for off-thread launch workers.
    pub fn plays(&self) -> Option<Arc<HashMap<u64, Played>>> {
        self.played.plays()
    }

    #[cfg(test)]
    pub fn core_launches(&self, core: u64, minute: u32) -> Option<u32> {
        self.played.launches(core, minute)
    }

    /// Reads the `.3dsx` files at start or when stale.
    pub fn prepare_homebrew(&mut self, app: &App) {
        self.homebrew.prepare(app, || known(&self.cached, &self.shown, &self.hidden));
    }

    /// Lists dropped titles again and reads the play history, unseen.
    pub fn prepare_unseen(&mut self, app: &App) {
        self.keep_listed(app);
        self.played.prepare(app);
    }

    /// Lists and reads titles once nothing installs; retries paced.
    fn keep_listed(&mut self, app: &App) {
        if !app.plat.wants_titles_read() {
            self.list_pause = None;
            return;
        }
        let is_due = self.list_pause.is_none_or(|until| Instant::now() >= until);
        if is_due && !app.state.is_installing() {
            app.plat.clone().load_titles(&app.state, &app.storages);
            self.list_pause = Some(Instant::now() + RETRY_PAUSE);
        }
    }

    /// Follows the list, fits cursors, reads in the background.
    pub fn prepare(&mut self, frame: &Frame) -> Option<Ask> {
        if self.removal.take().is_some() {
            // The removal ended; its lists are read again.
            self.homebrew.reload();
        }
        self.homebrew.prepare(frame.app, || known(&self.cached, &self.shown, &self.hidden));
        self.follow(frame.app);
        self.slide_filters(frame.now);
        self.keep_page();
        let family = match self.shown.get(self.title.cursor()) {
            Some(Row::Title { family, .. }) => Some(family.as_ref()),
            _ => None,
        };
        self.saves.prepare(frame.app, family.and_then(|family| family.base.as_ref()), frame.now);
        self.encryptions.prepare(frame.app, family);
        self.backups.prepare(frame.app, matches!(self.page, Page::SaveData | Page::Backups));
        let source = self.looks.get(self.title.cursor()).and_then(|look| look.source.as_ref());
        self.large_icon.prepare(frame.app, source);
        self.played.prepare(frame.app);
        let is_reading = matches!(self.page, Page::Properties { .. });
        if let Some(family) = self.selected_family().filter(|_| self.page != Page::Panel) {
            self.tickets.prepare(frame.app, family);
            self.mods.prepare(frame.app);
            self.fit_tickets();
        }
        let row = self.shown.get(self.title.cursor()).filter(|row| is_reading && !row.is_section());
        self.properties.prepare(frame.app, row);
        if is_reading {
            self.fit_properties(frame);
        }
        self.next_sheet(frame)
    }
}
