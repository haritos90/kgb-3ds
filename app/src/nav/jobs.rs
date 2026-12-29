//! The jobs in one list, the selected one open.

mod in_all;
mod motion;
pub mod options;
mod rows;
pub mod speed;
#[cfg(test)]
mod tests;

use std::hash::Hasher;
use std::sync::Arc;
use std::time::Instant;

use server::state::Transfer;
use server::state::sections::{Line, Mark, Row, Section, Sections};
use server::time::{self, Formats};
use ui::Label;
use ui::model::controls::home;
use ui::model::{JobDetail, JobLine, JobList, JobMotion};
use ui::pace::Stamp;
use ui::screens::{JOB_HEADING_HEIGHT, JOB_ROW_HEIGHT, JOBS_WINDOW, clock, jobs_in_room, jobs_in_view};

use super::lane::Lane;
use super::{Ask, Effect, Frame, Keys};
use crate::app::App;
use crate::language;
use in_all::InAll;
use motion::{Motion, Snapshot};
pub(super) use rows::doing;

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
    in_all: InAll,
    /// The Options' cursor, while they are open.
    options: Option<usize>,
    /// Loads a Forget prompt off-thread before the snapshot fills.
    forget_lane: Lane<Option<Ask>>,
    /// Smooth transitions for the Active drawer and Done rows.
    motion: Motion,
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
            in_all: InAll::default(),
            options: None,
            forget_lane: Lane::default(),
            motion: Motion::new(),
        }
    }

    /// Entering the tab: the list's start, nothing chosen.
    pub fn enter(&mut self) {
        (self.mark, self.at, self.is_chosen, self.options) = (None, None, false, None);
        (self.offset, self.is_dragged) = (0, false);
        self.motion.reset();
    }

    /// Resets activity motion on relight, keeping cursor and scroll.
    pub fn reset_motion(&mut self) {
        self.motion.reset();
    }

    /// Next animation step or hold deadline; none when idle.
    pub fn until(&self) -> Option<Instant> {
        (!self.has_options()).then(|| self.motion.until()).flatten()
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
        if is_free && self.options.is_none() {
            if self.sections.transfers().next().is_some() {
                // Under the first section's heading.
                (self.mark, self.is_chosen) = (self.sections.mark(1), false);
            } else if !self.is_chosen {
                self.mark = None;
            }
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
        let acts = keys.scroll.is_some()
            || keys.up_down != 0
            || keys.side != 0
            || keys.row.is_some()
            || keys.is_pressed(home::OPTIONS.key);
        if acts {
            self.motion.commit();
        } else {
            self.motion.commit_hold();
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
        self.open = self.row().map(|row| Box::new(rows::detail(row, named, clock)));
        let jobs: Vec<&Arc<Transfer>> = self.sections.transfers().filter(|job| !job.is_cancelled()).collect();
        self.in_all.update(&jobs);
        let live_upper_height = self.live_upper_height();
        let selected_done = match &self.mark {
            Some(Mark::Finished { number, .. }) => Some(*number),
            _ => None,
        };
        let shift = self.motion.prepare(&Snapshot {
            sections: &self.sections,
            live_upper_height,
            open: self.open.as_deref(),
            selected_at: self.at,
            selected_done,
            has_options: self.has_options(),
            offset: self.offset,
            is_dragged: self.is_dragged,
            animate: frame.settings.has_tab_animation,
            now: frame.now,
            clock,
        });
        if shift != 0 {
            self.offset = (self.offset + shift).max(0);
        }
        self.show_selected();
        self.forget_lane.take().flatten()
    }

    /// Pixels taken by live Active and Queued sections together.
    fn live_upper_height(&self) -> i32 {
        let open = self.open.as_ref().map(|open| open.height());
        let height = |at: usize| match open.filter(|_| self.at == Some(at)) {
            Some(height) => height,
            None if self.sections.place(at).is_some() => JOB_ROW_HEIGHT,
            None => JOB_HEADING_HEIGHT,
        };
        (0..self.sections.upper_lines()).map(height).sum()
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

    /// Visible lower-band lines (Done) and their pixel heights.
    fn lower_plan(&self) -> (Vec<Option<usize>>, Vec<i32>) {
        let suppressed = self.motion.suppressed_done();
        let done_count = self.sections.count(Section::Done);
        let visible_done = done_count.saturating_sub(usize::from(suppressed.is_some()));
        if visible_done == 0 {
            return (Vec::new(), Vec::new());
        }
        let upper = self.sections.upper_lines();
        let open = self.open.as_ref().map(|open| open.height());
        let mut indices = Vec::with_capacity(visible_done + 1);
        let mut heights = Vec::with_capacity(visible_done + 1);
        indices.push(None);
        heights.push(JOB_HEADING_HEIGHT);
        for at in (upper + 1)..self.sections.length() {
            if suppressed.is_some() && self.sections.done_number(at) == suppressed {
                continue;
            }
            let h = open.filter(|_| self.at == Some(at)).unwrap_or(JOB_ROW_HEIGHT);
            indices.push(Some(at));
            heights.push(h);
        }
        (indices, heights)
    }

    /// Whether the selected job's name is in view.
    fn is_in_sight(&self) -> bool {
        let heights = self.heights();
        let top = heights.iter().take(self.at.unwrap_or(0)).sum::<i32>() - self.offset;
        (0..=JOBS_WINDOW.rows as i32 - JOB_ROW_HEIGHT).contains(&top)
    }

    /// Scrolls no further than the selected job's place asks.
    fn show_selected(&mut self) {
        let live_upper = self.live_upper_height();
        if self.motion.is_band_still(live_upper) {
            let heights = self.heights();
            if let Some(at) = self.at.filter(|_| !self.is_dragged) {
                let is_first = self.sections.place(at).is_some_and(|place| place.index == 0);
                // A section's first row brings its heading along.
                let top: i32 = heights[..at - usize::from(is_first)].iter().sum();
                let bottom: i32 = heights[..=at].iter().sum();
                self.offset = self.offset.max(bottom - JOBS_WINDOW.rows as i32).min(top);
            }
            self.offset = JOBS_WINDOW.clamp(self.offset, heights.iter().sum::<i32>() as usize);
            return;
        }
        let upper_shown = self.motion.upper_shown();
        let (lower_indices, lower_heights) = self.lower_plan();
        let total = upper_shown + lower_heights.iter().sum::<i32>();
        if let Some(at) = self.at.filter(|_| !self.is_dragged) {
            if at < self.sections.upper_lines() {
                let heights = self.heights();
                let is_first = self.sections.place(at).is_some_and(|place| place.index == 0);
                let top: i32 = heights[..at - usize::from(is_first)].iter().sum();
                let bottom: i32 = heights[..=at].iter().sum();
                self.offset = self.offset.max(bottom - JOBS_WINDOW.rows as i32).min(top);
            } else if let Some(pos) = lower_indices.iter().position(|slot| *slot == Some(at)) {
                let is_first = pos == 1;
                let before: i32 = lower_heights[..pos - usize::from(is_first)].iter().sum();
                let through: i32 = lower_heights[..=pos].iter().sum();
                let (top, bottom) = (upper_shown + before, upper_shown + through);
                self.offset = self.offset.max(bottom - JOBS_WINDOW.rows as i32).min(top);
            }
        }
        self.offset = JOBS_WINDOW.clamp(self.offset, total as usize);
    }

    fn line(&self, at: usize) -> Option<JobLine> {
        if let Some(open) = self.open.as_ref().filter(|_| self.at == Some(at)) {
            return Some(JobLine::Open(open.clone()));
        }
        Some(match self.sections.line(at)? {
            Line::Heading { section, count } => JobLine::Section { name: rows::section_name(section), count },
            Line::Row(row) => {
                let mut job = rows::row(row, self.sections.mark(at).as_ref().map(id)?);
                if let Some(number) = self.sections.done_number(at) {
                    job.slide_x = self.motion.slide_x(number);
                }
                JobLine::Job(job)
            }
        })
    }

    /// The part of the list in view.
    pub fn list(&self) -> JobList {
        let live_upper = self.live_upper_height();
        if self.motion.is_band_still(live_upper) {
            let heights = self.heights();
            let (range, shift) = jobs_in_view(&heights, self.offset);
            let mut lines = Vec::new();
            for at in range {
                if let Some(line) = self.line(at) {
                    lines.push(line);
                }
            }
            return JobList {
                empty: language::string(Label::EmptyNoActivity),
                lines,
                shift,
                offset: self.offset,
                height: heights.iter().sum(),
                motion: JobMotion::default(),
            };
        }
        self.animated_list()
    }

    /// Builds a two-band list while drawer or Done motion runs.
    fn animated_list(&self) -> JobList {
        let (mut upper_vec, upper_full, is_exiting) = if let Some(held) = self.motion.held() {
            let head = JobLine::Section { name: rows::section_name(held.section), count: 1 };
            let full = JOB_HEADING_HEIGHT + held.line.height();
            (vec![head, held.line.clone()], full, false)
        } else if let Some(exiting) = self.motion.exiting() {
            (exiting.lines.to_vec(), exiting.full_height, true)
        } else if self.sections.upper_lines() > 0 {
            let vec: Vec<JobLine> = (0..self.sections.upper_lines()).filter_map(|at| self.line(at)).collect();
            let full: i32 = vec.iter().map(JobLine::height).sum();
            (vec, full, false)
        } else {
            (Vec::new(), 0, false)
        };
        let upper_shown = self.motion.upper_shown();
        let upper_slides_from_top = self.motion.upper_slides_from_top();
        if self.offset > 0 && self.offset >= upper_shown {
            upper_vec.clear();
        }
        let upper_lines = upper_vec.len();
        let (lower_indices, lower_heights) = self.lower_plan();
        let lower_total: i32 = lower_heights.iter().sum();
        let done_push = self.motion.done_push();
        let view = JOBS_WINDOW.rows as i32;
        let upper_on_screen = (upper_shown - self.offset).clamp(0, view);
        let lower_offset = (self.offset - upper_shown).max(0);
        let lower_room = (view - upper_on_screen - done_push).max(0);
        let (range, shift) = jobs_in_room(&lower_heights, lower_offset, lower_room);
        let visible_done = lower_indices.len().saturating_sub(1);
        let mut lines = upper_vec;
        for slot in &lower_indices[range] {
            match slot {
                None => lines.push(JobLine::Section { name: rows::section_name(Section::Done), count: visible_done }),
                Some(at) => {
                    if let Some(line) = self.line(*at) {
                        lines.push(line);
                    }
                }
            }
        }
        JobList {
            empty: language::string(Label::EmptyNoActivity),
            lines,
            shift,
            offset: self.offset,
            height: upper_shown + lower_total,
            motion: JobMotion { upper_lines, upper_shown, upper_full, done_push, upper_slides_from_top, is_exiting },
        }
    }

    /// Whether a job runs or waits.
    pub fn is_busy(&self) -> bool {
        self.sections.transfers().next().is_some()
    }

    /// Such as "1:13 left in all".
    pub fn summary(&self) -> String {
        if !self.is_busy() {
            return language::string(Label::JobsNone);
        }
        let left = self.in_all.seconds().map_or_else(|| language::UNKNOWN.to_string(), clock);
        language::fill(Label::JobsLeft, &[&left])
    }
}
