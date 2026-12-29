//! Runs the update checks and downloads on their worker thread.

use std::io;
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
use server::platform::{System, Worker};
use server::signature::Key;
use server::state::{JobEnd, Note, Transfer};
use server::store::catalog::sync::WebFetcher;
use server::time;
use server::toast::Toast;

use super::claim::{JobCheck, Shared};
use super::tables::{Order, Tables, Work};
use super::update::Latest;
use super::{Brought, CheckState, Kept, Library};
use crate::language;
use crate::nav::store_platforms as platforms;
use crate::platform::Download;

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
    pub(super) latest: Latest,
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
        let version = &newest.latest.version;
        let guard = is_missing.then(|| {
            self.latest.note(version, None);
            *self.downloading.locked() = Some(version.clone());
            self.shared.bump();
            DownloadingGuard { downloading: self.downloading.clone(), stamp: self.shared.stamp.clone() }
        });
        let mut get = |job: &Transfer, url: &str, take: &mut Take<'_>| client.get(url, &|| job.is_cancelled(), take)?;
        let system: &dyn System = self.shared.plat.as_ref();
        let key = &self.shared.keys.release;
        let brought = release::bring(system, state, sd, key, server::VERSION, newest, &mut get);
        let (brought, fault) = brought.map_or_else(|fault| (None, Some(fault)), |ready| (ready, None));
        self.latest.note(version, fault.clone());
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
            None if self.shared.is_manual => {
                fault.inspect(|fault| self.tell_failure(version, fault));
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
    /// Whether a newer release is downloaded at once.
    pub(super) downloads: bool,
    pub(super) bring: Bring,
    /// Their orders wait for the app's answer.
    pub(super) tables: Tables,
}

impl AppRun {
    pub(super) fn start(self) {
        let plat = self.bring.shared.plat.clone();
        // A refused thread leaves the run here, to end it.
        let kept = Arc::new(Mutex::new(Some(self)));
        let work = {
            let kept = kept.clone();
            move || {
                let run = kept.locked().take();
                run.into_iter().for_each(AppRun::run);
            }
        };
        if let Err(error) = plat.spawn(Worker::UpdateCheck, Box::new(work)) {
            let run = kept.locked().take();
            run.into_iter().for_each(|run| run.refuse(&error));
        }
    }

    /// Fails the app's check and the tables', without a thread.
    fn refuse(self, error: &io::Error) {
        let (shared, fault) = (&self.bring.shared, Fault::of_io(error));
        shared.state.log(Note::worker_not_started(Worker::UpdateCheck.as_str(), error));
        self.job.fail(shared, &fault);
        self.tables.refuse(&fault);
    }

    fn run(mut self) {
        let plat = self.bring.shared.plat.clone();
        let mut client = plat.downloads(Trust::Proven);
        let found = self.check(client.as_mut());
        if let Some(newest) = found.as_ref().filter(|newest| self.downloads && self.bring.is_missing(newest)) {
            self.bring.shared.tell(Toast::UpdateFound, &[&newest.latest.version]);
        }
        self.tables.start();
        if let Some(newest) = found {
            self.follow(client.as_mut(), &newest);
        }
    }

    /// Reads the newest release; none when it could not.
    fn check(&mut self, client: &mut dyn Download) -> Option<Newest> {
        let shared = &self.bring.shared;
        let Some(active) = self.job.row.take() else {
            let fault = Failure::NoWifi.fault();
            shared.state.log(latest::failure_note(&Failure::NoWifi));
            if shared.is_manual {
                *self.job.state.locked() = CheckState::Failed(fault.clone());
                shared.bump();
            }
            shared.tell_failure(Check::App, &fault);
            return None;
        };
        let is_over = active.transfer.is_cancelled() || shared.state.is_closing();
        let found = if is_over { Err(Fault::cancelled()) } else { self.newest(client, &active.transfer) };
        active.transfer.add(1);
        let is_cancelled = is_over || active.transfer.is_cancelled();
        *self.job.state.locked() = match &found {
            Ok(newest) => {
                self.bring.latest.set(newest.clone());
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
        found.inspect_err(|fault| shared.tell_failure(Check::App, fault)).ok()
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

/// Does the tables' orders, on their worker.
#[derive(Clone)]
pub(super) struct TablesRun {
    pub(super) brought: Arc<Brought>,
    pub(super) library: Library,
}

impl TablesRun {
    pub(super) fn work(&self, order: Order) {
        let Order { job, work, shared } = order;
        match work {
            _ if job.is_over(&shared.state) => job.cancel(),
            Work::Check => self.check(job, &shared),
            Work::Index { was } => self.index(job, &shared, was),
        }
    }

    /// Whether the table waits on the card.
    fn has_import(shared: &Shared, check: Check) -> bool {
        let has_import = if check == Check::Games { games::has_import } else { check::has_import };
        has_import(shared.sd.as_ref())
    }

    /// Checks one table and tells its failure.
    fn check(&self, mut job: JobCheck, shared: &Shared) {
        if !shared.has_wifi && !TablesRun::has_import(shared, job.check) {
            shared.state.log(failure_note(job.check)(&Failure::NoWifi));
            return job.fail(shared, &Failure::NoWifi.fault());
        }
        job.has_run.store(true, Ordering::Relaxed);
        let active = job.take_row(&shared.state);
        let kept = self.table(&job, shared, &active.transfer).map(|()| CheckState::Ok);
        if let Some(fault) = job.settle(shared, active, kept, failure_note(job.check)) {
            shared.tell_failure(job.check, &fault);
        }
    }

    /// Brings one table as the row `row`.
    fn table(&self, job: &JobCheck, shared: &Shared, row: &Arc<Transfer>) -> Result<(), Failure> {
        let (now, state, sd) = (time::now(), &shared.state, shared.sd.as_ref());
        let mut client = shared.plat.downloads(Trust::Public);
        let mut get = |url: &str, take: &mut Take<'_>| {
            if !shared.has_wifi {
                return Err(Failure::NoWifi);
            }
            client.get(url, &|| row.is_cancelled(), take)?
        };
        let warn = &mut |note| state.log(note);
        let (kept, note): (_, fn(Outcome) -> Note) = if job.check == Check::Games {
            (games::check(sd, now, &shared.keys.games, &FLOOR, &mut get, row, warn), games::note)
        } else {
            (check::check(sd, now, &shared.keys.table, &FLOOR, &mut get, warn), check::note)
        };
        let outcome = kept?;
        job.checked.set(now);
        if job.check == Check::Games {
            self.library.follow(outcome.count(), outcome.is_new());
        } else if outcome.is_new() {
            self.brought.note_table();
        }
        state.log(note(outcome));
        if job.check == Check::List {
            self.bring_icons(shared, &mut get, row);
        } else if job.check == Check::Games && shared.has_wifi && !row.is_cancelled() && !state.is_closing() {
            TablesRun::refresh_store_indexes(shared, &|| row.is_cancelled() || state.is_closing());
        }
        Ok(())
    }

    /// Refreshes signed Store indexes without preloading platform tables.
    #[optimize(size)]
    #[inline(never)]
    fn refresh_store_indexes(shared: &Shared, stop: &dyn Fn() -> bool) {
        let sync = platforms::store_sync();
        let web = WebFetcher::from_system(shared.plat.as_ref());
        if sync.refresh_signed_indexes(shared.sd.as_ref(), &web, stop) {
            platforms::bump_catalog_refresh_turn();
        }
    }

    /// Fetches the icons the kept table names, if others.
    fn bring_icons(&self, shared: &Shared, get: &mut Get<'_>, row: &Transfer) {
        match icons::follow(shared.sd.as_ref(), &shared.keys.table, get) {
            Ok(Some(icons)) => self.brought.icons.set(icons),
            // The table stands without them.
            Err(failure) if !row.is_cancelled() => shared.state.log(icons::failure_note(&failure)),
            Ok(None) | Err(_) => {}
        }
    }

    /// Indexes the kept games, which checks nothing.
    fn index(&self, mut job: JobCheck, shared: &Shared, was: CheckState) {
        let active = job.take_row(&shared.state);
        let made = games::reindex(shared.sd.as_ref(), &active.transfer).map(|games| self.library.follow(games, true));
        if made.is_err() && !active.transfer.is_cancelled() {
            self.library.give_up();
        }
        job.settle(shared, active, made.map(|()| was), games::failure_note);
    }
}

/// How a failure of `check` reads in the log.
fn failure_note(check: Check) -> fn(&Failure) -> Note {
    if check == Check::Games { games::failure_note } else { check::failure_note }
}
