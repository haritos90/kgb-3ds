//! A listed job's handle, and uploads held while paused.

use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use super::claims::install_claim_key;
use super::{FinishedJob, Job, JobEnd, Kind, Note, Reach, State, Subject, Transfer};
use crate::failure::{Failure, Fault};
use crate::lock::LockExt;
use crate::paths;
use crate::period::HELD_UPLOAD_GRACE;

/// Claim key of a held upload or spooled install.
fn held_key(job: &Job) -> Option<String> {
    match (job.kind, &job.subject) {
        (Kind::Upload | Kind::Replace, Subject::Path(path)) => Some(path.clone()),
        (Kind::Upload, Subject::Name(name)) => Some(install_claim_key(name)),
        _ => None,
    }
}

/// The package or app `name`, waiting for its turn.
fn waiting(name: &str) -> Job {
    Job::new(Kind::Queued, Subject::Name(name.into()))
}

/// A listed job; dropped without an end, it is broken.
pub struct Active {
    state: Arc<State>,
    pub transfer: Arc<Transfer>,
    /// Still owes the finished list its row.
    owes_row: bool,
    /// Held upload lease paired with this row.
    lease: Option<u64>,
}

/// A paused upload, listed until its sender resumes it.
pub(super) struct Held {
    transfer: Arc<Transfer>,
    since: Instant,
    lease: Option<u64>,
}

impl Active {
    /// Moves the job to the finished list.
    pub fn end(mut self, end: JobEnd) {
        if std::mem::take(&mut self.owes_row) {
            self.state.finish_job(FinishedJob::new(&self.transfer, end));
        }
    }

    /// Lists how `result` ended; a pause holds the row.
    pub fn close<T>(self, result: &Result<T, Fault>) {
        match result {
            Ok(_) => self.end(JobEnd::Done),
            Err(fault) if fault.is_paused() => self.hold(),
            Err(fault) if fault.is_cancelled() => self.end(JobEnd::Cancelled),
            Err(fault) => self.end(JobEnd::Failed(fault.clone())),
        }
    }

    /// Ends work cancelled before it started.
    pub fn end_unstarted(self) {
        self.state.log(Note::queued_cancelled(self.transfer.job()));
        self.end(JobEnd::Cancelled);
    }

    /// Leaves without a row: other work carries the job on.
    pub fn hand_over(mut self) {
        self.owes_row = false;
    }

    /// Pairs this row with its held upload lease.
    pub fn bind_lease(&mut self, lease: u64) {
        self.lease = Some(lease);
    }

    /// Keeps the row listed until the next request resumes it.
    pub fn hold(mut self) {
        if std::mem::take(&mut self.owes_row) {
            self.transfer.set_held(true);
            self.state.held.locked().push(Held {
                transfer: self.transfer.clone(),
                since: Instant::now(),
                lease: self.lease,
            });
        }
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        if std::mem::take(&mut self.owes_row) {
            let cancelled = self.transfer.is_cancelled();
            let end = if cancelled { JobEnd::Cancelled } else { JobEnd::Failed(Failure::Failed.into()) };
            self.state.finish_job(FinishedJob::new(&self.transfer, end));
        }
        if !self.transfer.is_held() {
            self.state.unlist(&self.transfer);
        }
    }
}

/// A row for work not queued yet; dropped, it goes.
pub struct Announced {
    state: Arc<State>,
    transfer: Arc<Transfer>,
}

impl Drop for Announced {
    fn drop(&mut self) {
        if self.transfer.is_announced.swap(false, Ordering::AcqRel) {
            self.state.unlist(&self.transfer);
        }
    }
}

impl State {
    /// Lists `name` as waiting, before a worker queues it.
    pub fn announce(self: &Arc<Self>, name: &str) -> Announced {
        let transfer = self.transfer(None, waiting(name), 0, 0, Reach::Anywhere);
        transfer.is_announced.store(true, Ordering::Release);
        let transfer = Arc::new(transfer);
        self.transfers.locked().push(transfer.clone());
        Announced { state: self.clone(), transfer }
    }

    /// As `begin_queued`, in the row announced for `name`, if any.
    pub fn begin_announced(self: &Arc<Self>, name: &str) -> Active {
        let job = waiting(name);
        let is_taken = |row: &Arc<Transfer>| *row.job() == job && row.is_announced.swap(false, Ordering::AcqRel);
        match self.transfers().into_iter().find(is_taken) {
            Some(transfer) => Active { state: self.clone(), transfer, owes_row: false, lease: None },
            None => self.begin_queued(name, 0),
        }
    }

    /// Lists `job`; `reach` says who may cancel it.
    pub fn begin(self: &Arc<Self>, job: Job, total: u64, reach: Reach) -> Active {
        self.list(self.transfer(None, job, total, 0, reach), true)
    }

    /// Starts a transfer with `peer`, which the network may cancel.
    pub fn begin_from(self: &Arc<Self>, peer: IpAddr, job: Job, total: u64, base: u64) -> Active {
        self.list(self.transfer(Some(peer), job, total, base, Reach::Anywhere), true)
    }

    /// As `begin_from`, but shown nowhere and leaving no row.
    pub fn begin_unlisted(self: &Arc<Self>, peer: IpAddr, job: Job, total: u64, base: u64) -> Active {
        Active {
            state: self.clone(),
            transfer: Arc::new(self.transfer(Some(peer), job, total, base, Reach::Anywhere)),
            owes_row: false,
            lease: None,
        }
    }

    /// As `begin`, unless a running job `clashes`.
    pub fn begin_unless(
        self: &Arc<Self>,
        job: Job,
        total: u64,
        reach: Reach,
        clashes: fn(&Job) -> bool,
    ) -> Option<Active> {
        let mut transfers = self.transfers.locked();
        if transfers.iter().any(|listed| clashes(listed.job())) {
            return None;
        }
        let transfer = Arc::new(self.transfer(None, job, total, 0, reach));
        transfers.push(transfer.clone());
        Some(Active { state: self.clone(), transfer, owes_row: true, lease: None })
    }

    /// Lists the package `name` waiting for the install slot.
    pub fn begin_queued(self: &Arc<Self>, name: &str, total: u64) -> Active {
        self.list(self.transfer(None, waiting(name), total, 0, Reach::Anywhere), false)
    }

    /// A job that shows nowhere, for work inside another.
    pub fn unlisted(&self, job: Job) -> Arc<Transfer> {
        Arc::new(self.transfer(None, job, 0, 0, Reach::Console))
    }

    pub(super) fn list(self: &Arc<Self>, transfer: Transfer, owes_row: bool) -> Active {
        let transfer = Arc::new(transfer);
        self.transfers.locked().push(transfer.clone());
        Active { state: self.clone(), transfer, owes_row, lease: None }
    }

    fn unlist(&self, transfer: &Transfer) {
        self.transfers.locked().retain(|listed| listed.id() != transfer.id());
    }

    /// Takes back a paused upload, its bytes counted from `start`.
    pub fn resume_held(
        self: &Arc<Self>,
        job: &Job,
        lease: Option<u64>,
        peer: IpAddr,
        total: u64,
        start: u64,
    ) -> Option<Active> {
        let key = held_key(job);
        let is_resumed = |held: &Held| match lease {
            Some(id) => held.lease == Some(id) || (held.lease.is_none() && held_key(held.transfer.job()) == key),
            None => held.transfer.job() == job && held.transfer.peer() == Some(peer),
        };
        let held = self.take_held(is_resumed).pop()?;
        held.transfer.set_held(false);
        held.transfer.set_done(start);
        held.transfer.set_total(total);
        Some(Active { state: self.clone(), transfer: held.transfer, owes_row: true, lease: held.lease })
    }

    /// Whether an upload to `path` waits for its next range.
    pub fn holds(&self, path: &str) -> bool {
        self.end_stale_held(Instant::now());
        self.held.locked().iter().any(|held| held.transfer.job().path() == Some(path)) || self.has_held_part(path)
    }

    /// Whether an upload to any spelling of `path` waits.
    pub fn holds_same(&self, path: &str) -> bool {
        self.end_stale_held(Instant::now());
        self.held.locked().iter().any(|held| held.transfer.job().path().is_some_and(|at| paths::is_same(at, path)))
            || self.has_held_part_same(path)
    }

    /// Refreshes a paused upload's hold timer on activity.
    pub(super) fn touch_held(&self, key: &str, now: Instant) {
        for held in self.held.locked().iter_mut() {
            if held_key(held.transfer.job()).as_deref() == Some(key) {
                held.since = now;
            }
        }
    }

    /// Ends the held jobs `is_ended` picks as `end`.
    pub fn end_held(&self, is_ended: impl Fn(&Job) -> bool, end: &JobEnd) {
        for held in self.take_held(|held| is_ended(held.transfer.job())) {
            self.finish_job(FinishedJob::new(&held.transfer, end.clone()));
            self.unlist(&held.transfer);
        }
    }

    /// Ends the held job paired with `lease`.
    pub(super) fn end_held_lease(&self, lease: u64, end: &JobEnd) {
        for held in self.take_held(|held| held.lease == Some(lease)) {
            self.finish_job(FinishedJob::new(&held.transfer, end.clone()));
            self.unlist(&held.transfer);
        }
    }

    /// Ends held jobs cancelled, or not resumed in time.
    pub(super) fn end_stale_held(&self, now: Instant) {
        let is_stale = |held: &Held| {
            if held.transfer.is_cancelled() {
                return true;
            }
            if now < held.since + HELD_UPLOAD_GRACE {
                return false;
            }
            held_key(held.transfer.job()).is_none_or(|key| !self.has_active_writer(&key))
        };
        for held in self.take_held(is_stale) {
            let broke = JobEnd::Failed(Failure::UploadInterrupted.into());
            let end = if held.transfer.is_cancelled() { JobEnd::Cancelled } else { broke };
            if let Some(key) = held_key(held.transfer.job()) {
                self.abandon_part(&key, held.lease);
            }
            self.finish_job(FinishedJob::new(&held.transfer, end));
            self.unlist(&held.transfer);
        }
    }

    fn take_held(&self, is_taken: impl Fn(&Held) -> bool) -> Vec<Held> {
        let mut held = self.held.locked();
        if held.is_empty() {
            return Vec::new();
        }
        let (taken, kept) = held.drain(..).partition(is_taken);
        *held = kept;
        taken
    }
}

#[cfg(test)]
mod tests;
