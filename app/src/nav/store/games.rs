//! The Games section: a window of rows around the cursor.

use std::io;
use std::sync::Arc;
use std::time::Instant;

use server::catalog::{Genre, Listed};
use server::config::{Check, RegionFirst};
use server::failure::{Failure, Result};
use server::games::play_later::ENTRIES_MAX;
use server::games::{TitleIds, play_later};
use server::state::Note;
use server::storage::GAMES_FILE;
use server::store::games::{IS_ONE_PER_GAME, Rows, View};
use server::store::{self, Counts, Filter, Section, Sort};
use server::toast::Toast;
use ui::screens::STORE_LIST_ROWS;

use super::Chosen;
use super::reading::{Answer, Line, Source};
use crate::app::App;
use crate::homebrew::CheckState;
use crate::language;
use crate::nav::RowCursor;
use crate::nav::lane::Lane;
use crate::period::RETRY_PAUSE;

/// Rows read at a time, the cursor among them.
const WINDOW_ROWS: usize = 24;
/// The next window is asked for this near an end.
const EDGE_ROWS: usize = 4;

/// What an answer was made from.
#[derive(Clone, PartialEq)]
struct Key {
    view: View,
    installed: Arc<TitleIds>,
    /// Moves with every change of Play later.
    later: u32,
    /// Moves when another table or index came.
    table: u32,
}

/// The rows on screen, old ones until the next answer.
struct Shown {
    key: Key,
    answer: Answer,
}

pub struct Games {
    pub chosen: Chosen,
    /// None shows every type.
    pub kind: Option<Listed>,
    /// None shows every genre.
    pub genre: Option<Genre>,
    pub is_one_per_game: bool,
    region_first: RegionFirst,
    sort: Sort,
    /// Play later keeps an order of its own.
    later_sort: Sort,
    /// The installed titles, and the turn they were listed at.
    installed: Option<(u32, Arc<TitleIds>)>,
    table: u32,
    lane: Lane<(Key, io::Result<Answer>)>,
    marking: Lane<Result<()>>,
    shown: Option<Shown>,
    /// The game under the cursor, once read.
    selected: Option<u64>,
    /// Readings that failed since one worked.
    failures: u8,
    /// The earliest the next reading starts.
    pause: Option<Instant>,
}

impl Default for Games {
    fn default() -> Games {
        Games {
            chosen: Chosen::default(),
            kind: None,
            genre: None,
            is_one_per_game: IS_ONE_PER_GAME,
            region_first: RegionFirst::default(),
            sort: Sort::first(Section::Games, Filter::All),
            later_sort: Sort::first(Section::Games, Filter::PlayLater),
            installed: None,
            table: 0,
            lane: Lane::default(),
            marking: Lane::default(),
            shown: None,
            selected: None,
            failures: 0,
            pause: None,
        }
    }
}

impl Games {
    /// The order in use under the filter chosen.
    pub fn sort(&self) -> Sort {
        if self.chosen.filter == Filter::PlayLater { self.later_sort } else { self.sort }
    }

    pub fn sort_mut(&mut self) -> &mut Sort {
        if self.chosen.filter == Filter::PlayLater { &mut self.later_sort } else { &mut self.sort }
    }

    pub fn region_first(&self) -> RegionFirst {
        self.region_first
    }

    /// Leads with `region`, as the settings now say.
    pub fn lead_with(&mut self, region: RegionFirst) {
        self.region_first = region;
    }

    fn view(&self) -> View {
        View {
            filter: self.chosen.filter,
            kind: self.kind,
            genre: self.genre,
            is_one_per_game: self.is_one_per_game,
            region_first: self.region_first.code(),
            sort: self.sort(),
            text: self.chosen.search.text().to_string(),
        }
    }

    /// Reads again, as after another table or index.
    pub fn reload(&mut self) {
        self.table = self.table.wrapping_add(1);
    }

    /// When a failed reading is tried again.
    pub fn until(&self) -> Option<Instant> {
        self.pause
    }

    /// Follows the installed titles; the last known stay while busy.
    fn follow_installed(&mut self, app: &App) {
        let turn = app.plat.titles_turn();
        if self.installed.as_ref().is_some_and(|(known, _)| *known == turn) {
            return;
        }
        let Some(ids) = app.plat.with_titles_now(store::installed) else { return };
        let same = self.installed.take().map(|(_, known)| known).filter(|known| **known == ids);
        self.installed = Some((turn, same.unwrap_or_else(|| Arc::new(ids))));
    }

    /// Takes what was read; starts the reading wanted next.
    pub fn follow(&mut self, app: &App, region_first: RegionFirst) {
        self.lead_with(region_first);
        self.follow_installed(app);
        self.take_marked(app);
        self.take_answer(app);
        if self.pause.is_some_and(|until| Instant::now() < until) {
            return;
        }
        self.pause = None;
        let Some((_, installed)) = &self.installed else { return };
        let key = Key { view: self.view(), installed: installed.clone(), later: play_later::turn(), table: self.table };
        let known = self.shown.as_ref().filter(|shown| shown.key == key).map(|shown| shown.answer.rows.clone());
        if (known.is_some() && !self.is_near_edge()) || !self.lane.is_free() {
            return;
        }
        let is_same_view = self.shown.as_ref().is_some_and(|shown| shown.key.view == key.view);
        let at = if is_same_view { self.chosen.cursor.cursor() } else { 0 };
        let source = Source::of(app, installed.clone());
        let job = move || {
            let answer = source.read(&key.view, known, at, WINDOW_ROWS);
            (key, answer)
        };
        self.pause = (!self.lane.start(app, job)).then(|| Instant::now() + RETRY_PAUSE);
    }

    /// Whether the cursor nears rows that were not read.
    fn is_near_edge(&self) -> bool {
        let Some(Shown { answer, .. }) = &self.shown else { return false };
        let (at, end) = (self.chosen.cursor.cursor(), answer.first + answer.window.len());
        let is_above = answer.first > 0 && at < answer.first + EDGE_ROWS;
        is_above || (end < answer.rows.len() && at + EDGE_ROWS >= end)
    }

    /// Shows a finished reading, unless the view changed since.
    fn take_answer(&mut self, app: &App) {
        let Some((key, result)) = self.lane.take() else { return };
        let answer = match result {
            Ok(answer) => answer,
            Err(error) => {
                // The files may have changed: browse anew, once at once.
                self.reload();
                if self.failures > 0 {
                    self.pause = Some(Instant::now() + RETRY_PAUSE);
                }
                if self.failures == 1 {
                    app.state.log(Note::view_failed(GAMES_FILE, &error));
                }
                self.failures = self.failures.saturating_add(1);
                return;
            }
        };
        self.failures = 0;
        if key.view != self.view() {
            return;
        }
        if answer.is_unindexed && key.table == self.table && !app.homebrew.is_running() {
            app.homebrew.library().want_index();
        }
        let is_same_view = self.shown.as_ref().is_some_and(|shown| shown.key.view == key.view);
        self.shown = Some(Shown { key, answer });
        if !is_same_view {
            self.chosen.cursor = RowCursor::default();
        } else if let Some(at) = self.selected.and_then(|id| self.place(id)) {
            self.chosen.cursor.follow(at, self.total(), STORE_LIST_ROWS);
        }
        self.select();
    }

    /// Where the window holds game `id`.
    pub fn place(&self, id: u64) -> Option<usize> {
        let Shown { answer, .. } = self.shown.as_ref()?;
        answer.window.iter().position(|line| line.row.id() == id).map(|at| answer.first + at)
    }

    /// Keeps the cursor in the list and notes its game.
    pub fn select(&mut self) {
        self.chosen.cursor.fit(self.total(), STORE_LIST_ROWS);
        self.selected = self.line(self.chosen.cursor.cursor()).map(|line| line.row.id());
    }

    /// The row in place `at`; none until it is read.
    pub fn line(&self, at: usize) -> Option<&Line> {
        let Shown { answer, .. } = self.shown.as_ref()?;
        answer.window.get(at.checked_sub(answer.first)?)
    }

    fn rows(&self) -> Option<&Rows> {
        self.shown.as_ref().map(|shown| &shown.answer.rows)
    }

    /// Rows in the list, read or not.
    pub fn total(&self) -> usize {
        self.rows().map_or_default(Rows::len)
    }

    /// Rows each filter shows; none while unread or unindexed.
    pub fn counts(&self) -> Option<Counts> {
        let answered = self.shown.as_ref().filter(|shown| !shown.answer.is_unindexed);
        answered.map(|shown| shown.answer.rows.counts())
    }

    pub fn has_table(&self) -> bool {
        self.rows().is_some_and(Rows::has_table)
    }

    /// The order the rows on screen follow.
    pub fn shown_sort(&self) -> Sort {
        self.shown.as_ref().map_or_else(|| self.sort(), |shown| shown.key.view.sort)
    }

    /// Whether a type or a genre leaves rows out.
    pub fn is_narrowed(&self) -> bool {
        self.kind.is_some() || self.genre.is_some()
    }

    /// Whether what the list holds is unknown yet.
    pub fn is_unread(&self, app: &App) -> bool {
        let is_settled = matches!(app.homebrew.check_state(Check::Games), CheckState::Failed(_) | CheckState::Running);
        match &self.shown {
            None => !self.has_failed(),
            Some(Shown { key, answer }) if answer.rows.is_empty() => {
                key.view != self.view() || (answer.is_unindexed && !is_settled)
            }
            Some(_) => false,
        }
    }

    /// Whether a reading failed, and failed again at once.
    pub fn has_failed(&self) -> bool {
        self.failures > 1
    }

    pub fn is_later_full(&self) -> bool {
        self.rows().is_some_and(|rows| rows.counts().of(Filter::PlayLater) >= ENTRIES_MAX)
    }

    /// Puts game `id` on Play later, or takes it off.
    pub fn mark(&self, app: &App, id: u64, is_wanted: bool) {
        let Some((_, installed)) = self.installed.as_ref().filter(|_| self.marking.is_free()) else { return };
        let source = Source::of(app, installed.clone());
        if !self.marking.start(app, move || source.mark(id, is_wanted)) {
            app.refusals.because(Toast::NotChanged, Failure::NoThread);
        }
    }

    /// Says why a finished change failed; a done one shows.
    fn take_marked(&self, app: &App) {
        if let Some(Err(fault)) = self.marking.take() {
            app.refusals.toast(Toast::NotChanged, &[&language::cause(&fault)]);
        }
    }

    /// The bytes it holds beside its own size.
    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        let text = |line: &Line| {
            let made_of = line.row.game().map_or(0, |game| game.publisher.capacity() + game.product.capacity());
            line.row.name().len() + made_of
        };
        let rows = self.shown.as_ref().map_or_default(|Shown { answer, .. }| {
            let window: usize = answer.window.iter().map(text).sum();
            answer.rows.bytes() + answer.window.capacity() * size_of::<Line>() + window
        });
        rows + self.installed.as_ref().map_or_default(|(_, ids)| ids.bytes())
    }
}
