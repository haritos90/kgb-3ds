//! Card work waiting behind a long job, started in order.

use std::sync::Arc;

use server::archive;
use server::cci;
use server::files::{self as jobs, Job};
use server::paths;
use server::platform::Fs;
use server::state::{self, Kind, Reach, Subject};
use server::storage::{OnClash, Pace, Unpack};

use super::work::{self, Chosen, Converted};
use super::{State, kinds};
use crate::app::App;

/// Card work; it starts now or after the long job.
pub enum Work {
    Delete { fs: Arc<dyn Fs>, paths: Vec<String>, pace: Pace, reach: Reach, is_kept_only: bool },
    Paste { fs: Arc<dyn Fs>, job: Job, sources: Vec<String>, target: String, on_clash: OnClash, reach: Reach },
    Extract { fs: Arc<dyn Fs>, archive: String, how: Unpack, reach: Reach },
    Install { path: String, deletes_source: bool, chosen: Chosen },
    Convert { path: String, to: Converted },
}

impl Work {
    /// Its Activity row while it waits.
    fn job(&self) -> state::Job {
        match self {
            Work::Delete { paths, .. } => jobs::job(Job::Delete, paths),
            Work::Paste { job, sources, .. } => jobs::job(*job, sources),
            Work::Extract { archive, .. } => archive::job(archive),
            Work::Install { path, .. } => state::Job::new(Kind::Install, Subject::Name(paths::name(path).into())),
            Work::Convert { path, .. } => cci::job(paths::name(path)),
        }
    }

    fn reach(&self) -> Reach {
        match self {
            Work::Delete { reach, .. } | Work::Paste { reach, .. } | Work::Extract { reach, .. } => *reach,
            Work::Install { .. } | Work::Convert { .. } => Reach::Anywhere,
        }
    }
}

impl State {
    /// Starts `work`, or lists it behind the long job.
    pub(super) fn submit(&mut self, app: &App, mut work: Work) {
        if !self.queue.is_holding(&app.state) {
            return self.begin_work(app, work, false);
        }
        if let Work::Install { path, chosen: chosen @ Chosen::Now, .. } = &mut work {
            // Another package may lie there after the wait.
            *chosen = Chosen::before(app, path);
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

    /// Starts what waited, once the long job has ended.
    pub fn pump(&mut self, app: &App) {
        while let Some(work) = self.queue.next(&app.state) {
            self.begin_work(app, work, true);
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
            Work::Install { path, deletes_source: remove, chosen } => work::install(app, &path, remove, chosen),
            Work::Convert { path, to } => work::convert(app, path, to),
        }
    }
}
