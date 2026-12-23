//! Card work waiting behind a long job, started in order.

use std::sync::Arc;

use server::archive;
use server::cci;
use server::files::{self as jobs, Job};
use server::paths;
use server::platform::Fs;
use server::state::{self, Kind, Reach, Subject};
use server::storage::{OnClash, Pace, Unpack};

use super::work::{self, Chosen, Converted, Package};
use super::{State, kinds};
use crate::app::App;

/// Card work; it starts now or after the long job.
pub enum Work {
    Delete { fs: Arc<dyn Fs>, paths: Vec<String>, pace: Pace, reach: Reach, is_kept_only: bool },
    Paste { fs: Arc<dyn Fs>, job: Job, sources: Vec<String>, target: String, on_clash: OnClash, reach: Reach },
    Extract { fs: Arc<dyn Fs>, archive: String, how: Unpack, reach: Reach },
    Install(Package),
    Convert { path: String, to: Converted },
}

impl Work {
    /// Its Activity row while it waits.
    fn job(&self) -> state::Job {
        match self {
            Work::Delete { paths, .. } => jobs::job(Job::Delete, paths),
            Work::Paste { job, sources, .. } => jobs::job(*job, sources),
            Work::Extract { archive, .. } => archive::job(archive),
            Work::Install(Package { path, .. }) => {
                state::Job::new(Kind::Install, Subject::Name(paths::name(path).into()))
            }
            Work::Convert { path, .. } => cci::job(paths::name(path)),
        }
    }

    fn reach(&self) -> Reach {
        match self {
            Work::Delete { reach, .. } | Work::Paste { reach, .. } | Work::Extract { reach, .. } => *reach,
            Work::Install(_) | Work::Convert { .. } => Reach::Anywhere,
        }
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
        let row = self.queue.push(&app.state, job, work.reach(), work);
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
        let package = |(path, chosen): (&String, Chosen)| Package { path: path.clone(), deletes_source, chosen };
        let packages: Vec<Package> = paths.iter().zip(chosen).map(package).collect();
        if !is_holding {
            return work::install(app, packages, false);
        }
        for work in packages.into_iter().map(Work::Install) {
            self.queue.push(&app.state, work.job(), work.reach(), work);
        }
        true
    }

    /// Starts what waited, once the long job has ended.
    pub fn pump(&mut self, app: &App) {
        let package = |work: &Work| if let Work::Install(package) = work { Some(package.clone()) } else { None };
        loop {
            let packages = self.queue.next_run(&app.state, package);
            let count = packages.len();
            if count > 0 {
                // Without a free thread they wait on.
                if !work::install(app, packages, true) {
                    return;
                }
                self.queue.begun(count);
            } else if let Some(work) = self.queue.next(&app.state) {
                self.begin_work(app, work, true);
            } else {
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
            Work::Install(package) => drop(work::install(app, vec![package], false)),
            Work::Convert { path, to } => work::convert(app, path, to),
        }
    }
}
