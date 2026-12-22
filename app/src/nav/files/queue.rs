//! Card work waiting behind a long job, started in order.

use std::sync::Arc;

use server::archive;
use server::cci;
use server::failure::Failure;
use server::files::{self as jobs, Job};
use server::paths;
use server::platform::Fs;
use server::state::{self, Reach};
use server::storage::{OnClash, Pace, Unpack, is_on_nand};

use super::work::{self, Chosen, Converted, Package};
use super::{State, kinds};
use crate::app::App;

/// Card work; it starts now or after the long job.
pub enum Work {
    Delete { fs: Arc<dyn Fs>, paths: Vec<String>, pace: Pace, reach: Reach, is_kept_only: bool },
    Paste { fs: Arc<dyn Fs>, job: Job, sources: Vec<String>, target: String, on_clash: OnClash, reach: Reach },
    Extract { fs: Arc<dyn Fs>, archive: String, how: Unpack, reach: Reach },
    Convert { path: String, to: Converted },
}

impl Work {
    /// Whether it reads or changes NAND.
    fn is_in_nand(&self) -> bool {
        match self {
            Work::Delete { paths, .. } => paths.iter().any(|path| is_on_nand(path)),
            Work::Paste { sources, target, .. } => is_on_nand(target) || sources.iter().any(|path| is_on_nand(path)),
            Work::Extract { archive: path, .. } | Work::Convert { path, .. } => is_on_nand(path),
        }
    }

    /// Its Activity row while it waits.
    fn job(&self) -> state::Job {
        match self {
            Work::Delete { paths, .. } => jobs::job(Job::Delete, paths),
            Work::Paste { job, sources, .. } => jobs::job(*job, sources),
            Work::Extract { archive, .. } => archive::job(archive),
            Work::Convert { path, .. } => cci::job(paths::name(path)),
        }
    }

    fn reach(&self) -> Reach {
        match self {
            Work::Delete { reach, .. } | Work::Paste { reach, .. } | Work::Extract { reach, .. } => *reach,
            Work::Convert { .. } => Reach::Anywhere,
        }
    }
}

/// What waits behind the long job.
pub enum Queued {
    Work(Work),
    Install(Package),
}

/// What waits, and the NAND access it needs.
pub struct Held {
    pub queued: Queued,
    /// Its turn when confirmed; none for the card alone.
    nand: Option<u32>,
}

impl Held {
    fn new(queued: Queued, turn: u32) -> Held {
        let is_in_nand = match &queued {
            Queued::Work(work) => work.is_in_nand(),
            Queued::Install(package) => is_on_nand(&package.path),
        };
        Held { queued, nand: is_in_nand.then_some(turn) }
    }
}

impl State {
    /// Starts `work`, or lists it behind the long job.
    pub(super) fn submit(&mut self, app: &App, work: Work) {
        if !self.queue.is_holding(&app.state) {
            return self.begin_work(app, work, false);
        }
        let job = work.job();
        let title = match &work {
            Work::Delete { paths, pace: Pace::Foreground, .. } => Some(kinds::name_or_count(paths)),
            _ => None,
        };
        let (reach, turn) = (work.reach(), app.state.nand_turn());
        let row = self.queue.push(&app.state, job, reach, Held::new(Queued::Work(work), turn));
        if let Some(title) = title {
            self.watch(row, title);
        }
    }

    /// Installs one press's packages; false when no thread is free.
    pub(super) fn submit_installs(
        &mut self,
        app: &App,
        paths: &[String],
        deletes_source: bool,
        is_from_page: bool,
    ) -> bool {
        let is_holding = self.queue.is_holding(&app.state);
        // Another package may lie there after the wait.
        let read = if is_holding && !is_from_page { Chosen::before(app, paths) } else { Some(Vec::new()) };
        let Some(read) = read else { return false };
        let now = || if is_from_page { Chosen::ByPage } else { Chosen::Now };
        let chosen = read.into_iter().chain(std::iter::repeat_with(now));
        let listed = |(path, chosen): (&String, Chosen)| {
            let package = Package { path: path.clone(), deletes_source, chosen };
            (app.state.queue(package.job(), Reach::Anywhere), package)
        };
        let line = paths.iter().zip(chosen).map(listed);
        if is_holding {
            let turn = app.state.nand_turn();
            line.for_each(|(row, package)| self.queue.add(row, Held::new(Queued::Install(package), turn)));
            return true;
        }
        let Err(refused) = work::install(app, line.collect()) else { return true };
        refused.into_iter().for_each(|(row, _)| row.hand_over());
        work::refuse_start(app, paths);
        false
    }

    /// Starts what waited, once the long job has ended.
    pub fn pump(&mut self, app: &App) {
        let turn = app.state.nand_turn();
        // Off and on again counts as off.
        self.queue.drop_where(&app.state, Failure::NandOff, |held| held.nand.is_some_and(|nand| nand != turn));
        while let Some((row, held)) = self.queue.next(&app.state, |_| true) {
            let first = match held.queued {
                Queued::Install(first) => first,
                Queued::Work(work) => {
                    // The work's own row follows its waiting one.
                    row.hand_over();
                    self.begin_work(app, work, true);
                    continue;
                }
            };
            let mut line = vec![(row, first)];
            let is_install = |next: &Held| matches!(next.queued, Queued::Install(_));
            while let Some((row, Held { queued: Queued::Install(next), .. })) = self.queue.next(&app.state, is_install)
            {
                line.push((row, next));
            }
            if let Err(line) = work::install(app, line) {
                // They wait on for a free thread.
                let held = |package| Held::new(Queued::Install(package), turn);
                line.into_iter().rev().for_each(|(row, package)| self.queue.put_back(row, held(package)));
                return;
            }
        }
    }

    /// A delete that waited on screen goes on there.
    fn begin_work(&mut self, app: &App, work: Work, has_waited: bool) {
        match work {
            Work::Delete { fs, paths, pace, reach, is_kept_only } => {
                let title = kinds::name_or_count(&paths);
                let follows = pace == Pace::Foreground && (!has_waited || self.is_watching_started(app));
                if let Some(transfer) = work::delete(app, fs, paths, pace, reach, is_kept_only).filter(|_| follows) {
                    self.watch(transfer, title);
                }
            }
            Work::Paste { fs, job, sources, target, on_clash, reach } => {
                work::paste(app, fs, job, sources, target, on_clash, reach);
            }
            Work::Extract { fs, archive, how, reach } => work::extract(app, fs, archive, how, reach),
            Work::Convert { path, to } => work::convert(app, path, to),
        }
    }
}

#[cfg(test)]
mod tests;
