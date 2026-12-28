//! The Games section: a window of rows around the cursor.

use std::io;
use std::sync::Arc;
use std::time::Instant;

use server::catalog::{Genre, Listed};
use server::config::{Check, RegionFirst};
use server::games::play_later::ENTRIES_MAX;
use server::games::{Overtaken, TitleIds, play_later};
use server::state::Note;
use server::store::games::{IS_ONE_PER_GAME, Rows, View};
use server::store::shelf::IndexHold;
use server::store::{self, CheckState, Counts, Filter, Section, Sort};
use ui::screens::STORE_LIST_ROWS;

use super::Chosen;
use super::answered::{Key, Shown, leads_to};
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
    pub kind: Option<Listed>,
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
    /// Whether the search keys are open on Games.
    is_searching: bool,
    /// Keeps the index in memory while keys stay open.
    index_hold: Option<IndexHold>,
    /// Reads the index into memory while keys open.
    load: Lane<io::Result<bool>>,
    /// Ends an unfinished index load once keys close.
    load_stop: Option<Overtaken>,
    /// The table generation last tried for loading.
    load_tried: Option<u32>,
    marks: Marks,
    shown: Option<Shown>,
    /// The game under the cursor, once read.
    selected: Option<u64>,
    /// The row to go back to once its view reads.
    back: Option<(View, RowCursor)>,
    /// The view that cannot be read, and its tries.
    failed: Option<(View, u8)>,
    /// The file last logged as unreadable, until one reads.
    told: Option<&'static str>,
    /// The earliest the next reading starts.
    pause: Option<Instant>,
    /// Test cap on loading the index into memory.
    #[cfg(test)]
    pub(super) index_limit: Option<usize>,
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
            asked: None,
            is_searching: false,
            index_hold: None,
            load: Lane::default(),
            load_stop: None,
            load_tried: None,
            marks: Marks::default(),
            shown: None,
            selected: None,
            back: None,
            failed: None,
            told: None,
            pause: None,
            #[cfg(test)]
            index_limit: None,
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
        self.index_hold = None;
        if let Some(stop) = self.load_stop.take() {
            stop.raise();
        }
    }

    /// Notes that the search keys opened on Games.
    pub fn open_search(&mut self) {
        self.is_searching = true;
        self.load_tried = None;
    }

    /// Drops the in-memory index and stops any running load.
    pub fn close_search(&mut self) {
        self.is_searching = false;
        self.index_hold = None;
        self.load_tried = None;
        if let Some(stop) = self.load_stop.take() {
            stop.raise();
        }
        drop(self.load.take());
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
        self.take_index();
        if let Some((asked, overtaken)) = &self.asked
            && *asked != view
        {
            overtaken.raise();
        }
        if self.shown.as_mut().is_some_and(|shown| shown.hold_against(&self.chosen.search)) {
            self.select();
        }
        if self.pause.is_some_and(|until| Instant::now() < until) {
            return;
        }
        self.pause = None;
        let installed = self.listed();
        // A busy list is asked for again.
        if installed.is_none() && app.plat.has_titles() {
            return;
        }
        let key = Key { view, installed: installed.clone(), later: play_later::turn(), table: self.table };
        let shown = self.shown.as_ref().filter(|shown| shown.key == key);
        if (shown.is_none() || self.is_near_edge()) && self.lane.is_free() {
            // Rows without Play later's marks are asked for anew.
            let known = shown.filter(|shown| shown.answer.unlisted.is_none()).map(|shown| shown.answer.rows.clone());
            let is_same_view = self.shown.as_ref().is_some_and(|shown| shown.key.view == key.view);
            let back = self.back.as_ref().filter(|(view, _)| *view == key.view).map(|(_, cursor)| *cursor);
            let at = if is_same_view { self.chosen.cursor } else { back.unwrap_or_default() }.cursor();
            let overtaken = Overtaken::default();
            let asked_view = key.view.clone();
            let source = Source::of(app, installed).until(overtaken.clone());
            let older = self.shown.as_ref().map(|shown| shown.answer.rows.clone());
            let job = move || {
                let answer = source.read(&key.view, (known, older.as_ref()), at, WINDOW_ROWS);
                (key, answer)
            };
            if self.lane.start(app, job) {
                self.asked = Some((asked_view, overtaken));
            } else {
                self.pause = Some(Instant::now() + RETRY_PAUSE);
            }
        }
        if self.pause.is_none() {
            self.start_index(app);
        }
    }

    fn take_index(&mut self) {
        if let Some(result) = self.load.take() {
            self.load_stop = None;
            // Refused memory or errors fall back to card search.
            drop(result);
        }
    }

    fn start_index(&mut self, app: &App) {
        if !self.is_searching || self.load_tried == Some(self.table) || !self.load.is_free() {
            return;
        }
        let shelf = app.state.shelf();
        let turn = self.index_hold.get_or_insert_with(|| shelf.hold_index()).turn();
        let stop = Overtaken::default();
        let source = Source::of(app, None).until(stop.clone());
        #[cfg(test)]
        let limit = self.index_limit;
        let job = move || {
            #[cfg(test)]
            if let Some(limit) = limit {
                return source.load_index_within(turn, limit);
            }
            source.load_index(turn)
        };
        if self.load.start(app, job) {
            self.load_tried = Some(self.table);
            self.load_stop = Some(stop);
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
                self.reload();
                let tries = self.failed.take().map_or(1, |(_, tries)| tries.saturating_add(1));
                self.failed = Some((key.view, tries));
                if self.has_failed() {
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
        let is_same_view = self.shown.as_ref().is_some_and(|shown| shown.key.view == key.view);
        let back = self.back.take_if(|_| is_asked).filter(|(view, _)| *view == key.view).map(|(_, cursor)| cursor);
        self.shown = Some(Shown::new(key, answer));
        self.show_marks();
        if !is_same_view {
            self.chosen.cursor = back.unwrap_or_default();
        } else if let Some(at) = self.selected.and_then(|id| self.place(id)) {
            self.chosen.cursor.follow(at, self.total(), STORE_LIST_ROWS);
        }
        self.select();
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
        match &self.shown {
            Some(shown) if shown.key.view != view => self.back = Some((view, cursor)),
            Some(_) => self.chosen.cursor = cursor,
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
        self.kind.is_some() || self.genre.is_some()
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
