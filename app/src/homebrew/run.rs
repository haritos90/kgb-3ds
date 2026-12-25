//! Runs the update checks and downloads on their worker thread.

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
use server::platform::{Fs, System, Worker};
use server::signature::{Key, Keys};
use server::state::{Active, Counter, Job, JobEnd, Kind, Note, Reach, State, Subject, Transfer};
use server::time;
use server::toast::Toast;

use super::update::failure_of;
use super::{Brought, CheckState, Homebrew, Kept, Library, name};
use crate::language;
use crate::nav::Refusals;
use crate::platform::{Download, Platform};

/// Holds one check's work; dropped, others may start it.
pub(super) struct Claim {
    is_busy: Arc<AtomicBool>,
    state: Arc<Mutex<CheckState>>,
    stamp: Arc<AtomicU32>,
}

impl Claim {
    /// Claims `check`; none while a worker has it.
    pub(super) fn take(homebrew: &Homebrew, check: Check) -> Option<Claim> {
        let track = homebrew.track(check);
        (!track.is_busy.swap(true, Ordering::AcqRel)).then(|| Claim {
            is_busy: track.is_busy.clone(),
            state: track.state.clone(),
            stamp: homebrew.stamp.clone(),
        })
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut state = self.state.locked();
        // It never ran, or broke off.
        if matches!(*state, CheckState::Running) {
            *state = CheckState::Idle;
        }
        drop(state);
        self.is_busy.store(false, Ordering::Release);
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

/// A check and its state, apart from its claim.
type Live = (Check, Arc<Mutex<CheckState>>);

/// One claimed check and its shared state.
pub(super) struct JobCheck {
    check: Check,
    checked: Arc<Counter>,
    pub(super) state: Arc<Mutex<CheckState>>,
    has_run: Arc<AtomicBool>,
    _claim: Claim,
}

impl JobCheck {
    /// Claims `check` and marks it running; none while it runs.
    pub(super) fn claim(homebrew: &Homebrew, check: Check) -> Option<JobCheck> {
        let claim = Claim::take(homebrew, check)?;
        let track = homebrew.track(check);
        *track.state.locked() = CheckState::Running;
        homebrew.bump();
        let (checked, state, has_run) = (track.checked.clone(), track.state.clone(), track.has_run.clone());
        Some(JobCheck { check, checked, state, has_run, _claim: claim })
    }

    fn live(&self) -> Live {
        (self.check, self.state.clone())
    }
}

/// What every run shares.
#[derive(Clone)]
pub(super) struct Shared {
    pub(super) plat: Arc<dyn Platform>,
    pub(super) sd: Arc<dyn Fs>,
    pub(super) state: Arc<State>,
    pub(super) keys: Keys,
    pub(super) has_wifi: bool,
    pub(super) is_manual: bool,
    /// Its notice stands; another would cover it.
    pub(super) is_told: bool,
    pub(super) refusals: Refusals,
    pub(super) stamp: Arc<AtomicU32>,
}

impl Shared {
    fn bump(&self) {
        self.stamp.fetch_add(1, Ordering::AcqRel);
    }

    /// Runs `work` on a worker; a refusal fails `checks`.
    fn spawn(&mut self, checks: &[Live], work: Box<dyn FnOnce() + Send>) {
        let Err(error) = self.plat.spawn(Worker::UpdateCheck, work) else { return };
        self.state.log(Note::worker_not_started(Worker::UpdateCheck.as_str(), &error));
        self.fail(checks, &Fault::of_io(&error));
    }

    /// Fails `checks` by hand for `fault`; tells the first.
    fn fail(&mut self, checks: &[Live], fault: &Fault) {
        if self.is_manual {
            checks.iter().for_each(|(_, state)| *state.locked() = CheckState::Failed(fault.clone()));
            if let Some((check, _)) = checks.first() {
                self.tell_failure(*check, fault);
            }
            self.bump();
        }
    }

    /// Raises the one notice of a run by hand.
    fn tell(&mut self, toast: Toast, values: &[&str]) {
        if self.is_manual && !std::mem::replace(&mut self.is_told, true) {
            self.refusals.toast(toast, values);
        }
    }

    fn tell_failure(&mut self, check: Check, fault: &Fault) {
        self.tell(Toast::NotChecked, &[&name(check), &fault.cause(language::current())]);
    }
}

/// Opens a job for `check`, of `steps`.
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
        client.get(url, &|| job.is_cancelled(), &mut |body| check::read_at_most(body, most))?
    };
    latest::newest(key, &mut read)
}

/// Shared handles for bringing a release onto the card.
pub(super) struct Bring {
    pub(super) shared: Shared,
    pub(super) ready: Arc<Mutex<Option<Kept>>>,
    pub(super) declined: Arc<Mutex<Option<String>>>,
    pub(super) ready_turn: Arc<AtomicU32>,
    pub(super) update_io: Arc<Mutex<()>>,
    pub(super) downloading: Arc<Mutex<Option<String>>>,
    pub(super) manual_ask: Arc<AtomicBool>,
    pub(super) is_install_asked: Arc<AtomicBool>,
}

impl Bring {
    /// Whether `newest` is news and not on the card.
    fn is_missing(&self, newest: &Newest) -> bool {
        let has_it = self.ready.locked().as_ref().is_some_and(|kept| kept.ready.version == newest.latest.version);
        newest.latest.is_newer_than(server::VERSION) && !has_it
    }

    /// Downloads `newest` onto the card and updates the kept state.
    pub(super) fn run(&self, client: &mut dyn Download, newest: &Newest) {
        let (sd, state) = (self.shared.sd.as_ref(), &self.shared.state);
        let _io = self.update_io.locked();
        let had = self.ready.locked().as_ref().map(|kept| kept.ready.version.clone());
        if had.is_none() && sd.stat(release::UPDATE_DIR).is_ok() {
            release::discard(sd);
        }
        let is_missing = self.is_missing(newest);
        let guard = is_missing.then(|| {
            *self.downloading.locked() = Some(newest.latest.version.clone());
            self.shared.bump();
            DownloadingGuard { downloading: self.downloading.clone(), stamp: self.shared.stamp.clone() }
        });
        let mut get = |job: &Transfer, url: &str, take: &mut Take<'_>| client.get(url, &|| job.is_cancelled(), take)?;
        let system: &dyn System = self.shared.plat.as_ref();
        let key = &self.shared.keys.release;
        let brought = release::bring(system, state, sd, key, server::VERSION, newest, &mut get);
        drop(guard);
        let kept = brought.as_ref().map(|ready| Kept::read(sd, ready.clone()));
        let disk_declined = kept.as_ref().and_then(|_| declined::read(sd));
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
            let saved = declined::keep(sd, &version);
            state.log_err(saved, |cause| Note::create_failed(declined::DECLINED_FILE, cause));
        }
        match brought {
            // A download by hand asks instead of auto-installing.
            Some(ready) if self.shared.is_manual => {
                self.is_install_asked.store(true, Ordering::Release);
                if had.as_deref() != Some(ready.version.as_str()) {
                    self.manual_ask.store(true, Ordering::Release);
                }
            }
            None if self.shared.is_manual && is_missing => {
                let version = &newest.latest.version;
                failure_of(state, version).inspect(|fault| self.tell_failure(version, fault));
            }
            _ => {}
        }
        self.shared.bump();
    }

    /// Tells why a download of `version` by hand failed.
    pub(super) fn tell_failure(&self, version: &str, fault: &Fault) {
        self.shared.refusals.toast(Toast::UpdateNotDownloaded, &[version, &fault.cause(language::current())]);
    }

    /// Drops the kept release: it is no longer newer.
    fn discard_ready(&self) {
        let _io = self.update_io.locked();
        release::discard(self.shared.sd.as_ref());
        let mut ready = self.ready.locked();
        let mut declined = self.declined.locked();
        *ready = None;
        *declined = None;
        self.ready_turn.fetch_add(1, Ordering::AcqRel);
        drop((declined, ready));
        self.shared.bump();
    }
}

/// The app's own check, and the download that may follow.
pub(super) struct AppRun {
    pub(super) job: JobCheck,
    pub(super) latest: Arc<Mutex<Option<Newest>>>,
    /// Whether a newer release is downloaded at once.
    pub(super) downloads: bool,
    pub(super) bring: Bring,
    /// The tables' checks, once the app's has its answer.
    pub(super) next: Option<TablesRun>,
}

impl AppRun {
    pub(super) fn start(self) {
        let mut shared = self.bring.shared.clone();
        let tables = self.next.iter().flat_map(TablesRun::live);
        let checks: Vec<_> = [self.job.live()].into_iter().chain(tables).collect();
        shared.spawn(&checks, Box::new(move || self.run()));
    }

    fn run(mut self) {
        let next = self.next.take();
        let plat = self.bring.shared.plat.clone();
        let mut downloads = plat.downloads(Trust::Proven);
        let found = self.check(downloads.as_mut());
        if let Some(newest) = found.as_ref().filter(|newest| self.downloads && self.bring.is_missing(newest)) {
            self.bring.shared.tell(Toast::UpdateFound, &[&newest.latest.version]);
        }
        if let Some(mut tables) = next {
            tables.shared.is_told = self.bring.shared.is_told;
            tables.start();
        }
        if let Some(newest) = found {
            self.follow(downloads.as_mut(), &newest);
        }
    }

    /// Reads the newest release; none when it could not.
    fn check(&mut self, client: &mut dyn Download) -> Option<Newest> {
        let shared = &self.bring.shared;
        if !shared.has_wifi {
            shared.state.log(latest::failure_note(&Failure::NoWifi));
            let checks = [self.job.live()];
            self.bring.shared.fail(&checks, &Failure::NoWifi.fault());
            return None;
        }
        let active = begin_row(&shared.state, Check::App, 1);
        let found = self.newest(client, &active.transfer);
        active.transfer.add(1);
        let is_cancelled = active.transfer.is_cancelled();
        *self.job.state.locked() = match &found {
            Ok(newest) => {
                *self.latest.locked() = Some(newest.clone());
                CheckState::Ok
            }
            Err(_) if is_cancelled => CheckState::Idle,
            Err(fault) => CheckState::Failed(fault.clone()),
        };
        shared.bump();
        if is_cancelled {
            active.end(JobEnd::Cancelled);
            return None;
        }
        active.end(latest::ending(found.as_ref().map(|newest| &newest.latest), server::VERSION));
        found.inspect_err(|fault| self.bring.shared.tell_failure(Check::App, fault)).ok()
    }

    /// Brings `newest` if set to, or drops an outdated one.
    fn follow(&self, client: &mut dyn Download, newest: &Newest) {
        if self.downloads {
            self.bring.run(client, newest);
        } else if !newest.latest.is_newer_than(server::VERSION) && self.bring.ready.locked().is_some() {
            self.bring.discard_ready();
        }
    }

    /// Reads the app's newest version and keeps when.
    fn newest(&self, client: &mut dyn Download, job: &Transfer) -> Result<Newest, Fault> {
        let (shared, now) = (&self.bring.shared, time::now());
        match newest(&shared.keys.release, client, job) {
            Ok(newest) => {
                self.job.checked.set(now);
                // A lost time only checks again sooner.
                latest::keep_checked(shared.sd.as_ref(), now).ok();
                shared.state.log(newest.latest.note(server::VERSION));
                Ok(newest)
            }
            Err(failure) => {
                if !job.is_cancelled() {
                    shared.state.log(latest::failure_note(&failure));
                }
                Err(failure.fault())
            }
        }
    }
}

/// The tables' due checks, one after the other.
pub(super) struct TablesRun {
    pub(super) shared: Shared,
    pub(super) due: Vec<JobCheck>,
    pub(super) brought: Arc<Brought>,
    pub(super) library: Library,
}

impl TablesRun {
    fn live(&self) -> impl Iterator<Item = Live> {
        self.due.iter().map(JobCheck::live)
    }

    pub(super) fn start(self) {
        let (mut shared, checks) = (self.shared.clone(), self.live().collect::<Vec<_>>());
        shared.spawn(&checks, Box::new(move || self.run()));
    }

    /// Runs and logs each due check, each its own row.
    fn run(mut self) {
        if !self.shared.has_wifi && !self.has_import() {
            return self.stay_offline();
        }
        let due = std::mem::take(&mut self.due);
        due.iter().for_each(|job| job.has_run.store(true, Ordering::Relaxed));
        let steps = |check| if check == Check::Games { games::STEPS } else { 1 };
        let rows: Vec<_> = due.iter().map(|job| begin_row(&self.shared.state, job.check, steps(job.check))).collect();
        let plat = self.shared.plat.clone();
        let mut client = plat.downloads(Trust::Public);
        for (job, active) in due.into_iter().zip(rows) {
            if let Some(fault) = self.table(&job, client.as_mut(), active) {
                self.shared.tell_failure(job.check, &fault);
            }
        }
    }

    /// Whether a table waits on the card.
    fn has_import(&self) -> bool {
        check::has_import(self.shared.sd.as_ref()) || games::has_import(self.shared.sd.as_ref())
    }

    /// Ends the due checks without a row each.
    fn stay_offline(&mut self) {
        let checks: Vec<_> = self.live().collect();
        checks.iter().for_each(|(check, _)| self.shared.state.log(failure_note(*check)(&Failure::NoWifi)));
        self.shared.fail(&checks, &Failure::NoWifi.fault());
    }

    /// Checks one table as the row `active`; why it failed.
    fn table(&self, due: &JobCheck, client: &mut dyn Download, active: Active) -> Option<Fault> {
        let (now, job) = (time::now(), active.transfer.clone());
        let mut get = |url: &str, take: &mut Take<'_>| {
            if !self.shared.has_wifi {
                return Err(Failure::NoWifi);
            }
            client.get(url, &|| job.is_cancelled(), take)?
        };
        let (sd, warn) = (self.shared.sd.as_ref(), &mut |note| self.shared.state.log(note));
        let (kept, note): (_, fn(Outcome) -> Note) = if due.check == Check::Games {
            (games::check(sd, now, &self.shared.keys.games, &FLOOR, &mut get, &job, warn), games::note)
        } else {
            (check::check(sd, now, &self.shared.keys.table, &FLOOR, &mut get, warn), check::note)
        };
        let kept = kept.map(|outcome| {
            due.checked.set(now);
            if due.check == Check::Games {
                self.library.follow(outcome.count(), outcome.is_new());
            } else {
                self.brought.has_table.fetch_or(outcome.is_new(), Ordering::AcqRel);
            }
            self.shared.state.log(note(outcome));
        });
        if due.check == Check::List && kept.is_ok() {
            self.bring_icons(&mut get, &job);
        }
        let failed = settle(&self.shared.state, active, &due.state, kept, failure_note(due.check));
        self.shared.bump();
        failed
    }

    /// Fetches the icons the kept table names, if others.
    fn bring_icons(&self, get: &mut Get<'_>, job: &Transfer) {
        match icons::follow(self.shared.sd.as_ref(), &self.shared.keys.table, get) {
            Ok(Some(icons)) => self.brought.icons.set(icons),
            // The table stands without them.
            Err(failure) if !job.is_cancelled() => self.shared.state.log(icons::failure_note(&failure)),
            Ok(None) | Err(_) => {}
        }
    }
}
