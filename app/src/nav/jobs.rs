//! The jobs in one list, the selected one open.

pub mod options;
mod rows;
pub mod speed;
#[cfg(test)]
mod tests;

use std::hash::Hasher;
use std::sync::Arc;

use server::state::sections::{Line, Mark, Row, Sections};
use server::state::{Phase, Transfer};
use server::time::{self, Formats};
use ui::Label;
use ui::model::controls::home;
use ui::model::{JobDetail, JobLine, JobList};
use ui::pace::Stamp;
use ui::screens::{JOB_HEADING_HEIGHT, JOB_ROW_HEIGHT, JOBS_WINDOW, clock, jobs_in_view};

use super::lane::Lane;
use super::{Ask, Effect, Frame, Keys};
use crate::app::App;
use crate::language;
use crate::view::Rates;

/// Rows that Left and Right move by.
const PAGE: i32 = 6;
/// Keeps a job's id apart from places in a list.
const ID_BIT: usize = 1 << 31;

/// Tells a job from every other, however the list moves.
fn id(mark: &Mark) -> usize {
    Stamp::default().with_hashed(mark).finish() as usize | ID_BIT
}

pub struct State {
    /// Running, queued and finished jobs as last read.
    sections: Sections,
    /// The selected job, followed between sections.
    mark: Option<Mark>,
    /// Its line, headings counted, while it is listed.
    at: Option<usize>,
    /// The player selected it: a starting job leaves it so.
    is_chosen: bool,
    /// Pixels scrolled.
    offset: i32,
    /// A finger scrolled: the selected job may be off screen.
    is_dragged: bool,
    /// The selected job, opened, as last read.
    open: Option<Box<JobDetail>>,
    /// The Options' cursor, while they are open.
    options: Option<usize>,
    /// Loads a Forget prompt off-thread before the snapshot fills.
    forget_lane: Lane<Option<Ask>>,
}

impl State {
    pub fn new() -> State {
        State {
            sections: Sections::default(),
            mark: None,
            at: None,
            is_chosen: false,
            offset: 0,
            is_dragged: false,
            open: None,
            options: None,
            forget_lane: Lane::default(),
        }
    }

    /// Entering the tab: the list's start, nothing chosen.
    pub fn enter(&mut self) {
        (self.mark, self.at, self.is_chosen, self.options) = (None, None, false, None);
        (self.offset, self.is_dragged) = (0, false);
    }

    /// The marked transfer's number; other rows have none.
    fn transfer_id(&self) -> Option<u32> {
        if let Some(Mark::Transfer { id, .. }) = &self.mark { Some(*id) } else { None }
    }

    /// Reads the lists; the selection follows its job.
    fn read(&mut self, app: &App) {
        self.sections.read(&app.state);
        let selected = self.transfer_id();
        let is_free = !self.is_chosen || self.at.is_none();
        // Options never pass on to another row.
        if is_free && self.options.is_none() && self.sections.transfers().next().is_some() {
            // Under the first section's heading.
            (self.mark, self.is_chosen) = (self.sections.mark(1), false);
        }
        let is_listed = self.mark.as_ref().is_some_and(|mark| self.sections.holds(mark));
        self.at = is_listed.then(|| self.sections.follow(&mut self.mark, 0));
        let is_another = selected.zip(self.transfer_id()).is_some_and(|(was, now)| was != now);
        if self.at.is_none() || is_another {
            self.options = None;
        }
    }

    /// The selected job; none while none is.
    fn row(&self) -> Option<Row<'_>> {
        self.sections.row_at(self.at?)
    }

    /// The selected job, while it runs or waits.
    fn selected(&self) -> Option<&Arc<Transfer>> {
        match self.row()? {
            Row::Transfer(transfer) => Some(transfer),
            Row::Finished(_) | Row::Unfinished(_) => None,
        }
    }

    /// The player selects line `at`, which comes into view.
    fn select(&mut self, at: usize) {
        self.mark = self.sections.mark(at);
        self.at = self.mark.is_some().then_some(at);
        (self.is_chosen, self.is_dragged) = (true, false);
    }

    /// With none selected, Down takes the first, Up the last.
    fn step(&mut self, by: i32) {
        let edge = if by > 0 { 0 } else { self.sections.length() };
        self.select(self.at.map_or_else(|| self.sections.settle(edge), |at| self.sections.step(at, by)));
    }

    /// Pages stop at the ends.
    fn page(&mut self, by: i32) {
        let Some(at) = self.at else { return self.step(by) };
        self.select(self.sections.settle(at.saturating_add_signed((by * PAGE) as isize)));
    }

    /// The line of the job a tap names, while listed.
    fn line_of(&self, tapped: usize) -> Option<usize> {
        (0..self.sections.length()).find(|at| self.sections.mark(*at).is_some_and(|mark| id(&mark) == tapped))
    }

    pub fn input(&mut self, frame: &Frame, keys: &Keys, is_guarded: bool) -> Effect {
        let had_options = self.has_options();
        self.read(frame.app);
        if let Some(cursor) = self.options {
            return self.options_input(frame, keys, cursor, is_guarded);
        }
        if had_options {
            return Effect::None;
        }
        if let Some(offset) = keys.scroll {
            (self.offset, self.is_dragged) = (offset, true);
        }
        if keys.up_down != 0 {
            self.step(keys.up_down);
        }
        if keys.side != 0 {
            self.page(keys.side);
        }
        let tapped = keys.row.and_then(|row| self.line_of(row));
        // A tap on the open row acts as its key.
        let opens = keys.is_pressed(home::OPTIONS.key) || (tapped.is_some() && tapped == self.at);
        if let Some(at) = tapped {
            self.select(at);
        }
        if opens && self.can_open(frame.app) {
            // A job dragged out of sight comes back first.
            if self.is_dragged && !self.is_in_sight() {
                self.is_dragged = false;
            } else {
                self.open_options(frame.app);
            }
        }
        Effect::None
    }

    /// Whether the Options take the keys.
    pub fn has_options(&self) -> bool {
        self.options.is_some()
    }

    /// Whether something can be done with the selected job.
    pub fn can_open(&self, app: &App) -> bool {
        self.at.is_some() && self.offers(app).has_any()
    }

    /// Reads the lists and brings the selected job into view.
    pub fn prepare(&mut self, frame: &Frame) -> Option<Ask> {
        self.read(frame.app);
        // Options with nothing left to do close.
        if !self.can_open(frame.app) {
            self.options = None;
        }
        let clock = (Formats { date: frame.settings.date, time: frame.settings.time }, time::now());
        let named = self.mark.as_ref().map_or_default(id);
        self.open = self.row().map(|row| Box::new(rows::detail(row, named, frame.rates, clock)));
        self.show_selected();
        self.forget_lane.take().flatten()
    }

    /// The pixels each line takes.
    fn heights(&self) -> Vec<i32> {
        let open = self.open.as_ref().map(|open| open.height());
        let height = |at: usize| match open.filter(|_| self.at == Some(at)) {
            Some(height) => height,
            None if self.sections.place(at).is_some() => JOB_ROW_HEIGHT,
            None => JOB_HEADING_HEIGHT,
        };
        (0..self.sections.length()).map(height).collect()
    }

    /// Whether the selected job's name is in view.
    fn is_in_sight(&self) -> bool {
        let heights = self.heights();
        let top = heights.iter().take(self.at.unwrap_or(0)).sum::<i32>() - self.offset;
        (0..=JOBS_WINDOW.rows as i32 - JOB_ROW_HEIGHT).contains(&top)
    }

    /// Scrolls no further than the selected job's place asks.
    fn show_selected(&mut self) {
        let heights = self.heights();
        if let Some(at) = self.at.filter(|_| !self.is_dragged) {
            let is_first = self.sections.place(at).is_some_and(|place| place.index == 0);
            // A section's first row brings its heading along.
            let top: i32 = heights[..at - usize::from(is_first)].iter().sum();
            let bottom: i32 = heights[..=at].iter().sum();
            self.offset = self.offset.max(bottom - JOBS_WINDOW.rows as i32).min(top);
        }
        self.offset = JOBS_WINDOW.clamp(self.offset, heights.iter().sum::<i32>() as usize);
    }

    fn line(&self, at: usize) -> Option<JobLine> {
        if let Some(open) = self.open.as_ref().filter(|_| self.at == Some(at)) {
            return Some(JobLine::Open(open.clone()));
        }
        Some(match self.sections.line(at)? {
            Line::Heading { section, count } => JobLine::Section { name: rows::section_name(section), count },
            Line::Row(row) => JobLine::Job(rows::row(row, self.sections.mark(at).as_ref().map(id)?)),
        })
    }

    /// The part of the list in view.
    pub fn list(&self) -> JobList {
        let heights = self.heights();
        let (range, shift) = jobs_in_view(&heights, self.offset);
        JobList {
            empty: language::string(Label::EmptyNoActivity),
            lines: range.filter_map(|at| self.line(at)).collect(),
            shift,
            offset: self.offset,
            height: heights.iter().sum(),
        }
    }

    /// Whether a job runs or waits.
    pub fn is_busy(&self) -> bool {
        self.sections.transfers().next().is_some()
    }

    /// Seconds until every job is done, once they are known.
    fn seconds_left(&self, rates: &Rates) -> Option<u64> {
        let jobs: Vec<&Arc<Transfer>> = self.sections.transfers().filter(|job| !job.is_cancelled()).collect();
        if let [only] = jobs.as_slice() {
            return only.time_left().seconds;
        }
        if jobs.iter().any(|job| !job.counts_bytes() || job.total() == 0) {
            return None;
        }
        let left: u64 = jobs.iter().map(|job| job.total().saturating_sub(job.done())).sum();
        let running = jobs.iter().filter(|job| job.phase() == Phase::Running);
        let rate = running.map(|job| rates.get(job.id())).sum::<f64>();
        (rate >= 1.0).then(|| (left as f64 / rate).ceil() as u64)
    }

    /// Such as "1:13 left in all".
    pub fn summary(&self, rates: &Rates) -> String {
        if !self.is_busy() {
            return language::string(Label::JobsNone);
        }
        let left = self.seconds_left(rates).map_or_else(|| language::UNKNOWN.to_string(), clock);
        language::fill(Label::JobsLeft, &[&left])
    }
}
