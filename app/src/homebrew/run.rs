//! Runs the update checks and downloads on their worker thread.

use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use server::config::Check;
use server::failure::Fault;
use server::homebrew::check::{self, Failure, Outcome};
use server::homebrew::fetch::Trust;
use server::homebrew::latest::{self, Newest};
use server::homebrew::update::{self as release, Take, declined};
use server::lock::LockExt;
use server::platform::{Fs, System};
use server::signature::{Key, Keys};
use server::state::{Active, Counter, Job, JobEnd, Kind, Note, Reach, State, Subject, Transfer};
use server::time;
use server::toast::Toast;

use super::{CheckState, Homebrew, Kept};
use crate::language;
use crate::nav::Refusals;
use crate::platform::{Download, Platform};

/// Clears the running marks as the job ends.
pub(super) struct Running {
    active: Arc<AtomicBool>,
    app: Arc<Mutex<CheckState>>,
    list: Arc<Mutex<CheckState>>,
    downloading: Arc<Mutex<Option<String>>>,
    stamp: Arc<AtomicU32>,
}

impl Running {
    pub(super) fn of(homebrew: &Homebrew) -> Running {
        Running {
            active: homebrew.is_running.clone(),
            app: homebrew.app.state.clone(),
            list: homebrew.list.state.clone(),
            downloading: homebrew.downloading.clone(),
            stamp: homebrew.stamp.clone(),
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        for state in [&self.app, &self.list] {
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

/// One check's shared state.
pub(super) struct JobCheck {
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

/// A check's downloads, each capped and stopped on cancel.
fn download<'a>(
    client: &'a mut dyn Download,
    job: &'a Transfer,
) -> impl FnMut(&str, usize) -> Result<Vec<u8>, Failure> + 'a {
    move |url, most| client.get(url, &mut |body: &mut dyn Read| check::read_at_most(Cancellable { body, job }, most))?
}

/// Asks the table's repository and keeps its table.
fn fetch(run: &Run, client: &mut dyn Download, job: &Transfer, now: u64) -> Result<Outcome, Failure> {
    let (sd, warn) = (run.sd.as_ref(), &mut |note| run.state.log(note));
    check::check(sd, now, &run.keys.table, &mut download(client, job), warn)
}

/// Reads the app's newest version from its releases.
fn newest(key: &Key, client: &mut dyn Download, job: &Transfer) -> Result<Newest, Failure> {
    latest::newest(key, &mut download(client, job))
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
    /// Each check's last success and state; none skips it.
    pub(super) app: Option<JobCheck>,
    pub(super) list: Option<JobCheck>,
    pub(super) is_new: Arc<AtomicBool>,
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
    /// Opens an Activity row for `check`.
    fn begin_row(&self, check: Check) -> Active {
        let active = self.state.begin(Job::new(Kind::Check, Subject::Check(check)), 1, Reach::Anywhere);
        active.transfer.set_counts_items(true);
        active
    }

    /// Runs and logs each due check, each its own row.
    pub(super) fn run(mut self) {
        if !self.has_wifi && !check::has_import(self.sd.as_ref()) {
            let fault = Failure::NoWifi.fault();
            if self.list.is_some() {
                self.state.log(Failure::NoWifi.note());
            }
            if self.app.is_some() {
                self.state.log(latest::failure_note(&Failure::NoWifi));
            }
            if self.is_manual {
                for check in [self.app.as_ref(), self.list.as_ref()].into_iter().flatten() {
                    *check.state.locked() = CheckState::Failed(fault.clone());
                }
                self.stamp.fetch_add(1, Ordering::AcqRel);
                self.refusals.toast(Toast::NotChecked, &[&language::cause(&fault)]);
            }
            return;
        }
        for check in [self.app.as_ref(), self.list.as_ref()].into_iter().flatten() {
            check.has_run.store(true, Ordering::Relaxed);
        }
        // Each check is a row of its own.
        let list_row = self.list.as_ref().map(|_| self.begin_row(Check::List));
        let app_row = self.app.as_ref().map(|_| self.begin_row(Check::App));
        let mut list_err = None;
        if let (Some(list), Some(active)) = (self.list.take(), list_row) {
            let mut downloads = self.plat.downloads(Trust::Public);
            let table = self.table(downloads.as_mut(), &list.checked, &active.transfer);
            active.transfer.add(1);
            let is_cancelled = active.transfer.is_cancelled();
            *list.state.locked() = match &table {
                Ok(()) => CheckState::Ok,
                Err(_) if is_cancelled => CheckState::Idle,
                Err(fault) => {
                    list_err = Some(fault.clone());
                    CheckState::Failed(fault.clone())
                }
            };
            self.stamp.fetch_add(1, Ordering::AcqRel);
            active.end(if is_cancelled {
                JobEnd::Cancelled
            } else {
                latest::ending(Some(table), None, server::VERSION)
            });
        }
        let (Some(app), Some(active)) = (self.app.take(), app_row) else {
            self.toast_failure(list_err);
            return;
        };
        let mut downloads = self.plat.downloads(Trust::Proven);
        let client = downloads.as_mut();
        let found = self.newest(client, &app.checked, &active.transfer);
        active.transfer.add(1);
        let is_cancelled = active.transfer.is_cancelled();
        let mut app_err = None;
        *app.state.locked() = match &found {
            Ok(newest) => {
                *self.latest.locked() = Some(newest.clone());
                self.was_deleted.store(false, Ordering::Release);
                CheckState::Ok
            }
            Err(_) if is_cancelled => CheckState::Idle,
            Err(fault) => {
                app_err = Some(fault.clone());
                CheckState::Failed(fault.clone())
            }
        };
        self.stamp.fetch_add(1, Ordering::AcqRel);
        if is_cancelled {
            return active.end(JobEnd::Cancelled);
        }
        active.end(latest::ending(None, Some(found.as_ref().map(|newest| &newest.latest)), server::VERSION));
        self.toast_failure(app_err.or(list_err));
        if let Ok(newest) = &found {
            if let Some(bring) = &self.bring {
                bring.run(client, newest);
            } else if !newest.latest.is_newer_than(server::VERSION) && self.ready.locked().is_some() {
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
        }
    }

    /// Raises one failure toast for a manual check.
    fn toast_failure(&self, fault: Option<Fault>) {
        if self.is_manual
            && let Some(fault) = fault
        {
            self.refusals.toast(Toast::NotChecked, &[&language::cause(&fault)]);
        }
    }

    /// Fetches the homebrew table, or why it was not kept.
    fn table(&self, client: &mut dyn Download, checked: &Counter, job: &Transfer) -> Result<(), Fault> {
        let now = time::now();
        match fetch(self, client, job, now) {
            Ok(outcome) => {
                checked.set(now);
                self.is_new.fetch_or(outcome.is_new(), Ordering::AcqRel);
                self.state.log(outcome.note());
                Ok(())
            }
            Err(failure) => {
                // A cancelled check tells only how it ended.
                if !job.is_cancelled() {
                    self.state.log(failure.note());
                }
                Err(failure.fault())
            }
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
