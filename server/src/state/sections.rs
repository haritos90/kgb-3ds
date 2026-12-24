//! The one list of jobs: running, queued, then finished.

use std::sync::Arc;
use std::time::Duration;

use super::{Finished, Job, Kind, Phase, Snapshot, State, Subject, Transfer, Unfinished};

/// A part of the list, in the order shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// Running, or stopping after a cancel.
    Active,
    /// Waiting for the install slot or a long job.
    Queued,
    /// Unfinished downloads, then ended work, newest first.
    Done,
}

impl Section {
    pub const ALL: [Section; 3] = [Section::Active, Section::Queued, Section::Done];
}

/// One row: work listed now, or work that ended.
#[derive(Clone, Copy)]
pub enum Row<'a> {
    Transfer(&'a Arc<Transfer>),
    Finished(&'a Finished),
    Unfinished(&'a Unfinished),
}

/// A line: a section's heading, or one of its rows.
#[derive(Clone, Copy)]
pub enum Line<'a> {
    Heading { section: Section, count: usize },
    Row(Row<'a>),
}

/// A row's place in its section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub section: Section,
    /// From zero.
    pub index: usize,
    /// Rows the section holds.
    pub count: usize,
}

/// The work a cursor rests on, followed between sections.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    /// A transfer, and the work it does.
    Transfer { id: u32, job: Job },
    /// A finished row, by its work and running time.
    Finished { job: Job, took: Duration },
    /// An unfinished download, by its part's name.
    Unfinished { id: String },
}

/// What a finished row did, as its transfer's job.
fn finished_job(finished: &Finished) -> Job {
    match finished {
        Finished::Install(install) => Job::new(Kind::Install, Subject::Name(install.name.clone())),
        Finished::Job(ended) => ended.job.clone(),
    }
}

fn took(finished: &Finished) -> Duration {
    match finished {
        Finished::Install(install) => install.took,
        Finished::Job(ended) => ended.took,
    }
}

/// Whether `later` carries on `job`: the same, or its install.
fn is_same_work(job: &Job, later: &Job) -> bool {
    job == later || job.package().is_some_and(|name| later.package() == Some(name))
}

/// Whether finished row `finished` did `job`, or carries it on.
fn is_finished_work(finished: &Finished, job: &Job, is_exact: bool) -> bool {
    match finished {
        Finished::Install(install) => job.package() == Some(install.name.as_str()),
        Finished::Job(ended) if is_exact => ended.job == *job,
        Finished::Job(ended) => is_same_work(job, &ended.job),
    }
}

/// Where a marked job is; exact when the same row.
struct Found {
    at: usize,
    is_exact: bool,
}

impl Found {
    fn exact(at: usize) -> Found {
        Found { at, is_exact: true }
    }

    fn moved(at: usize) -> Found {
        Found { at, is_exact: false }
    }
}

/// Transfers and finished work, split into sections.
#[derive(Default)]
pub struct Sections {
    active: Vec<Arc<Transfer>>,
    queued: Vec<Arc<Transfer>>,
    /// Kept downloads, listed before `done`.
    unfinished: Vec<Unfinished>,
    /// Newest first.
    done: Vec<Finished>,
    /// The finished list's stamp when `done` was read.
    stamp: Option<u32>,
}

impl Sections {
    /// Reads the transfers, and the finished list once changed.
    pub fn read(&mut self, state: &State) {
        let (queued, active) = state.transfers().into_iter().partition(|transfer| transfer.phase() == Phase::Waiting);
        (self.active, self.queued) = (active, queued);
        self.unfinished = state.unfinished();
        if let Some(Snapshot { stamp, mut items, .. }) = state.finished_since(self.stamp) {
            items.reverse();
            (self.done, self.stamp) = (items, Some(stamp));
        }
    }

    /// Rows that `section` holds.
    pub fn count(&self, section: Section) -> usize {
        match section {
            Section::Active => self.active.len(),
            Section::Queued => self.queued.len(),
            Section::Done => self.unfinished.len() + self.done.len(),
        }
    }

    /// Sections with rows, and the line of each heading.
    fn headings(&self) -> impl Iterator<Item = (Section, usize, usize)> + '_ {
        let shown = Section::ALL.into_iter().map(|section| (section, self.count(section))).filter(|(_, n)| *n > 0);
        shown.scan(0, |start, (section, count)| Some((section, count, std::mem::replace(start, *start + count + 1))))
    }

    /// Rows, and a heading per section that has rows.
    pub fn length(&self) -> usize {
        self.headings().last().map_or(0, |(_, count, start)| start + count + 1)
    }

    pub fn is_empty(&self) -> bool {
        self.length() == 0
    }

    /// Where line `at` lies; none for a heading or beyond.
    pub fn place(&self, at: usize) -> Option<Place> {
        let (section, count, start) = self.headings().take_while(|(_, _, start)| *start <= at).last()?;
        let index = at.checked_sub(start + 1).filter(|index| *index < count)?;
        Some(Place { section, index, count })
    }

    fn row(&self, section: Section, index: usize) -> Option<Row<'_>> {
        match section {
            Section::Active => self.active.get(index).map(Row::Transfer),
            Section::Queued => self.queued.get(index).map(Row::Transfer),
            Section::Done => match index.checked_sub(self.unfinished.len()) {
                Some(at) => self.done.get(at).map(Row::Finished),
                None => self.unfinished.get(index).map(Row::Unfinished),
            },
        }
    }

    pub fn line(&self, at: usize) -> Option<Line<'_>> {
        if let Some(place) = self.place(at) {
            return self.row(place.section, place.index).map(Line::Row);
        }
        let (section, count, _) = self.headings().find(|(_, _, start)| *start == at)?;
        Some(Line::Heading { section, count })
    }

    /// The row on line `at`; none on a heading.
    pub fn row_at(&self, at: usize) -> Option<Row<'_>> {
        self.place(at).and_then(|place| self.row(place.section, place.index))
    }

    /// The line of row `index` in `section`.
    fn line_of(&self, section: Section, index: usize) -> Option<usize> {
        self.headings().find(|(shown, _, _)| *shown == section).map(|(_, _, start)| start + 1 + index)
    }

    fn is_row(&self, at: usize) -> bool {
        self.place(at).is_some()
    }

    /// The nearest row at or below `at`, else above.
    pub fn settle(&self, at: usize) -> usize {
        let length = self.length();
        let at = at.min(length.saturating_sub(1));
        (at..length).find(|i| self.is_row(*i)).or_else(|| (0..at).rev().find(|i| self.is_row(*i))).unwrap_or(at)
    }

    /// `by` rows on from `at`, wrapping, past headings.
    pub fn step(&self, at: usize, by: i32) -> usize {
        let length = self.length();
        let mut at = self.settle(at);
        for _ in 0..by.unsigned_abs() {
            let next = |step: usize| if by > 0 { (at + step) % length } else { (at + length - step) % length };
            at = (1..=length).map(next).find(|i| self.is_row(*i)).unwrap_or(at);
        }
        at
    }

    /// Transfers in the order shown: running, then queued.
    pub fn transfers(&self) -> impl Iterator<Item = &Arc<Transfer>> {
        self.active.iter().chain(&self.queued)
    }

    /// What line `at` holds, to find it once moved.
    pub fn mark(&self, at: usize) -> Option<Mark> {
        Some(match self.row_at(at)? {
            Row::Transfer(transfer) => Mark::Transfer { id: transfer.id(), job: transfer.job().clone() },
            Row::Finished(finished) => Mark::Finished { job: finished_job(finished), took: took(finished) },
            Row::Unfinished(kept) => Mark::Unfinished { id: kept.id.clone() },
        })
    }

    /// The line of the transfer `pick` chooses.
    fn transfer_line(&self, pick: impl Fn(&Transfer) -> bool) -> Option<usize> {
        let at =
            |section, list: &[Arc<Transfer>]| list.iter().position(|transfer| pick(transfer)).map(|i| (section, i));
        let (section, i) = at(Section::Active, &self.active).or_else(|| at(Section::Queued, &self.queued))?;
        self.line_of(section, i)
    }

    /// The line of the newest finished row `pick` chooses.
    fn finished_line(&self, pick: impl Fn(&Finished) -> bool) -> Option<usize> {
        let at = self.done.iter().position(pick)?;
        self.line_of(Section::Done, self.unfinished.len() + at)
    }

    /// The marked job's row, whichever section holds it.
    fn find(&self, mark: &Mark) -> Option<Found> {
        let carried = |job| self.finished_line(|finished| is_finished_work(finished, job, false)).map(Found::moved);
        match mark {
            Mark::Transfer { id, job } => self
                .transfer_line(|transfer| transfer.id() == *id)
                .map(Found::exact)
                .or_else(|| {
                    self.transfer_line(|transfer| transfer.id() > *id && is_same_work(job, transfer.job()))
                        .map(Found::moved)
                })
                .or_else(|| carried(job)),
            Mark::Finished { job, took: ran } => self
                .finished_line(|finished| took(finished) == *ran && is_finished_work(finished, job, true))
                .map(Found::exact)
                .or_else(|| carried(job)),
            Mark::Unfinished { id } => {
                let at = self.unfinished.iter().position(|kept| kept.id == *id)?;
                self.line_of(Section::Done, at).map(Found::exact)
            }
        }
    }

    /// Whether the marked row is listed, perhaps as ended.
    pub fn holds(&self, mark: &Mark) -> bool {
        let is_carried = matches!(mark, Mark::Transfer { .. });
        self.find(mark).is_some_and(|found| found.is_exact || is_carried)
    }

    /// The marked job's line now; the mark moves with it.
    pub fn follow(&self, mark: &mut Option<Mark>, at: usize) -> usize {
        let found = mark.as_ref().and_then(|marked| self.find(marked));
        let at = self.settle(found.as_ref().map_or(at, |found| found.at));
        // A job listed nowhere keeps its mark until keys move.
        if found.is_some_and(|found| !found.is_exact) || mark.is_none() {
            *mark = self.mark(at);
        }
        at
    }
}

#[cfg(test)]
mod tests;
