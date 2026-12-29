//! The Homebrew section: the kept table's apps.

use std::sync::Arc;

use server::homebrew::Release;
use server::homebrew::standing::lists_title;
use server::store::homebrew::{App, Apps, Narrowed, View};
use server::store::note::Origin;
use server::store::words::named;
use server::store::{Counts, Filter, Section, Sort, Standing};
use server::titles::found::{Installed, Source};
use server::titles::homebrew;
use server::titles::ready::Readiness;
use ui::model::StoreSection;
use ui::screens::STORE_LIST_ROWS;

use super::orders::{Told, Wanted};
use super::search::Before;
use super::{Chosen, Page, State};
use crate::nav::titles::release::{in_full, latest};
use crate::nav::{RowCursor, titles};

/// One outdated homebrew app, for System > Updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutdatedApp {
    pub name: String,
    pub installed: String,
    pub latest: String,
}

/// Homebrew update count and whether Updates can open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct HomebrewUpdates {
    pub count: Option<usize>,
    pub can_open: bool,
}

fn outdated_in(apps: &Apps) -> Vec<OutdatedApp> {
    let mut found: Vec<OutdatedApp> = (0..apps.len() as u16)
        .filter_map(|at| apps.app(at))
        .filter(|app| app.standing == Standing::Update)
        .map(|app| OutdatedApp {
            name: app.release.name.clone(),
            installed: app.found.and_then(|found| found.version.as_deref()).map_or_default(in_full),
            latest: latest(app.release).unwrap_or_default(),
        })
        .collect();
    found.sort_by_key(|app| app.name.to_ascii_lowercase());
    found
}

/// The apps shown, and what chose them.
pub struct Homebrew {
    pub chosen: Chosen,
    /// None shows every category.
    pub category: Option<String>,
    pub sort: Sort,
    built: Option<(Arc<Apps>, View)>,
    /// The table on the card gave no app.
    pub is_misread: bool,
    narrowed: Narrowed,
    /// The app under the cursor, which the cursor follows.
    selected: Option<String>,
}

/// The app that runs now, by title or program.
#[derive(Clone, Copy)]
pub struct Running {
    title: Option<u64>,
    is_program: bool,
}

impl Running {
    pub fn of(app: &crate::app::App) -> Running {
        Running { title: app.plat.own_title().map(|(id, _)| id), is_program: app.plat.runs_as_homebrew() }
    }

    pub fn is(self, release: &Release) -> bool {
        let is_own = |file: &String| homebrew::is_program(file) && homebrew::is_app(file);
        self.title.is_some_and(|id| lists_title(release, id)) || (self.is_program && release.files.iter().any(is_own))
    }
}

/// Whether only another install makes `app` start.
pub fn is_broken(app: &App) -> bool {
    app.found.and_then(|found| found.readiness).is_some_and(Readiness::is_broken)
}

/// Whether KGB's record alone tells the version of `found`.
pub fn is_recorded(found: &Installed) -> bool {
    found.source == Source::Record
}

/// What a sheet needs of `app`.
pub fn wanted(app: App<'_>, running: Running) -> Wanted {
    let App { release, found, .. } = app;
    // Mending it is no second install.
    let standing = if is_broken(&app) { Standing::Absent } else { app.standing };
    let told = if release.app.is_empty() { Told::Nowhere } else { Told::File(release.app.clone()) };
    Wanted {
        origin: Origin::Table,
        store: String::new(),
        app: named(&release.name),
        version: release.version.clone(),
        latest: latest(release).unwrap_or_default(),
        released: release.released.clone(),
        told,
        twin: String::new(),
        standing,
        installed: found.and_then(|found| found.version.as_deref()).map_or_default(in_full),
        is_recorded: found.is_some_and(is_recorded),
        proofs: found.map_or_default(|found| found.proofs.clone()),
        ids: release.ids.clone(),
        called: release.called.to_vec(),
        is_running: running.is(release),
    }
}

impl Default for Homebrew {
    fn default() -> Homebrew {
        Homebrew {
            chosen: Chosen::default(),
            category: None,
            sort: Sort::first(Section::Homebrew, Filter::All),
            built: None,
            is_misread: false,
            narrowed: Narrowed::default(),
            selected: None,
        }
    }
}

impl Homebrew {
    pub fn sorted(sort: Sort) -> Homebrew {
        Homebrew { sort, ..Homebrew::default() }
    }

    fn view(&self) -> View {
        View {
            filter: self.chosen.filter,
            category: self.category.clone(),
            sort: self.sort,
            text: self.chosen.search.text().to_string(),
        }
    }

    /// Narrows `apps` again once they or the view changed.
    pub fn follow(&mut self, apps: Option<Arc<Apps>>) {
        let Some(apps) = apps else { return };
        if self.built.as_ref().is_none_or(|(known, _)| !Arc::ptr_eq(known, &apps)) {
            self.category.take_if(|category| !apps.has_category(category));
        }
        let view = self.view();
        let was = self.built.take_if(|(known, shown)| !Arc::ptr_eq(known, &apps) || *shown != view);
        if self.built.is_some() {
            return;
        }
        self.narrowed = apps.narrow(&view);
        let is_same_view = was.is_some_and(|(_, shown)| shown == view);
        self.built = Some((apps, view));
        let total = self.narrowed.shown.len();
        let wanted = self.selected.take();
        if let Some(at) = wanted.and_then(|name| self.place(&name)) {
            if is_same_view {
                self.chosen.cursor.follow(at, total, STORE_LIST_ROWS);
            } else {
                self.chosen.cursor.jump(at, total, STORE_LIST_ROWS);
            }
        }
        self.select();
    }

    fn name(&self, at: usize) -> Option<&String> {
        self.app(at).map(|app| &app.release.name)
    }

    /// Where the list holds the app called `name`.
    pub fn place(&self, name: &str) -> Option<usize> {
        (0..self.narrowed.shown.len()).find(|at| self.name(*at).is_some_and(|known| known == name))
    }

    /// The same choices without the apps, for a later visit.
    pub fn rested(self) -> Homebrew {
        Homebrew { built: None, narrowed: Narrowed::default(), ..self }
    }

    /// The table's row behind row `at` of the list.
    pub fn table_row(&self, at: usize) -> Option<u16> {
        self.narrowed.shown.get(at).copied()
    }

    /// The table's row under the cursor.
    pub fn selected_row(&self) -> Option<u16> {
        self.table_row(self.chosen.cursor.cursor())
    }

    /// Keeps the cursor in the list and notes its app.
    pub fn select(&mut self) {
        // Unread apps keep the place to come back to.
        if self.built.is_none() {
            return;
        }
        self.chosen.cursor.fit(self.narrowed.shown.len(), STORE_LIST_ROWS);
        self.selected = self.name(self.chosen.cursor.cursor()).cloned();
    }

    /// Puts the cursor on `name`, among all when it hides.
    pub fn show(&mut self, name: String) {
        if self.place(&name).is_none() {
            (self.chosen.filter, self.category) = (Filter::All, None);
        }
        self.chosen.search.clear();
        (self.built, self.selected) = (None, Some(name));
    }

    /// Shows the Updates filter, clearing search and category.
    pub fn show_updates(&mut self) {
        self.chosen.filter = Filter::Updates;
        self.chosen.search.clear();
        self.category = None;
        self.go_to_top();
        self.built = None;
    }

    /// Forgets the selected app, as for a new search.
    pub fn go_to_top(&mut self) {
        (self.chosen.cursor, self.selected) = (RowCursor::default(), None);
    }

    /// Notes the search and the row, to come back to.
    pub(super) fn note_search(&mut self, page: Page) {
        self.chosen.note(page, self.selected.clone());
    }

    /// Goes back to the row noted.
    pub(super) fn go_back(&mut self, before: Before) {
        (self.chosen.cursor, self.selected) = (before.cursor, before.selected);
    }

    /// The app in row `at` of the list.
    pub fn app(&self, at: usize) -> Option<App<'_>> {
        let (apps, _) = self.built.as_ref()?;
        apps.app(*self.narrowed.shown.get(at)?)
    }

    /// Every app of the table, whatever the view keeps.
    fn every(&self) -> impl Iterator<Item = App<'_>> {
        let apps = self.built.as_ref().map(|(apps, _)| apps);
        apps.into_iter().flat_map(|apps| (0..apps.len() as u16).filter_map(|at| apps.app(at)))
    }

    /// The app called `name`, whatever the view keeps.
    pub fn find(&self, name: &str) -> Option<App<'_>> {
        self.every().find(|app| app.release.name == name)
    }

    /// Every app with a newer version, whatever the view keeps.
    pub fn updates(&self) -> impl Iterator<Item = App<'_>> {
        self.every().filter(|app| app.standing == Standing::Update)
    }

    pub fn apps(&self) -> Option<&Arc<Apps>> {
        self.built.as_ref().map(|(apps, _)| apps)
    }

    pub fn narrowed(&self) -> &Narrowed {
        &self.narrowed
    }

    /// Rows each filter shows; none before the first reading.
    pub fn counts(&self) -> Option<Counts> {
        self.built.as_ref().map(|_| self.narrowed.counts)
    }

    /// Whether there are apps, read while no title was listed.
    pub fn is_unmarked(&self) -> bool {
        self.built.as_ref().is_some_and(|(apps, _)| apps.is_unmarked() && !apps.is_empty())
    }

    /// Whether a table is kept; none before the first reading.
    pub fn has_table(&self) -> Option<bool> {
        self.built.as_ref().map(|(apps, _)| !apps.is_empty())
    }

    /// The bytes it holds beside itself and the table.
    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        let Narrowed { shown, categories, .. } = &self.narrowed;
        let names: usize = categories.iter().map(|(name, _)| name.capacity()).sum();
        let apps = self.built.as_ref().map_or_default(|(apps, _)| apps.bytes());
        apps + shown.capacity() * size_of::<u16>() + categories.capacity() * size_of::<(String, usize)>() + names
    }
}

impl State {
    /// Syncs Homebrew's list from loaded titles with no I/O.
    pub fn sync_homebrew(&mut self, titles: &titles::State) {
        self.homebrew.is_misread = titles.has_misread();
        self.homebrew.follow(titles.apps().map(|apps| self.work.correct(apps)));
    }

    fn marked_homebrew<'a>(&'a self, titles: &'a titles::State) -> Option<&'a Apps> {
        let from_store = self.homebrew.apps().map(Arc::as_ref).filter(|apps| !apps.is_unmarked());
        from_store.or_else(|| titles.apps().map(Arc::as_ref).filter(|apps| !apps.is_unmarked()))
    }

    /// Outdated homebrew state matching the Homebrew tab's Updates filter.
    pub fn homebrew_updates(&self, titles: &titles::State) -> HomebrewUpdates {
        if !titles.is_table_ready() {
            return HomebrewUpdates::default();
        }
        if titles.is_nand_unread() {
            return HomebrewUpdates { count: titles.outdated_homebrew(), can_open: false };
        }
        let Some(apps) = self.marked_homebrew(titles) else {
            return HomebrewUpdates::default();
        };
        let count = (0..apps.len() as u16)
            .filter(|at| apps.app(*at).is_some_and(|app| app.standing == Standing::Update))
            .count();
        HomebrewUpdates { count: Some(count), can_open: count > 0 }
    }

    /// Outdated homebrew apps matching the Homebrew tab's Updates filter.
    #[inline(never)]
    pub fn homebrew_outdated(&self, titles: &titles::State) -> Vec<OutdatedApp> {
        if !titles.is_table_ready() {
            return Vec::new();
        }
        if titles.is_nand_unread() {
            return titles.outdated_sd_apps();
        }
        self.marked_homebrew(titles).map_or_else(Vec::new, outdated_in)
    }

    /// Opens Homebrew on Universal-DB filtered to Updates.
    pub fn show_homebrew_updates(&mut self) {
        self.enter(StoreSection::Homebrew);
        self.show_at(0);
        self.homebrew.show_updates();
        (self.page, self.opened) = (Page::Panel, None);
    }
}
