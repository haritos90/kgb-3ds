//! Half-installed titles, counted and removed off the screen thread.

use std::io;

use server::failure::{Failure, Fault};
use server::state::Note;
use server::state::{Job, JobEnd, Kind, Reach, Subject};
use server::toast::Toast;

use crate::app::App;
use crate::nav::lane::Lane;

#[derive(Default)]
pub struct Pending {
    /// The count once read; none while reading.
    count: Option<u32>,
    reading: Lane<io::Result<u32>>,
    removal: Lane<()>,
    /// Asked to count again once the lanes are free.
    is_stale: bool,
}

impl Pending {
    /// The count, once read.
    pub fn count(&self) -> Option<u32> {
        self.count
    }

    /// Counts again; the title manager is busy while it installs.
    pub fn refresh(&mut self) {
        self.is_stale = true;
    }

    /// Takes finished work; starts a count when one is due.
    pub fn prepare(&mut self, app: &App) {
        if let Some(read) = self.reading.take() {
            self.count = Some(read.unwrap_or_else(|error| {
                app.state.log(Note::pending_titles_failed(&error));
                0
            }));
        }
        if self.removal.take().is_some() {
            self.is_stale = true;
        }
        let is_due = (self.is_stale || self.count.is_none()) && !app.state.is_installing();
        if is_due && self.reading.is_free() && self.removal.is_free() {
            let plat = app.plat.clone();
            self.is_stale = !self.reading.start(app, move || plat.pending_titles());
        }
    }

    /// Removes them as an Activity job.
    pub fn clear(&mut self, app: &App) {
        // An install that began meanwhile owns a pending title.
        if app.state.is_installing() || !self.removal.is_free() {
            return;
        }
        if app.state.is_removing_tickets() {
            return app.refusals.because(Toast::NotStarted, Failure::SweepRunning);
        }
        let (plat, state) = (app.plat.clone(), app.state.clone());
        let started = self.removal.start(app, move || {
            let job = Job::new(Kind::Uninstall, Subject::PendingTitles);
            let Some(job) = state.begin_unless(job, 0, Reach::Anywhere, Job::removes_tickets) else { return };
            let end = match plat.clear_pending_titles() {
                Ok(()) => {
                    state.log(Note::pending_titles_removed());
                    JobEnd::Done
                }
                Err(error) => {
                    let fault = Fault::of_io(&error);
                    state.log(Note::pending_titles_failed(fault.clone()));
                    JobEnd::Failed(fault)
                }
            };
            job.end(end);
        });
        if started {
            self.count = None;
        }
    }
}
