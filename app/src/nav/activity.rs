//! The Activity tab: jobs in sections, the selected one below.

mod options;
mod rows;

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

use server::state::sections::{Line, Mark, Row, Sections};
use server::state::{Kind as JobKind, Transfer};
use server::time::{self, Formats};
use ui::Label;
use ui::model::controls::activity;
use ui::model::{Action, Bottom, JobDetail, JobLine, JobList, JobPanel, List, Top};
use ui::screens::JOB_LIST_ROWS;

use super::lane::Lane;
use super::when_done::Plan;
use super::{Ask, Control, Effect, Frame, Keys, RowCursor};
use crate::app::App;
use crate::language;
use crate::period::HISTORY_SAMPLES;
use crate::view::Rates;

/// All traffic so far, and when it was read.
struct Sample {
    bytes: u64,
    at: Instant,
}

/// Files per second of the running scan, oldest first.
#[derive(Default)]
struct ScanRate {
    id: Option<u32>,
    /// Files done at the last sample.
    done: u64,
    at: Option<Instant>,
    history: VecDeque<u32>,
}

impl ScanRate {
    fn sample(&mut self, scan: &Transfer) {
        let (done, now) = (scan.done(), Instant::now());
        if self.id != Some(scan.id()) {
            *self = ScanRate { id: Some(scan.id()), done: 0, at: Some(scan.started()), history: VecDeque::new() };
        }
        let seconds = self.at.map_or(1.0, |at| now.duration_since(at).as_secs_f64()).max(0.001);
        let rate = (done.saturating_sub(self.done) as f64 / seconds) as u32;
        (self.done, self.at) = (done, Some(now));
        push_sample(&mut self.history, rate);
    }

    /// The samples of `transfer`, when it is the scan sampled.
    fn of(&self, transfer: &Transfer) -> Vec<u32> {
        if self.id == Some(transfer.id()) { self.history.iter().copied().collect() } else { Vec::new() }
    }
}

/// Keeps the last minute of one-a-second samples.
fn push_sample(history: &mut VecDeque<u32>, rate: u32) {
    history.push_back(rate);
    while history.len() > HISTORY_SAMPLES {
        history.pop_front();
    }
}

pub struct State {
    /// Among lines; headings count, the cursor skips them.
    job: RowCursor,
    /// The job under the cursor, followed between sections.
    mark: Option<Mark>,
    /// Bytes per second over the last minute.
    history: VecDeque<u32>,
    sampled: Sample,
    scan: ScanRate,
    /// Running, queued and finished jobs as last read.
    sections: Sections,
    /// The Options' cursor, while they are open.
    options: Option<usize>,
    /// Loads a Forget prompt off-thread before the snapshot fills.
    forget_lane: Lane<Option<Ask>>,
}

impl State {
    pub fn new() -> State {
        State {
            job: RowCursor::default(),
            mark: None,
            history: VecDeque::new(),
            sampled: Sample { bytes: 0, at: Instant::now() },
            scan: ScanRate::default(),
            sections: Sections::default(),
            options: None,
            forget_lane: Lane::default(),
        }
    }

    /// Once a second: the speed of traffic and a scan.
    pub fn sample(&mut self, app: &App) {
        let total = app.state.received_bytes() + app.state.sent_bytes();
        let seconds = self.sampled.at.elapsed().as_secs_f64().max(0.001);
        let rate = (total.saturating_sub(self.sampled.bytes) as f64 / seconds) as u32;
        self.sampled = Sample { bytes: total, at: Instant::now() };
        push_sample(&mut self.history, rate);
        app.state.with_transfers(|list| {
            list.iter().find(|transfer| transfer.job().kind.is_scan()).map(|scan| self.scan.sample(scan))
        });
    }

    /// Entering the tab: the cursor starts on the first row.
    pub fn enter(&mut self) {
        (self.job, self.mark, self.options) = (RowCursor::default(), None, None);
    }

    /// Moves the job cursor to `at`, showing its section's heading.
    fn jump(&mut self, at: usize) {
        let is_headed = self.sections.place(at).is_some_and(|place| place.index == 0);
        self.job.jump_headed(at, self.sections.length(), JOB_LIST_ROWS, is_headed);
    }

    /// Reads the lists; the cursor follows its job.
    fn read(&mut self, app: &App) {
        self.sections.read(&app.state);
        // Options never pass on to another row.
        if !self.mark.as_ref().is_some_and(|mark| self.sections.holds(mark)) {
            self.options = None;
        }
        let at = self.sections.follow(&mut self.mark, self.job.cursor());
        self.jump(at);
    }

    /// The row under the cursor; none while nothing is listed.
    fn row(&self) -> Option<Row<'_>> {
        self.sections.row_at(self.job.cursor())
    }

    /// The running or queued job under the cursor.
    fn selected(&self) -> Option<&Arc<Transfer>> {
        match self.row()? {
            Row::Transfer(transfer) => Some(transfer),
            Row::Finished(_) | Row::Unfinished(_) => None,
        }
    }

    pub fn input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        let had_options = self.has_options();
        self.read(frame.app);
        if let Some(cursor) = self.options {
            return self.options_input(frame, keys, cursor);
        }
        if had_options {
            return Effect::None;
        }
        if keys.up_down != 0 {
            let at = self.sections.step(self.job.cursor(), keys.up_down);
            self.jump(at);
            self.mark = self.sections.mark(self.job.cursor());
        }
        if keys.side != 0 {
            self.job.page(keys.side, self.sections.length(), JOB_LIST_ROWS);
            let at = self.sections.settle(self.job.cursor());
            self.jump(at);
            self.mark = self.sections.mark(self.job.cursor());
        }
        if keys.is_pressed(activity::OPTIONS.key) && self.offers(frame.app).has_any() {
            self.open_options(frame.app);
        }
        Effect::None
    }

    /// Whether the Options take the keys.
    pub fn has_options(&self) -> bool {
        self.options.is_some()
    }

    /// The open Options' keys, else the When done control.
    pub fn controls(&self, plan: &Plan, is_busy: bool) -> Vec<Control> {
        if self.options.is_some() { options::CONTROLS.to_vec() } else { plan.controls(is_busy) }
    }

    /// Reads the lists and keeps the cursor on screen.
    pub fn prepare(&mut self, frame: &Frame) -> Option<Ask> {
        self.read(frame.app);
        // Options with nothing left to do close.
        if !self.offers(frame.app).has_any() {
            self.options = None;
        }
        self.forget_lane.take().flatten()
    }

    /// Such as "3.5 MB/s in all", while bytes move.
    fn summary(&self, rates: &Rates) -> String {
        let moves_bytes = |transfer: &&Arc<Transfer>| {
            transfer.job().kind != JobKind::Queued && !transfer.is_queued() && !transfer.counts_items()
        };
        let mut moving = self.sections.transfers().filter(moves_bytes).peekable();
        if moving.peek().is_none() {
            return String::new();
        }
        let rate: f64 = moving.map(|transfer| rates.get(transfer.id())).sum();
        language::fill(Label::ActivityTotalRate, &[&language::size(rate as u64)])
    }

    fn line(&self, at: usize, clock: (Formats, u64)) -> Option<JobLine> {
        Some(match self.sections.line(at)? {
            Line::Heading { section, count } => JobLine::Section { name: rows::section_name(section), count },
            Line::Row(Row::Transfer(transfer)) => JobLine::Job(rows::job_row(transfer)),
            Line::Row(Row::Finished(finished)) => JobLine::Job(rows::finished_row(finished, clock)),
            Line::Row(Row::Unfinished(kept)) => JobLine::Job(rows::unfinished_row(kept)),
        })
    }

    pub fn top(&self, frame: &Frame, plan: &Plan) -> Top {
        let clock = (Formats { date: frame.settings.date, time: frame.settings.time }, time::now());
        let window = self.job.list(self.sections.length(), JOB_LIST_ROWS, |at| at);
        let rows = window.rows.iter().filter_map(|at| self.line(*at, clock)).collect();
        Top::Jobs(JobList {
            summary: self.summary(frame.rates),
            when_done: plan.note(frame.app.restart_waits()),
            empty: language::string(Label::EmptyNoActivity),
            rows: List { rows, cursor: window.cursor, first: window.first, total: window.total },
        })
    }

    /// The speed samples a transfer's graph shows.
    fn history_of(&self, transfer: &Transfer) -> Vec<u32> {
        match transfer.job().kind {
            kind if kind.is_scan() => self.scan.of(transfer),
            _ if transfer.counts_items() => Vec::new(),
            _ => self.history.iter().copied().collect(),
        }
    }

    fn detail(&self, rates: &Rates) -> Option<JobDetail> {
        Some(match self.row()? {
            Row::Transfer(transfer) => rows::transfer_detail(transfer, rates, self.history_of(transfer)),
            Row::Finished(finished) => rows::finished_detail(finished),
            Row::Unfinished(kept) => rows::unfinished_detail(kept),
        })
    }

    pub fn bottom(&self, frame: &Frame, plan: &Plan) -> Bottom {
        if let Some(cursor) = self.options {
            return self.options_bottom(frame.app, cursor);
        }
        let position = self.sections.place(self.job.cursor()).map_or_default(|place| {
            language::fill(
                Label::PositionOf,
                &[&language::count(place.index as u64 + 1), &language::count(place.count as u64)],
            )
        });
        let actions = vec![Action {
            binding: activity::OPTIONS,
            is_primary: false,
            is_enabled: self.offers(frame.app).has_any(),
        }];
        let when_done = plan.control(self.sections.transfers().next().is_some(), frame.app.restart_waits());
        let (item, picker) = (self.detail(frame.rates).map(Box::new), plan.picker());
        Bottom::JobPanel(JobPanel { item, position, actions, when_done, picker })
    }
}
