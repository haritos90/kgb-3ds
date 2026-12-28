//! An app's notes and screenshots, read as a page opens.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::failure::Fault;
use server::store::details::{Details, Shot};
use server::store::prose;
use ui::Label;
use ui::model::{FactGroup, StoreSection};

use super::card::More;
use super::orders::{self, Told};
use super::{Page, State};
use crate::app::App;
use crate::language;
use crate::nav::{Lane, fact_page};

/// What an app's own file tells of it.
#[derive(Default)]
pub struct Extra {
    notes: Vec<String>,
    pub shots: Vec<Shot>,
    wiki: Option<String>,
    /// What its store says before an install.
    before: Vec<String>,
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

impl Extra {
    fn of(Details { notes, shots, wiki, before, .. }: Details) -> Extra {
        let lines = before.iter().flat_map(|text| text.lines()).filter(|line| !line.trim().is_empty());
        Extra { notes: prose::plain(&notes), shots, wiki, before: lines.map(String::from).collect() }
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
            let found = source.told(&told).map(Extra::of);
            (!is_closed.load(Ordering::Acquire)).then_some(Read { told, found })
        });
    }

    /// What the page's app tells of itself, once read.
    pub fn found(&self) -> Option<&Result<Extra, Fault>> {
        self.kept.as_ref().filter(|read| self.wanted.as_ref() == Some(&read.told)).map(|read| &read.found)
    }

    fn read(&self) -> Option<&Extra> {
        self.found().and_then(|found| found.as_ref().ok())
    }

    /// Its screenshots, once read.
    pub fn shots(&self) -> &[Shot] {
        self.read().map_or(&[], |extra| extra.shots.as_slice())
    }
}

impl State {
    /// Where the open page's app tells of itself.
    fn told(&self) -> Option<Told> {
        let is_open = matches!(self.page, Page::Options | Page::Details { .. } | Page::Shots { .. });
        let listed = self.acted().filter(|_| is_open && self.section == StoreSection::Homebrew)?;
        let added =
            self.added_id().and_then(|_| self.added.shelf()).map(|shelf| Told::Row(shelf.clone(), listed.place));
        Some(added.unwrap_or_else(|| Told::File(listed.release.app.clone())))
    }

    /// Follows the open page to the app it shows.
    pub(super) fn follow_extras(&mut self, app: &App) {
        let told = self.told();
        self.extras.follow(app, told);
    }

    /// What the open page's app tells beside its row.
    pub(super) fn told_more(&self) -> More {
        let read = self.extras.read();
        let before = read.map(|extra| extra.before.clone()).filter(|lines| !lines.is_empty());
        More {
            notes: self.notes(),
            before: before.map(|lines| FactGroup { lines, ..fact_page::group(Label::GroupBefore, Vec::new()) }),
            wiki: read.and_then(|extra| extra.wiki.as_deref()).map(|link| fact_page::fact(Label::FactWiki, link)),
        }
    }

    /// Its change notes, or why there are none yet.
    fn notes(&self) -> FactGroup {
        let lines = match self.extras.found() {
            None => vec![language::PENDING.into()],
            Some(Ok(extra)) => extra.notes.clone(),
            Some(Err(fault)) => vec![language::cause(fault)],
        };
        FactGroup { lines, ..fact_page::group(Label::GroupNotes, Vec::new()) }
    }
}
