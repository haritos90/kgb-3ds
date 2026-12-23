//! What an app's own file tells, read once a page needs it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::failure::Fault;
use server::homebrew::fetch::Trust;
use server::store::details::{Details, Shot};
use server::store::prose;
use ui::Label;
use ui::model::{FactGroup, StoreSection};

use super::orders::{self, Told};
use super::placing::Source;
use super::{Page, State};
use crate::app::App;
use crate::language;
use crate::nav::{Lane, fact_page};

/// An app's change notes and screenshots.
#[derive(Default)]
pub struct Extra {
    notes: Vec<String>,
    pub shots: Vec<Shot>,
}

struct Read {
    told: Told,
    found: Result<Extra, Fault>,
}

/// The last app read, and the reading under way.
#[derive(Default)]
pub struct Extras {
    /// Whose the open page shows.
    wanted: Option<Told>,
    kept: Option<Read>,
    /// Empty when its page closed meanwhile.
    lane: Lane<Option<Read>>,
    /// Ends the reading under way.
    is_closed: Arc<AtomicBool>,
}

impl Source {
    /// What `told`'s app says of itself.
    fn extra(&self, told: &Told) -> Result<Extra, Fault> {
        let Details { notes, shots, .. } = match told {
            Told::Nowhere => Details::default(),
            Told::File(file) => self.details(self.plat.downloads(Trust::Public).as_mut(), file)?,
            Told::Row(shelf, row) => self.stores.open(shelf.id, &shelf.catalogue, usize::from(*row))?.app.details,
        };
        Ok(Extra { notes: prose::plain(&notes), shots })
    }
}

impl Extras {
    /// Reads what `told` names; none ends a reading.
    fn follow(&mut self, app: &App, told: Option<Told>) {
        if let Some(read) = self.lane.take().flatten() {
            self.kept = Some(read);
        }
        self.wanted = told;
        let Some(told) = self.wanted.clone().filter(|_| self.found().is_none()) else {
            self.is_closed.store(true, Ordering::Release);
            // The next page tries again.
            self.kept.take_if(|read| self.wanted.is_none() && read.found.is_err());
            return;
        };
        if !self.lane.is_free() {
            return;
        }
        self.is_closed = Arc::default();
        let is_closed = self.is_closed.clone();
        let source = orders::source(app, is_closed.clone());
        self.lane.start(app, move || {
            let found = source.extra(&told);
            (!is_closed.load(Ordering::Acquire)).then_some(Read { told, found })
        });
    }

    /// What the page's app tells of itself, once read.
    pub fn found(&self) -> Option<&Result<Extra, Fault>> {
        self.kept.as_ref().filter(|read| self.wanted.as_ref() == Some(&read.told)).map(|read| &read.found)
    }

    /// Its screenshots, once read.
    pub fn shots(&self) -> &[Shot] {
        self.found().and_then(|found| found.as_ref().ok()).map_or(&[], |extra| extra.shots.as_slice())
    }
}

impl State {
    /// Where the open page's app tells of itself.
    fn told(&self) -> Option<Told> {
        let is_open = matches!(self.page, Page::Options | Page::Details | Page::Shots { .. });
        let listed = self.acted().filter(|_| is_open && self.section == StoreSection::Homebrew)?;
        let added = self.added.shelf().map(|shelf| Told::Row(shelf.clone(), listed.place));
        Some(added.unwrap_or_else(|| Told::File(listed.release.app.clone())))
    }

    /// Follows the open page to the app it shows.
    pub(super) fn follow_extras(&mut self, app: &App) {
        let told = self.told();
        self.extras.follow(app, told);
    }

    /// Its change notes, or why there are none yet.
    pub(super) fn notes(&self) -> FactGroup {
        let lines = match self.extras.found() {
            None => vec![language::PENDING.into()],
            Some(Ok(extra)) => extra.notes.clone(),
            Some(Err(fault)) => vec![language::cause(fault)],
        };
        FactGroup { lines, ..fact_page::group(Label::GroupNotes, Vec::new()) }
    }
}
