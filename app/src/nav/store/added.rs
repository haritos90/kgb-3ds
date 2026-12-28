//! The stores someone added, each a section of the tab.

use std::sync::Arc;
use std::time::Instant;

use server::failure::Fault;
use server::state::Reach;
use server::store::note::Origin;
use server::store::sources::identity::{StoreId, shown};
use server::store::sources::{Source, called};
use server::store::unistore::Catalogue;
use server::store::{Sort, SortKey};
use server::time::{self, Formats};
use ui::Label;
use ui::lang::capitalized;
use ui::model::{AddedStore, FactGroup, StoreCheck, StoreDetail, StoreSection};

use super::homebrew::Homebrew;
use super::orders::{Told, Wanted};
use super::sheet::of_store;
use super::shelf::{Basis, Shelf};
use super::{Page, State};
use crate::app::App;
use crate::language;
use crate::nav::fact_page::fact;
use crate::nav::{Frame, Lane, titles};
use crate::period::CURSOR_REST;

/// Reads a shelf for the basis it comes back with.
type Shelves = Lane<(Basis, Result<Shelf, Fault>)>;

/// What an app's store says of it, by row.
struct About {
    catalogue: Arc<Catalogue>,
    row: u16,
    words: String,
}

/// The store whose section is open.
struct Open {
    id: StoreId,
    list: Homebrew,
    shelf: Option<Arc<Shelf>>,
    /// Why its kept file gave no shelf.
    fault: Option<Fault>,
    /// What either was read from.
    basis: Option<Basis>,
    about: Option<About>,
    /// Since when the cursor has stayed on a row.
    rest: Option<(u16, Instant)>,
}

/// An added store's first order: it tells no stars.
pub(super) fn first_sort() -> Sort {
    Sort::by(SortKey::Name)
}

/// The added stores as the tab shows them.
#[derive(Default)]
pub struct Added {
    /// As last listed.
    sources: Arc<Vec<Source>>,
    /// Those that wait for a fetch, or are fetched now.
    fetching: Vec<StoreId>,
    open: Option<Box<Open>>,
    /// How each other store was left, without its apps.
    pub(super) left: Vec<(StoreId, Homebrew)>,
    /// The section to open once the stores are read.
    pub(super) awaited: Option<StoreId>,
    shelves: Shelves,
    abouts: Lane<About>,
}

/// What a check changes of the stores, as shown.
pub(super) fn listed(app: &App) -> impl std::hash::Hash {
    let told = |source: &Source| {
        let fault = source.fault.as_ref().map(|fault| fault.failure as usize);
        (source.id, source.is_new, source.checked, fault, app.stores.is_fetching(source.id))
    };
    app.stores.list().iter().map(told).collect::<Vec<_>>()
}

impl Open {
    /// Takes a finished reading, then asks for a newer one.
    fn follow(&mut self, app: &App, source: &Source, titles: &titles::State, noted: u32, lane: &Shelves) {
        if let Some((basis, read)) = lane.take().filter(|(basis, _)| basis.id == self.id) {
            match read {
                Ok(shelf) => (self.shelf, self.fault) = (Some(Arc::new(shelf)), None),
                Err(fault) => self.fault = Some(fault),
            }
            self.basis = Some(basis);
        }
        self.list.follow(self.shelf.as_ref().map(|shelf| shelf.apps.clone()));
        let Some(apps) = titles.apps().filter(|_| !source.is_new && lane.is_free()) else { return };
        let here = if apps.is_unmarked() { None } else { titles.here().cloned() };
        if here.is_none() && !apps.is_unmarked() {
            // The next list of titles brings it.
            return;
        }
        let basis = Basis::new(source, apps.releases().clone(), here, noted);
        if self.basis.as_ref() == Some(&basis) {
            return;
        }
        // After a failed reading, the rows may be another file's.
        let known = self.basis.as_ref().filter(|old| self.fault.is_none() && old.is_file_of(&basis));
        let known = known.and(self.shelf.as_ref()).map(|shelf| shelf.catalogue.clone());
        let (stores, sd, state) = (app.stores.clone(), app.sd.clone(), app.state.clone());
        lane.start(app, move || {
            let file = || stores.catalogue(basis.id).map(|file| Arc::new(file.for_3ds()));
            let read =
                known.map_or_else(file, Ok).map(|catalogue| basis.shelf(&stores, catalogue, (sd.as_ref(), &state)));
            (basis, read)
        });
    }

    /// The words of the app in `row`, once read.
    fn words(&self, row: u16) -> Option<&str> {
        let (about, shelf) = self.about.as_ref().zip(self.shelf.as_ref())?;
        let is_its = about.row == row && Arc::ptr_eq(&about.catalogue, &shelf.catalogue);
        is_its.then_some(about.words.as_str())
    }

    /// The row with unread words, and since when it rests.
    fn unread(&self) -> Option<(u16, Instant)> {
        self.rest.filter(|(row, _)| self.shelf.is_some() && self.words(*row).is_none())
    }

    /// Reads the selected app's words once the cursor rested.
    fn follow_about(&mut self, app: &App, lane: &Lane<About>, (now, is_awaited): (Instant, bool)) {
        if let Some(about) = lane.take() {
            self.about = Some(about);
        }
        let row = self.list.selected_row();
        if row != self.rest.map(|(row, _)| row) {
            self.rest = row.map(|row| (row, now));
        }
        let Some((row, since)) = self.unread().filter(|_| lane.is_free()) else { return };
        let is_due = is_awaited || now.saturating_duration_since(since) >= CURSOR_REST;
        let Some(shelf) = self.shelf.as_ref().filter(|_| is_due) else { return };
        let (stores, id, catalogue) = (app.stores.clone(), self.id, shelf.catalogue.clone());
        let is_started = lane.start(app, move || {
            let opened = stores.open(id, &catalogue, usize::from(row));
            let words = opened.map_or_default(|opened| opened.app.release.description);
            About { catalogue, row, words }
        });
        if !is_started {
            // No thread free: tried again after another rest.
            self.rest = None;
        }
    }
}

impl Added {
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    pub fn id(&self) -> Option<StoreId> {
        self.open.as_ref().map(|open| open.id)
    }

    pub fn list(&self) -> Option<&Homebrew> {
        self.open.as_ref().map(|open| &open.list)
    }

    pub fn list_mut(&mut self) -> Option<&mut Homebrew> {
        self.open.as_mut().map(|open| &mut open.list)
    }

    pub fn shelf(&self) -> Option<&Arc<Shelf>> {
        self.open.as_ref()?.shelf.as_ref()
    }

    /// The store whose section is open, as last listed.
    pub fn source(&self) -> Option<&Source> {
        let id = self.id()?;
        self.sources.iter().find(|source| source.id == id)
    }

    pub fn is_fetching(&self, id: StoreId) -> bool {
        self.fetching.contains(&id)
    }

    /// The name of the open store; empty for none.
    pub fn name(&self) -> String {
        self.source().map_or_default(|source| called(&self.sources, source, language::current()))
    }

    /// Opens `id`'s section as it was left; none closes it.
    pub fn open(&mut self, id: Option<StoreId>) {
        self.awaited = None;
        if self.id() == id {
            return;
        }
        if let Some(old) = self.open.take() {
            self.left.push((old.id, old.list.rested()));
        }
        self.open = id.map(|id| {
            let at = self.left.iter().position(|(left, _)| *left == id);
            let first = || Homebrew::sorted(first_sort());
            let list = at.map_or_else(first, |at| self.left.swap_remove(at).1);
            Box::new(Open { id, list, shelf: None, fault: None, basis: None, about: None, rest: None })
        });
    }

    /// Follows the stores; false once the open one is gone.
    pub fn follow_list(&mut self, app: &App) -> bool {
        // Asked first: the list may arrive between the two.
        let is_read = app.stores.is_read();
        self.sources = app.stores.list();
        let ids = self.sources.iter().map(|source| source.id);
        self.fetching = ids.filter(|id| app.stores.is_fetching(*id)).collect();
        let is_listed = |id: StoreId| self.sources.iter().any(|source| source.id == id);
        if is_read {
            self.left.retain(|(id, _)| is_listed(*id));
            self.awaited.take_if(|id| !is_listed(*id));
        }
        let is_gone = self.id().is_some_and(|id| !is_listed(id));
        if is_gone {
            self.open = None;
        }
        if self.open.is_none() {
            // Nothing read for a section that closed is kept.
            drop((self.shelves.take(), self.abouts.take()));
        }
        !is_gone
    }

    /// Follows the open store's apps; `noted` moves with the note.
    pub fn follow(&mut self, frame: &Frame, titles: &titles::State, noted: u32, is_awaited: bool) {
        let Some(open) = &mut self.open else { return };
        let Some(source) = self.sources.iter().find(|source| source.id == open.id) else { return };
        open.follow(frame.app, source, titles, noted, &self.shelves);
        open.follow_about(frame.app, &self.abouts, (frame.now, is_awaited));
    }

    /// When the resting cursor's app is read.
    pub fn until(&self) -> Option<Instant> {
        let (_, since) = self.open.as_ref()?.unread()?;
        self.abouts.is_free().then_some(since + CURSOR_REST)
    }

    /// Whether the selected app's words are still to come.
    pub fn waits_for_words(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.unread().is_some())
    }

    /// `wanted` as the open store offers it; Homebrew's stays.
    pub fn offering(&self, wanted: Wanted, row: u16) -> Wanted {
        let Some((id, shelf)) = self.id().zip(self.shelf()) else { return wanted };
        Wanted {
            origin: id.origin(),
            store: self.name(),
            twin: shelf.twin(row).map_or_default(str::to_string),
            told: if shelf.has_scripts(row) { Told::Row(shelf.clone(), row) } else { Told::Nowhere },
            // The signed table alone speaks for titles.
            ids: Vec::new(),
            called: Vec::new(),
            ..wanted
        }
    }

    /// The bytes of the open store, then of those left.
    #[cfg(test)]
    pub fn bytes(&self) -> [usize; 2] {
        let open = self.open.as_ref().map_or_default(|open| {
            size_of::<Open>() + open.shelf.as_ref().map_or_default(|shelf| shelf.bytes()) + open.list.bytes()
        });
        let left = self.left.iter().map(|(_, list)| list.bytes()).sum::<usize>();
        [open, left + self.left.capacity() * size_of::<(StoreId, Homebrew)>()]
    }

    /// How the open store's list came, or comes.
    fn check(&self, tells_installed: bool) -> StoreCheck {
        let Some((open, source)) = self.open.as_ref().zip(self.source()) else { return StoreCheck::Never };
        match &open.shelf {
            _ if self.is_fetching(open.id) => StoreCheck::Checking,
            _ if source.fault.is_some() => StoreCheck::Failed,
            _ if open.fault.is_some() => StoreCheck::Unread,
            None if source.is_new => StoreCheck::Never,
            None => StoreCheck::Reading,
            Some(shelf) if shelf.apps.is_unmarked() && tells_installed => StoreCheck::Unlisted,
            Some(_) => StoreCheck::Current,
        }
    }
}

impl State {
    /// Follows the stores; without the open one, back to Universal-DB.
    pub(super) fn follow_stores(&mut self, app: &App) {
        if !self.added.follow_list(app) {
            if self.section == StoreSection::Homebrew {
                (self.page, self.opened) = (Page::Panel, None);
                self.rest_filters();
            } else {
                (self.other.page, self.other.opened) = (Page::Panel, None);
                self.other = super::SectionUi::new();
            }
        }
        let homebrew_panel = match self.section {
            StoreSection::Homebrew => self.page == Page::Panel,
            StoreSection::Games => self.other.page == Page::Panel,
        };
        if homebrew_panel
            && !self.games.is_searching()
            && let Some(id) = self.added.awaited.take_if(|id| self.added.sources.iter().any(|source| source.id == *id))
        {
            self.open_added(id);
        }
    }

    /// How many Homebrew stores: Universal-DB, then each added store.
    pub(super) fn sections(&self) -> usize {
        1 + self.added.sources().len()
    }

    /// The place of the open Homebrew store among them.
    pub(super) fn section_at(&self) -> usize {
        let added = |id: StoreId| self.added.sources().iter().position(|source| source.id == id);
        self.added.id().and_then(added).map_or(0, |at| 1 + at)
    }

    /// Shows the Homebrew store at `at` as it was left.
    pub(super) fn show_at(&mut self, at: usize) {
        let added = at.checked_sub(1).and_then(|at| self.added.sources().get(at)).map(|source| source.id);
        if at == self.section_at() || (at > 0 && added.is_none()) {
            return;
        }
        self.added.open(added);
        if self.section == StoreSection::Homebrew {
            self.rest_filters();
        }
    }

    /// Shows the section of a store that just joined.
    pub(super) fn open_added(&mut self, id: StoreId) {
        self.games.close_search();
        self.added.open(Some(id));
        if self.section == StoreSection::Homebrew {
            self.page = Page::Panel;
            self.rest_filters();
        } else {
            self.other = super::SectionUi::new();
        }
    }

    /// The name of the open Homebrew store.
    pub(super) fn store_name(&self) -> String {
        if self.added_id().is_some() { self.added.name() } else { language::string(Label::StoreUniversalDb) }
    }

    /// The section's app list: Homebrew's, or an added store's.
    pub(super) fn apps(&self) -> &Homebrew {
        self.added.list().unwrap_or(&self.homebrew)
    }

    pub(super) fn apps_mut(&mut self) -> &mut Homebrew {
        self.added.list_mut().unwrap_or(&mut self.homebrew)
    }

    /// Where the apps of the list come from.
    pub(super) fn origin(&self) -> Origin {
        self.added_id().map_or(Origin::Table, StoreId::origin)
    }

    /// How the open added store's list came; none without one.
    pub(super) fn added_check(&self) -> Option<StoreCheck> {
        self.added_id()?;
        Some(self.added.check(self.chosen().filter.tells_installed()))
    }

    /// When the open added store last answered.
    fn checked(&self, frame: &Frame) -> Option<String> {
        let at = self.added.source().map(|source| source.checked).filter(|at| *at != 0)?;
        let formats = Formats { date: frame.settings.date, time: frame.settings.time };
        Some(language::recent(at, time::now(), formats))
    }

    /// The open store's facts; `frame` adds the check.
    pub(super) fn store_group(&self, frame: Option<&Frame>) -> Option<FactGroup> {
        self.added_id()?;
        let source = self.added.source()?;
        let author = (!source.author.is_empty()).then(|| fact(Label::FactAuthor, source.author.as_str()));
        let checked = frame.and_then(|frame| self.checked(frame)).map(|at| fact(Label::FactChecked, at));
        let why = frame.and_then(|_| self.added_fault()).map(|fault| {
            let cause = capitalized(&fault.record(language::current()));
            [fact(Label::FactCause, cause), fact(Label::FactAdvice, language::advice(fault.failure))]
        });
        let facts = author.into_iter().chain([fact(Label::DiagAddress, shown(&source.link))]).chain(checked);
        let facts = facts.chain(why.into_iter().flatten());
        Some(of_store(&self.added.name(), facts.collect()))
    }

    /// Whether the open store's list is still to be read.
    pub(super) fn is_reading_list(&self) -> bool {
        self.added.open.as_ref().is_some_and(|open| open.basis.is_none() || !self.added.shelves.is_free())
    }

    /// Reads the open store's kept file again if that failed.
    pub(super) fn read_again(&mut self) {
        if let Some(open) = self.added.open.as_mut().filter(|open| open.fault.is_some()) {
            open.basis = None;
        }
    }

    /// Asks for the open added store's file again.
    pub(super) fn check_added(&self, app: &App) {
        let asked = self.added.id().map(|id| app.stores.refresh(id, Reach::Anywhere));
        // Gone since: the list falls back by itself.
        if matches!(asked, Some(Ok(_))) {
            app.work_stores();
        }
    }

    /// What the open store's last check or reading met.
    fn added_fault(&self) -> Option<&Fault> {
        let (open, source) = self.added.open.as_ref().zip(self.added.source())?;
        // A new check outdates what the last one said.
        let is_told = !self.added.is_fetching(open.id);
        source.fault.as_ref().or(open.fault.as_ref()).filter(|_| is_told)
    }

    /// What the card tells of the open added store.
    pub(super) fn added_store(&self, frame: &Frame) -> Option<AddedStore> {
        self.added_id()?;
        let source = self.added.source()?;
        let (check, checked) = (self.added_check()?, self.checked(frame));
        let fault = self.added_fault();
        Some(AddedStore {
            name: self.added.name(),
            author: source.author.clone(),
            address: shown(&source.link),
            check,
            checked: checked.map_or_default(|at| language::fill(Label::ValueCheckedAt, &[&at])),
            cause: fault.map_or_default(language::cause),
            advice: fault.map_or_default(|fault| language::advice(fault.failure)),
        })
    }

    /// The Homebrew app beside the one in row `at`.
    pub(super) fn twin(&self, at: usize) -> Option<&str> {
        self.added_id()?;
        self.added.shelf()?.twin(self.apps().table_row(at)?)
    }

    /// `app` with the words its added store has for it.
    pub(super) fn described(&self, app: StoreDetail) -> StoreDetail {
        let words = || self.added_id().and_then(|_| self.added.open.as_ref()?.words(self.apps().selected_row()?));
        match words() {
            Some(words) => StoreDetail { description: words.into(), ..app },
            None => app,
        }
    }
}
