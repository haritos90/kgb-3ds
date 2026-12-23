//! Runs the update checks and downloads on their worker thread.

use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use server::config::Check;
use server::failure::Fault;
use server::games::check as games;
use server::homebrew::check::{self, Failure, Outcome};
use server::homebrew::fetch::Trust;
use server::homebrew::icons;
use server::homebrew::latest::{self, Newest};
use server::homebrew::update::{self as release, Get, Take, declined};
use server::lock::LockExt;
use server::net::anchors::floor::FLOOR;
use server::platform::{Fs, System};
use server::signature::{Key, Keys};
use server::state::{Active, Counter, Job, JobEnd, Kind, Note, Reach, State, Subject, Transfer};
use server::time;
use server::toast::Toast;

use super::{Brought, CheckState, Homebrew, Kept, Library};
use crate::nav::Refusals;
use crate::platform::{Download, Platform};

/// Clears the running marks as the job ends.
pub(super) struct Running {
    active: Arc<AtomicBool>,
    checks: [Arc<Mutex<CheckState>>; Check::ALL.len()],
    downloading: Arc<Mutex<Option<String>>>,
    stamp: Arc<AtomicU32>,
}

impl Running {
    pub(super) fn of(homebrew: &Homebrew) -> Running {
        Running {
            active: homebrew.is_running.clone(),
            checks: Check::ALL.map(|check| homebrew.track(check).state.clone()),
            downloading: homebrew.downloading.clone(),
            stamp: homebrew.stamp.clone(),
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        for state in &self.checks {
            let mut held = state.locked();
            if matches!(*held, CheckState::Running) {
                *held = CheckState::Idle;
            }
        }
        *self.downloading.locked() = None;
        self.active.store(false, Ordering::Release);
        self.stamp.fetch_add(1, Ordering::AcqRel);
    }
}

/// Clears the downloading version when the download ends.
struct DownloadingGuard {
    downloading: Arc<Mutex<Option<String>>>,
    stamp: Arc<AtomicU32>,
}

impl Drop for DownloadingGuard {
    fn drop(&mut self) {
        *self.downloading.locked() = None;
        self.stamp.fetch_add(1, Ordering::AcqRel);
    }
}

/// One due check and its shared state.
pub(super) struct JobCheck {
    pub(super) check: Check,
    pub(super) checked: Arc<Counter>,
    pub(super) state: Arc<Mutex<CheckState>>,
    pub(super) has_run: Arc<AtomicBool>,
}

/// A body that fails its next read once cancelled.
struct Cancellable<'a, R> {
    body: R,
    job: &'a Transfer,
}

impl<R: Read> Read for Cancellable<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.job.is_cancelled() {
            // `read_to_end` retries `Interrupted`.
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        self.body.read(buffer)
    }
}

/// Opens an Activity row for `check`, of `steps`.
pub(super) fn begin_row(state: &Arc<State>, check: Check, steps: u64) -> Active {
    let active = state.begin(Job::new(Kind::Check, Subject::Check(check)), steps, Reach::Anywhere);
    active.transfer.set_counts_items(true);
    active
}

/// Ends the row `active` as `result` says; why it failed.
pub(super) fn settle(
    state: &State,
    active: Active,
    track: &Mutex<CheckState>,
    result: Result<(), Failure>,
    note: fn(&Failure) -> Note,
) -> Option<Fault> {
    let is_cancelled = active.transfer.is_cancelled();
    let (now, end, failed) = match result {
        Ok(()) => {
            active.transfer.complete();
            (CheckState::Ok, JobEnd::Done, None)
        }
        // A cancelled check tells only how it ended.
        Err(_) if is_cancelled => (CheckState::Idle, JobEnd::Cancelled, None),
        Err(failure) => {
            state.log(note(&failure));
            let fault = failure.fault();
            (CheckState::Failed(fault.clone()), JobEnd::Failed(fault.clone()), Some(fault))
        }
    };
    *track.locked() = now;
    active.end(end);
    failed
}

/// How a failure of `check` reads in the log.
fn failure_note(check: Check) -> fn(&Failure) -> Note {
    match check {
        Check::App => latest::failure_note,
        Check::List => check::failure_note,
        Check::Games => games::failure_note,
    }
}

/// Reads the app's newest version from its releases.
fn newest(key: &Key, client: &mut dyn Download, job: &Transfer) -> Result<Newest, Failure> {
    let mut read = |url: &str, most: usize| {
        client.get(url, &mut |body: &mut dyn Read| check::read_at_most(Cancellable { body, job }, most))?
    };
    latest::newest(key, &mut read)
}

/// Shared handles for bringing a release onto the card.
pub(super) struct Bring {
    pub(super) plat: Arc<dyn Platform>,
    pub(super) sd: Arc<dyn Fs>,
    pub(super) state: Arc<State>,
    pub(super) key: Key,
    pub(super) ready: Arc<Mutex<Option<Kept>>>,
    pub(super) declined: Arc<Mutex<Option<String>>>,
    pub(super) ready_turn: Arc<AtomicU32>,
    pub(super) update_io: Arc<Mutex<()>>,
    pub(super) downloading: Arc<Mutex<Option<String>>>,
    pub(super) manual_ask: Arc<AtomicBool>,
    pub(super) is_install_asked: Arc<AtomicBool>,
    pub(super) stamp: Arc<AtomicU32>,
    pub(super) is_manual: bool,
}

impl Bring {
    /// Downloads `newest` onto the card and updates the kept state.
    pub(super) fn run(&self, client: &mut dyn Download, newest: &Newest) {
        let _io = self.update_io.locked();
        let had = self.ready.locked().as_ref().map(|kept| kept.ready.version.clone());
        if had.is_none() && self.sd.stat(release::UPDATE_DIR).is_ok() {
            release::discard(self.sd.as_ref());
        }
        let is_newer = newest.latest.is_newer_than(server::VERSION);
        let is_downloading = is_newer && had.as_deref() != Some(newest.latest.version.as_str());
        let guard = is_downloading.then(|| {
            *self.downloading.locked() = Some(newest.latest.version.clone());
            self.stamp.fetch_add(1, Ordering::AcqRel);
            DownloadingGuard { downloading: self.downloading.clone(), stamp: self.stamp.clone() }
        });
        let mut get = |url: &str, take: &mut Take<'_>| client.get(url, take)?;
        let system: &dyn System = self.plat.as_ref();
        let brought =
            release::bring(system, &self.state, self.sd.as_ref(), &self.key, server::VERSION, newest, &mut get);
        drop(guard);
        let kept = brought.as_ref().map(|ready| Kept::read(self.sd.as_ref(), ready.clone()));
        let disk_declined = kept.as_ref().and_then(|_| declined::read(self.sd.as_ref()));
        let same_version = brought.as_ref().is_some_and(|item| had.as_deref() == Some(item.version.as_str()));
        let mut ready = self.ready.locked();
        let mut declined_slot = self.declined.locked();
        let in_mem_declined =
            same_version.then(|| declined_slot.clone().filter(|ver| Some(ver.as_str()) == had.as_deref())).flatten();
        let declined = disk_declined.clone().or(in_mem_declined);
        *ready = kept;
        declined_slot.clone_from(&declined);
        self.ready_turn.fetch_add(1, Ordering::AcqRel);
        drop((declined_slot, ready));
        if let Some(version) = declined.filter(|_| disk_declined.is_none()) {
            let saved = declined::keep(self.sd.as_ref(), &version);
            self.state.log_err(saved, |cause| Note::create_failed(declined::DECLINED_FILE, cause));
        }
        if self.is_manual
            && let Some(ready) = brought
        {
            // A download by hand asks instead of auto-installing.
            self.is_install_asked.store(true, Ordering::Release);
            if had.as_deref() != Some(ready.version.as_str()) {
                self.manual_ask.store(true, Ordering::Release);
            }
        }
        self.stamp.fetch_add(1, Ordering::AcqRel);
    }
}

/// The due checks, run on their own thread.
pub(super) struct Run {
    pub(super) plat: Arc<dyn Platform>,
    pub(super) sd: Arc<dyn Fs>,
    pub(super) state: Arc<State>,
    pub(super) keys: Keys,
    pub(super) has_wifi: bool,
    pub(super) is_manual: bool,
    pub(super) refusals: Refusals,
    /// The checks to run, in turn.
    pub(super) due: Vec<JobCheck>,
    pub(super) brought: Arc<Brought>,
    pub(super) library: Library,
    pub(super) latest: Arc<Mutex<Option<Newest>>>,
    /// Downloads a newer release when set; none only checks.
    pub(super) bring: Option<Bring>,
    pub(super) ready: Arc<Mutex<Option<Kept>>>,
    pub(super) declined: Arc<Mutex<Option<String>>>,
    pub(super) ready_turn: Arc<AtomicU32>,
    pub(super) update_io: Arc<Mutex<()>>,
    pub(super) was_deleted: Arc<AtomicBool>,
    pub(super) stamp: Arc<AtomicU32>,
    pub(super) _running: Running,
}

impl Run {
    /// Runs and logs each due check, each its own row.
    pub(super) fn run(mut self) {
        let due = std::mem::take(&mut self.due);
        if !self.has_wifi && !self.has_import() {
            return self.stay_offline(&due);
        }
        due.iter().for_each(|job| job.has_run.store(true, Ordering::Relaxed));
        let steps = |check| if check == Check::Games { games::STEPS } else { 1 };
        let rows: Vec<_> = due.iter().map(|job| begin_row(&self.state, job.check, steps(job.check))).collect();
        let (mut failed, mut tables) = (None, None);
        for (job, active) in due.iter().zip(rows) {
            if job.check == Check::App {
                self.app(job, active, failed.take());
                continue;
            }
            let client = tables.get_or_insert_with(|| self.plat.downloads(Trust::Public));
            let ended = self.table(job, client.as_mut(), active);
            failed = failed.or(ended);
        }
        self.toast_failure(failed);
    }

    /// Whether a table waits on the card.
    fn has_import(&self) -> bool {
        check::has_import(self.sd.as_ref()) || games::has_import(self.sd.as_ref())
    }

    /// Ends the `due` checks without a row each.
    fn stay_offline(&self, due: &[JobCheck]) {
        due.iter().for_each(|job| self.state.log(failure_note(job.check)(&Failure::NoWifi)));
        if self.is_manual {
            let fault = Failure::NoWifi.fault();
            due.iter().for_each(|job| *job.state.locked() = CheckState::Failed(fault.clone()));
            self.stamp.fetch_add(1, Ordering::AcqRel);
            self.toast_failure(Some(fault));
        }
    }

    /// Reads the newest release, and brings it when set to.
    fn app(&self, app: &JobCheck, active: Active, tables_failed: Option<Fault>) {
        let mut downloads = self.plat.downloads(Trust::Proven);
        let client = downloads.as_mut();
        let found = self.newest(client, &app.checked, &active.transfer);
        active.transfer.add(1);
        let is_cancelled = active.transfer.is_cancelled();
        *app.state.locked() = match &found {
            Ok(newest) => {
                *self.latest.locked() = Some(newest.clone());
                self.was_deleted.store(false, Ordering::Release);
                CheckState::Ok
            }
            Err(_) if is_cancelled => CheckState::Idle,
            Err(fault) => CheckState::Failed(fault.clone()),
        };
        self.stamp.fetch_add(1, Ordering::AcqRel);
        if is_cancelled {
            return active.end(JobEnd::Cancelled);
        }
        active.end(latest::ending(found.as_ref().map(|newest| &newest.latest), server::VERSION));
        self.toast_failure(found.as_ref().err().cloned().or(tables_failed));
        if let Ok(newest) = &found {
            if let Some(bring) = &self.bring {
                bring.run(client, newest);
            } else if !newest.latest.is_newer_than(server::VERSION) && self.ready.locked().is_some() {
                self.discard_ready();
            }
        }
    }

    /// Drops the kept release: it is no longer newer.
    fn discard_ready(&self) {
        let _io = self.update_io.locked();
        release::discard(self.sd.as_ref());
        let mut ready = self.ready.locked();
        let mut declined = self.declined.locked();
        *ready = None;
        *declined = None;
        self.ready_turn.fetch_add(1, Ordering::AcqRel);
        drop((declined, ready));
        self.stamp.fetch_add(1, Ordering::AcqRel);
    }

    /// Raises one failure toast for a manual check.
    fn toast_failure(&self, fault: Option<Fault>) {
        if self.is_manual
            && let Some(fault) = fault
        {
            self.refusals.because(Toast::NotChecked, fault);
        }
    }

    /// Checks one table as the row `active`; why it failed.
    fn table(&self, due: &JobCheck, client: &mut dyn Download, active: Active) -> Option<Fault> {
        let (now, job) = (time::now(), active.transfer.clone());
        let mut get = |url: &str, take: &mut Take<'_>| {
            if !self.has_wifi {
                return Err(Failure::NoWifi);
            }
            client.get(url, &mut |body: &mut dyn Read| take(&mut Cancellable { body, job: &job }))?
        };
        let (sd, warn) = (self.sd.as_ref(), &mut |note| self.state.log(note));
        let (kept, note): (_, fn(Outcome) -> Note) = if due.check == Check::Games {
            (games::check(sd, now, &self.keys.games, &FLOOR, &mut get, &job, warn), games::note)
        } else {
            (check::check(sd, now, &self.keys.table, &FLOOR, &mut get, warn), check::note)
        };
        let kept = kept.map(|outcome| {
            due.checked.set(now);
            if due.check == Check::Games {
                self.library.follow(outcome.count(), outcome.is_new());
            } else {
                self.brought.has_table.fetch_or(outcome.is_new(), Ordering::AcqRel);
            }
            self.state.log(note(outcome));
        });
        if due.check == Check::List && kept.is_ok() {
            self.bring_icons(&mut get, &job);
        }
        let failed = settle(&self.state, active, &due.state, kept, failure_note(due.check));
        self.stamp.fetch_add(1, Ordering::AcqRel);
        failed
    }

    /// Fetches the icons the kept table names, if others.
    fn bring_icons(&self, get: &mut Get<'_>, job: &Transfer) {
        match icons::follow(self.sd.as_ref(), &self.keys.table, get) {
            Ok(Some(icons)) => self.brought.icons.set(icons),
            // The table stands without them.
            Err(failure) if !job.is_cancelled() => self.state.log(icons::failure_note(&failure)),
            Ok(None) | Err(_) => {}
        }
    }

    /// Reads the app's newest version and keeps when.
    fn newest(&self, client: &mut dyn Download, checked: &Counter, job: &Transfer) -> Result<Newest, Fault> {
        if !self.has_wifi {
            self.state.log(latest::failure_note(&Failure::NoWifi));
            return Err(Failure::NoWifi.fault());
        }
        let now = time::now();
        match newest(&self.keys.release, client, job) {
            Ok(newest) => {
                checked.set(now);
                // A lost time only checks again sooner.
                latest::keep_checked(&*self.sd, now).ok();
                self.state.log(newest.latest.note(server::VERSION));
                Ok(newest)
            }
            Err(failure) => {
                if !job.is_cancelled() {
                    self.state.log(latest::failure_note(&failure));
                }
                Err(failure.fault())
            }
        }
    }
}
