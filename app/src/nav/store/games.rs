//! The Games section: a window of rows around the cursor.

use std::sync::Arc;
use std::time::Instant;

use server::catalog::{Genre, Listed as ListedKind};
use server::config::{Check, RegionFirst};
use server::games::play_later::ENTRIES_MAX;
use server::games::{GameType, Overtaken, TitleIds, play_later};
use server::state::Note;
use server::storage::GAMES_FILE;
use server::store::games::{IS_ONE_PER_GAME, Rows, View};
use server::store::{self, CheckState, Counts, Filter, Section, Sort};
use ui::screens::STORE_LIST_ROWS;

use super::Chosen;
use super::answered::{IndexLoad, Key, Shown, leads_to};
use super::known::state_of;
use super::marks::Marks;
use super::reading::{Answer, Line, Source, Unread};
use crate::app::App;
use crate::nav::RowCursor;
use crate::nav::lane::Lane;
use crate::period::RETRY_PAUSE;

/// Rows read at a time, the cursor among them.
const WINDOW_ROWS: usize = 24;
/// The next window is asked for this near an end.
const EDGE_ROWS: usize = 4;

pub struct Games {
    pub chosen: Chosen,
    /// None shows every type.
    pub kind: Option<GameType>,
    /// True when the DS & DSi platform scopes KGG5.
    pub dsi_only: bool,
    /// None shows every genre.
    pub genre: Option<Genre>,
    pub is_one_per_game: bool,
    region_first: RegionFirst,
    pub(super) sort: Sort,
    /// Play later keeps an order of its own.
    pub(super) later_sort: Sort,
    /// The installed titles, and the turn they were listed at.
    installed: Option<(u32, Arc<TitleIds>)>,
    table: u32,
    lane: Lane<(Key, Result<Answer, Unread>)>,
    /// The view that the lane reads, and its end.
    asked: Option<(View, Overtaken)>,
    /// Holds and loads the index while search keys open.
    pub(super) index: IndexLoad,
    marks: Marks,
    shown: Option<Shown>,
    /// The game under the cursor, once read.
    selected: Option<u64>,
    /// The game sought by a cross-tab jump from Titles.
    seeking: Option<u64>,
    /// The row to go back to once its view reads.
    back: Option<(View, RowCursor)>,
    /// The view that cannot be read, and its tries.
    failed: Option<(View, u8)>,
    /// The file last logged as unreadable, until one reads.
    told: Option<&'static str>,
    /// The earliest the next reading starts.
    pause: Option<Instant>,
}

impl Default for Games {
    fn default() -> Games {
        Games {
            chosen: Chosen::default(),
            kind: None,
            dsi_only: false,
            genre: None,
            is_one_per_game: IS_ONE_PER_GAME,
            region_first: RegionFirst::default(),
            sort: Sort::first(Section::Games, Filter::All),
            later_sort: Sort::first(Section::Games, Filter::PlayLater),
            installed: None,
            table: 0,
            lane: Lane::default(),
            asked: None,
            index: IndexLoad::default(),
            marks: Marks::default(),
            shown: None,
            selected: None,
            seeking: None,
            back: None,
            failed: None,
            told: None,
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
        let kind = if self.dsi_only { Some(GameType::Kind(ListedKind::DsiWare)) } else { self.kind };
        View {
            filter: self.chosen.filter,
            kind,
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
        self.index.reset();
    }

    /// Whether the search keys are open on Games.
    pub fn is_searching(&self) -> bool {
        self.index.is_open()
    }

    /// Notes that the search keys opened on Games.
    pub fn open_search(&mut self) {
        self.index.open();
    }

    /// Drops the in-memory index and stops any running load.
    pub fn close_search(&mut self) {
        self.index.close();
    }

    /// When a failed reading is tried again.
    pub fn until(&self) -> Option<Instant> {
        [self.pause, self.index.until()].into_iter().flatten().min()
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

    /// The installed titles; none while none is listed.
    fn listed(&self) -> Option<Arc<TitleIds>> {
        self.installed.as_ref().map(|(_, ids)| ids.clone())
    }

    /// Whether the installed titles were listed once.
    pub fn has_installed(&mut self, app: &App) -> bool {
        self.follow_installed(app);
        self.installed.is_some()
    }

    /// Whether the rows cannot tell what is installed.
    pub fn is_unmarked(&self) -> bool {
        self.shown.as_ref().is_some_and(|shown| shown.key.installed.is_none())
    }

    /// Takes what was read; starts the reading wanted next.
    pub fn follow(&mut self, app: &App, region_first: RegionFirst) {
        self.lead_with(region_first);
        self.follow_installed(app);
        self.follow_marks(app);
        let view = self.view();
        if self.failed.take_if(|(failed, _)| *failed != view).is_some() {
            self.pause = None;
        }
        self.take_answer(app, &view);
        self.index.take();
        if let Some((asked, overtaken)) = &self.asked
            && *asked != view
        {
            overtaken.raise();
        }
        if self.shown.as_mut().is_some_and(|shown| shown.hold_against(&self.chosen.search)) {
            self.select();
        }
        if self.pause.is_none_or(|until| Instant::now() >= until) {
            self.pause = None;
            let installed = self.listed();
            // A busy list is asked for again.
            if installed.is_some() || !app.plat.has_titles() {
                self.start_search(app, view, installed);
            }
        }
        self.index.start(app, self.table);
    }

    fn start_search(&mut self, app: &App, view: View, installed: Option<Arc<TitleIds>>) {
        let key = Key { view, installed: installed.clone(), later: play_later::turn(), table: self.table };
        let shown = self.shown.as_ref().filter(|shown| shown.key == key);
        let is_settled = shown.is_some_and(Shown::is_whole);
        if (is_settled && !self.is_near_edge() && self.seeking.is_none()) || !self.lane.is_free() {
            return;
        }
        // Rows without Play later's marks are asked for anew.
        let known = shown.filter(|shown| shown.answer.unlisted.is_none()).map(|shown| shown.answer.rows.clone());
        let is_same_view = self.shown.as_ref().is_some_and(|shown| shown.key.view == key.view && shown.is_whole());
        let back = self.back.as_ref().filter(|(view, _)| *view == key.view).map(|(_, cursor)| *cursor);
        let at = if is_same_view { self.chosen.cursor } else { back.unwrap_or_default() }.cursor();
        let overtaken = Overtaken::default();
        let asked_view = key.view.clone();
        let source = Source::of(app, installed).until(overtaken.clone());
        let older = self.shown.as_ref().map(|shown| shown.answer.rows.clone());
        let seek = self.seeking;
        let job = move || {
            let answer = source.read(&key.view, (known, older.as_ref()), at, WINDOW_ROWS, seek);
            (key, answer)
        };
        if self.lane.start(app, job) {
            self.asked = Some((asked_view, overtaken));
        } else {
            self.pause = Some(Instant::now() + RETRY_PAUSE);
        }
    }

    /// Whether the cursor nears rows that were not read.
    fn is_near_edge(&self) -> bool {
        let Some(answer) = self.shown.as_ref().map(|shown| &shown.answer) else { return false };
        let (at, end) = (self.chosen.cursor.cursor(), answer.first + answer.window.len());
        let is_above = answer.first > 0 && at < answer.first + EDGE_ROWS;
        is_above || (end < answer.rows.len() && at + EDGE_ROWS >= end)
    }

    /// Logs a file that cannot be read, once.
    fn tell(&mut self, app: &App, unread: Option<&Unread>) {
        let file = unread.map(|unread| unread.file);
        if let Some(Unread { file, error }) = unread.filter(|_| self.told != file) {
            app.state.log(Note::view_failed(file, error));
        }
        self.told = file;
    }

    /// Shows a finished reading, unless it was overtaken.
    fn take_answer(&mut self, app: &App, view: &View) {
        let Some((key, result)) = self.lane.take() else { return };
        let is_overtaken = self.asked.take().is_some_and(|(_, overtaken)| overtaken.is_raised());
        if is_overtaken || !leads_to(&key.view, view) || self.is_nearer(&key.view, view) {
            return;
        }
        let is_asked = key.view == *view;
        let answer = match result {
            Ok(answer) => answer,
            Err(_) if !is_asked => return,
            Err(unread) => {
                // The files may have changed: browse anew, once at once.
                if unread.file == GAMES_FILE {
                    self.reload();
                }
                let tries = self.failed.take().map_or(1, |(_, tries)| tries.saturating_add(1));
                self.failed = Some((key.view, tries));
                if self.has_failed() {
                    self.seeking = None;
                    self.pause = Some(Instant::now() + RETRY_PAUSE);
                    self.tell(app, Some(&unread));
                }
                return;
            }
        };
        self.failed = None;
        self.tell(app, answer.unlisted.as_ref());
        if answer.is_unindexed && key.table == self.table && !app.homebrew.is_running() {
            app.homebrew.library().want_index();
        }
        let sought = if is_asked && self.seeking.is_some() {
            if let Some(at) = answer.found {
                self.seeking = None;
                Some(at)
            } else {
                if !self.widen_for_seek() {
                    self.seeking = None;
                }
                None
            }
        } else {
            None
        };
        let is_same_view = self.shown.as_ref().is_some_and(|shown| shown.key.view == key.view && shown.is_whole());
        let back = self.back.take_if(|_| is_asked).filter(|(view, _)| *view == key.view).map(|(_, cursor)| cursor);
        self.shown = Some(Shown::new(key, answer));
        self.show_marks();
        if let Some(at) = sought {
            self.chosen.cursor.jump(at, self.total(), STORE_LIST_ROWS);
        } else if !is_same_view {
            self.chosen.cursor = back.unwrap_or_default();
        } else if let Some(at) = self.selected.and_then(|id| self.place(id)) {
            self.chosen.cursor.follow(at, self.total(), STORE_LIST_ROWS);
        }
        self.select();
    }

    /// Jumps to `id` once read, widening filters if it hides.
    pub fn show(&mut self, id: u64) {
        self.chosen.search.clear();
        if matches!(self.chosen.filter, Filter::NotInstalled | Filter::PlayLater) {
            self.chosen.filter = Filter::All;
        }
        if self.shown.as_ref().is_some_and(|shown| shown.key.view == self.view())
            && let Some(at) = self.place(id)
        {
            self.chosen.cursor.jump(at, self.total(), STORE_LIST_ROWS);
            self.select();
            self.seeking = None;
        } else {
            self.seeking = Some(id);
        }
    }

    pub fn is_seeking(&self, id: u64) -> bool {
        self.seeking == Some(id)
    }

    pub fn clear_seek(&mut self) {
        self.seeking = None;
    }

    fn widen_for_seek(&mut self) -> bool {
        let was_narrowed =
            self.chosen.filter != Filter::All || self.kind.is_some() || self.genre.is_some() || self.is_one_per_game;
        if was_narrowed {
            (self.chosen.filter, self.kind, self.genre, self.is_one_per_game) = (Filter::All, None, None, false);
        }
        was_narrowed
    }

    /// Whether the rows shown lie nearer `view` than `other`.
    fn is_nearer(&self, other: &View, view: &View) -> bool {
        let shown = self.shown.as_ref().map(|shown| &shown.key.view);
        shown.is_some_and(|shown| leads_to(shown, view) && shown.text.len() > other.text.len())
    }

    /// Starts at the top, as for another text.
    pub fn go_to_top(&mut self) {
        self.chosen.cursor = RowCursor::default();
    }

    /// Goes back to `cursor`, once its rows are read.
    pub fn go_back(&mut self, cursor: RowCursor) {
        let view = self.view();
        match &mut self.shown {
            Some(shown) if shown.key.view != view => self.back = Some((view, cursor)),
            Some(shown) => {
                shown.restore();
                self.chosen.cursor = cursor;
                self.select();
            }
            None => {}
        }
    }

    /// Where the rows read hold game `id`.
    pub fn place(&self, id: u64) -> Option<usize> {
        self.told()?.place(id)
    }

    /// Keeps the cursor in the list and notes its game.
    pub fn select(&mut self) {
        self.chosen.cursor.fit(self.total(), STORE_LIST_ROWS);
        self.selected = self.line(self.chosen.cursor.cursor()).map(|line| line.row.id());
    }

    /// The row in place `at`; none until it is read.
    pub fn line(&self, at: usize) -> Option<&Line> {
        self.told()?.line(at)
    }

    /// The rows on screen; none that failed or cannot tell.
    fn told(&self) -> Option<&Shown> {
        let cannot_tell = self.is_unmarked() && self.chosen.filter.tells_installed();
        self.shown.as_ref().filter(|_| !self.has_failed() && !cannot_tell)
    }

    fn answer(&self) -> Option<&Answer> {
        self.told().map(|shown| &shown.answer)
    }

    fn rows(&self) -> Option<&Rows> {
        self.answer().map(|answer| &answer.rows)
    }

    /// Rows in the list, read or not.
    pub fn total(&self) -> usize {
        self.told().map_or_default(Shown::total)
    }

    /// Whether the rows are all that the text typed finds.
    pub fn is_whole(&self) -> bool {
        self.told().is_some_and(Shown::is_whole)
    }

    /// Rows each filter shows; none while unread or unindexed.
    pub fn counts(&self) -> Option<Counts> {
        let told = self.told().filter(|shown| shown.is_whole() && !shown.answer.is_unindexed);
        told.map(|shown| shown.answer.rows.counts())
    }

    /// Whether the rows cannot tell what is on Play later.
    pub fn is_unlisted(&self) -> bool {
        self.answer().is_some_and(|answer| answer.unlisted.is_some())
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
        (!self.dsi_only && self.kind.is_some()) || self.genre.is_some()
    }

    /// Whether what the list holds is unknown yet.
    pub fn is_unread(&self, app: &App) -> bool {
        let is_settled = matches!(state_of(app, Check::Games), CheckState::Failed | CheckState::Checking);
        match &self.shown {
            None => true,
            Some(shown) if shown.total() == 0 => {
                shown.key.view != self.view() || (shown.answer.is_unindexed && !is_settled)
            }
            Some(_) => false,
        }
    }

    /// Whether the view's reading failed, then failed again.
    pub fn has_failed(&self) -> bool {
        self.failed.as_ref().is_some_and(|(_, tries)| *tries > 1)
    }

    pub fn is_later_full(&self) -> bool {
        self.rows().is_some_and(|rows| rows.counts().of(Filter::PlayLater) >= ENTRIES_MAX)
    }

    /// Puts game `id` on Play later, or takes it off.
    pub fn mark(&mut self, app: &App, id: u64, is_wanted: bool) {
        self.marks.push(id, is_wanted);
        self.follow_marks(app);
    }

    /// Writes the next change, and shows those still under way.
    pub fn follow_marks(&mut self, app: &App) {
        let installed = self.listed();
        self.marks.follow(app, installed);
        self.show_marks();
    }

    fn show_marks(&mut self) {
        let Some(Shown { key, answer, .. }) = &mut self.shown else { return };
        self.marks.forget_read(key.later);
        for line in &mut answer.window {
            line.wanted = self.marks.wanted(line.row.id());
        }
    }

    /// Writes the changes that closing cut off.
    pub fn keep_marks(&mut self, app: &App) {
        let installed = self.listed();
        self.marks.keep(app, installed);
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
