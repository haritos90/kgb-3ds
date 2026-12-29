//! The one list of jobs: running, queued, then finished.

use std::sync::Arc;

use super::{Finished, Job, Kind, Listed, Phase, Snapshot, State, Subject, Transfer, Unfinished};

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
    /// A finished row, by its number, and its work.
    Finished { number: u32, job: Job },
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

/// Whether `later` carries on `job`: the same, or its install.
fn is_same_work(job: &Job, later: &Job) -> bool {
    job == later || job.package().is_some_and(|name| later.package() == Some(name))
}

/// Whether finished row `finished` did `job`, or carries it on.
fn is_finished_work(finished: &Finished, job: &Job) -> bool {
    match finished {
        Finished::Install(install) => job.package() == Some(install.name.as_str()),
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
    done: Vec<Listed>,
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
                Some(at) => self.done.get(at).map(|listed| Row::Finished(&listed.row)),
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

    /// The number of the finished row on line `at`.
    fn number_at(&self, at: usize) -> Option<u32> {
        let place = self.place(at).filter(|place| place.section == Section::Done)?;
        let index = place.index.checked_sub(self.unfinished.len())?;
        self.done.get(index).map(|listed| listed.number)
    }

    /// Lines taken by active and queued sections, headings counted.
    pub fn upper_lines(&self) -> usize {
        let part = |count: usize| if count > 0 { count + 1 } else { 0 };
        part(self.active.len()) + part(self.queued.len())
    }

    /// Kept downloads currently listed ahead of finished rows.
    pub fn unfinished_count(&self) -> usize {
        self.unfinished.len()
    }

    /// Number of the newest finished row, if any.
    pub fn done_top_number(&self) -> Option<u32> {
        self.done.first().map(|listed| listed.number)
    }

    /// Number of the finished row on line `at`.
    pub fn done_number(&self, at: usize) -> Option<u32> {
        self.number_at(at)
    }

    /// Finished row numbers newer than `since`, newest first.
    pub fn done_numbers_above(&self, since: u32) -> impl Iterator<Item = u32> + '_ {
        self.done.iter().take_while(move |listed| listed.number > since).map(|listed| listed.number)
    }

    /// Finished row with `number`, if still listed.
    pub fn finished_by_number(&self, number: u32) -> Option<&Finished> {
        self.done.iter().find(|listed| listed.number == number).map(|listed| &listed.row)
    }

    /// Newest finished row above `since` matching `job`.
    pub fn finished_since(&self, since: u32, job: &Job) -> Option<(u32, usize, &Finished)> {
        let at = self
            .done
            .iter()
            .take_while(|listed| listed.number > since)
            .position(|listed| is_finished_work(&listed.row, job))?;
        let line = self.line_of(Section::Done, self.unfinished.len() + at)?;
        let listed = &self.done[at];
        Some((listed.number, line, &listed.row))
    }

    /// What line `at` holds, to find it once moved.
    pub fn mark(&self, at: usize) -> Option<Mark> {
        Some(match self.row_at(at)? {
            Row::Transfer(transfer) => Mark::Transfer { id: transfer.id(), job: transfer.job().clone() },
            Row::Finished(finished) => Mark::Finished { number: self.number_at(at)?, job: finished_job(finished) },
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
    fn finished_line(&self, pick: impl Fn(&Listed) -> bool) -> Option<usize> {
        let at = self.done.iter().position(pick)?;
        self.line_of(Section::Done, self.unfinished.len() + at)
    }

    /// The marked job's row, whichever section holds it.
    fn find(&self, mark: &Mark) -> Option<Found> {
        let carried = |job| self.finished_line(|listed| is_finished_work(&listed.row, job)).map(Found::moved);
        match mark {
            Mark::Transfer { id, job } => self
                .transfer_line(|transfer| transfer.id() == *id)
                .map(Found::exact)
                .or_else(|| {
                    self.transfer_line(|transfer| transfer.id() > *id && is_same_work(job, transfer.job()))
                        .map(Found::moved)
                })
                .or_else(|| carried(job)),
            Mark::Finished { number, job } => {
                self.finished_line(|listed| listed.number == *number).map(Found::exact).or_else(|| carried(job))
            }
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
