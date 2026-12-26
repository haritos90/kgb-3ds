//! The queue's thread, started once work waits.

use std::io;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use super::crowd::Crowd;
use super::park::{Parked, Report};
use super::run::Ended;
use super::saves::Left;
use super::slot::{Holder, Reservation};
use super::{Counted, Installer, Job, Opened, Origin, Warnings};
use crate::card;
use crate::card::dirs::{self, QUEUE};
use crate::failure::{Failure, Fault, Result};
use crate::lock::{CondvarExt, LockExt};
use crate::paths;
use crate::period::PARKED_INSTALL_POLL;
use crate::platform::Worker;
use crate::state::{Active, Note, Transfer, Versions};

/// What ends a job whose work panicked.
struct Working {
    name: String,
    path: String,
    origin: Origin,
    transfer: Arc<Transfer>,
    crowd: Arc<Crowd>,
}

impl Working {
    fn of(job: &Job) -> Working {
        let (name, path) = (job.name.clone(), job.path.clone());
        Working { name, path, origin: job.origin, transfer: job.active.transfer.clone(), crowd: job.crowd.clone() }
    }
}

/// The queue's thread; one that panics is replaced.
struct Standing<'a> {
    installer: &'a Installer,
    working: Option<Working>,
}

impl Drop for Standing<'_> {
    fn drop(&mut self) {
        let installer = self.installer;
        if let Some(Working { name, path, origin, transfer, crowd }) = self.working.take() {
            let (size, took) = (transfer.total(), transfer.started().elapsed());
            installer.record(&name, size, transfer.versions(), took, Some(&Failure::Failed.into()), Left::default());
            if origin.removes(false) {
                card::discard(installer.fs.as_ref(), &path);
            }
            installer.tell_later(&crowd);
        }
        installer.has_worker.store(false, Ordering::Release);
        if !installer.stopped.load(Ordering::Acquire) {
            installer.wake_worker_logged();
        }
    }
}

impl Installer {
    /// Starts the queue's thread unless it runs.
    pub(super) fn wake_worker(&self) -> io::Result<()> {
        if self.has_worker.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let Some(me) = self.me.upgrade() else { return Ok(()) };
        let started = self.system.spawn(Worker::InstallQueue, Box::new(move || me.run()));
        if started.is_err() {
            self.has_worker.store(false, Ordering::Release);
        }
        started
    }

    /// Like `wake_worker`, logging a thread that would not start.
    pub(super) fn wake_worker_logged(&self) {
        if let Err(error) = self.wake_worker() {
            self.state.log(Note::worker_not_started(Worker::InstallQueue.as_str(), &error));
        }
    }

    /// Readies folders and drops earlier spools on a worker.
    pub(super) fn start_cleanup(&self) {
        let me = self.me.clone();
        let run = Box::new(move || {
            if let Some(installer) = me.upgrade() {
                installer.prepare();
            }
        });
        if let Err(error) = self.system.spawn(Worker::InstallQueue, run) {
            self.state.log(Note::worker_not_started(Worker::InstallQueue.as_str(), &error));
        }
    }

    /// Makes install folders and drops earlier spools once.
    #[optimize(size)]
    pub(super) fn prepare(&self) {
        // Cleaning that panicked once is not tried again.
        let has_failed = self.is_prepared.is_poisoned();
        let mut is_prepared = self.is_prepared.locked();
        if *is_prepared || has_failed || self.stopped.load(Ordering::Acquire) {
            return;
        }
        let mut is_ready = true;
        for dir in [dirs::HOMEBREW, dirs::APP, QUEUE] {
            let made = card::ensure_dir(self.fs.as_ref(), dir);
            is_ready &= made.is_ok();
            self.state.log_err(made, |cause| Note::create_failed(dir, cause));
        }
        if is_ready {
            self.clean();
            *is_prepared = true;
        }
    }

    /// Removes spool files from earlier runs.
    fn clean(&self) {
        let ours = format!("{}-", self.run_prefix);
        let mut stale = Vec::new();
        let listed = self.fs.list(QUEUE, &mut |entry| {
            if !entry.name.starts_with(&ours) {
                stale.push(entry.name);
            }
            true
        });
        self.state.log_err(listed, |cause| Note::list_failed(QUEUE, cause));
        for name in &stale {
            let path = paths::join(QUEUE, name);
            self.state.log_err(card::remove(self.fs.as_ref(), &path), |cause| Note::remove_failed(&path, cause));
        }
        if !stale.is_empty() {
            self.state.log(Note::queue_cleared(stale.len() as u64));
        }
    }
    fn run(&self) {
        let mut standing = Standing { installer: self, working: None };
        self.prepare();
        while let Some((job, slot)) = self.next_job() {
            standing.working = Some(Working::of(&job));
            self.work(job, slot);
            standing.working = None;
        }
    }
    /// Waits for a job; none once stopped.
    #[optimize(size)]
    fn next_job(&self) -> Option<(Job, Reservation<'_>)> {
        loop {
            let stopped = self.stopped.load(Ordering::Acquire);
            let ended = |parked: &Parked| {
                stopped || parked.live.active.transfer.is_cancelled() || Instant::now() >= parked.until
            };
            if let Some((parked, _slot)) = self.take_parked(Holder::Queued, ended) {
                self.expire(parked, Report::Record);
                continue;
            }
            let mut queue = self.queue.locked();
            if stopped {
                let jobs: Vec<_> = queue.jobs.drain(..).collect();
                drop(queue);
                for job in jobs {
                    self.abandon(&job);
                }
                return None;
            }
            if let Some(next) = self.start_next(&mut queue) {
                return Some(next);
            }
            if queue
                .parked()
                .is_some_and(|parked| parked.live.active.transfer.is_cancelled() || Instant::now() >= parked.until)
            {
                continue;
            }
            // The screen calls a closing off without a wake.
            if queue.parked().is_some() || !queue.jobs.is_empty() {
                drop(self.wake.wait_timeout_locked(queue, PARKED_INSTALL_POLL));
            } else {
                drop(self.wake.wait_locked(queue));
            }
        }
    }

    /// Gives up a job still waiting when the queue stops.
    fn abandon(&self, job: &Job) {
        if job.origin.removes(false) {
            card::discard(self.fs.as_ref(), &job.path);
        }
        let transfer = &job.active.transfer;
        let (size, took) = (transfer.total(), transfer.started().elapsed());
        self.record(&job.name, size, Versions::default(), took, Some(&Fault::cancelled()), Left::default());
    }

    /// Installs one queued job and records how it went.
    #[optimize(size)]
    fn work(&self, mut job: Job, _slot: Reservation<'_>) {
        if let Some(errand) = job.errand.take() {
            return self.work_errand(job, errand);
        }
        if job.origin == Origin::Link {
            return self.work_link(job);
        }
        let Job { path, name, origin, active: queued, release, crowd, .. } = job;
        let size = queued.transfer.total();
        let opened = self.validate_job(&path, &name, size, &queued).and_then(|mut opened| {
            match (origin, release) {
                // Signed when queued: checked as it installs.
                (_, Some(release)) => opened.prefix.release = Some(release),
                // The file may have changed since it was queued.
                (Origin::Card { chosen, .. }, None) => self.admit(opened.prefix.identity(), chosen)?,
                (Origin::Spool, None) => self.admit(opened.prefix.identity(), None)?,
                (Origin::Link | Origin::Errand, None) => {}
            }
            Ok(opened)
        });
        // The job stays listed until its end is recorded.
        let mut left = Left::default();
        let (result, listed) = match opened {
            Ok(Opened { mut reader, prefix, .. }) => {
                let versions = prefix.versions(self.system.as_ref());
                let running = self.state.begin_install(None, &name, size, versions);
                Warnings {
                    dsiware: self.dsiware_past(prefix.title, versions),
                    needs_seed: queued.transfer.needs_seed() || prefix.needs_seed(),
                }
                .apply(&running.transfer);
                if queued.transfer.is_cancelled() {
                    running.transfer.cancel();
                }
                drop(queued);
                (self.consume(&mut reader, prefix, &running, &name, Counted::Local, &mut left), running)
            }
            Err(fault) => (Err(fault), queued),
        };
        if origin.removes(result.is_ok()) {
            self.state.log_err(self.fs.remove_file(&path), |cause| Note::remove_failed(&path, cause));
        }
        let (versions, took) = (listed.transfer.versions(), listed.transfer.started().elapsed());
        self.record_ended(Ended { name: &name, size, versions, took, result, left }, &crowd);
    }

    /// Opens a queued package and checks that it may install.
    fn validate_job(&self, path: &str, name: &str, size: u64, queued: &Active) -> Result<Opened> {
        if queued.transfer.is_cancelled() {
            return Err(Fault::cancelled());
        }
        let mut opened = self.open_package(path, name)?;
        opened.prefix.validate(self.system.as_ref(), self.fs.as_ref(), &self.state, Some(size))?;
        self.state.aim_update(opened.prefix.update_target(self.system.as_ref()));
        Ok(opened)
    }
}
