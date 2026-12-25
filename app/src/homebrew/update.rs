//! The app's downloaded release: installed by choice, or at once.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use server::config::{Check, Question};
use server::failure::Fault;
use server::homebrew::check::Failure;
use server::homebrew::fetch::Trust;
use server::homebrew::latest::Newest;
use server::homebrew::update::{self as release, PACKAGE_FILE, PACKAGE_NAME, Ready, declined};
use server::lock::LockExt;
use server::platform::Worker;
use server::state::{Note, Transfer};
use server::toast::Toast;

use super::claim::Claim;
use super::{Kept, WriteGuard};
use crate::app::App;

/// A release found, and why its download last failed.
struct Found {
    newest: Newest,
    fault: Option<Fault>,
}

/// The newest release found, shared with the checks' thread.
#[derive(Clone, Default)]
pub(super) struct Latest(Arc<Mutex<Option<Found>>>);

impl Latest {
    pub(super) fn get(&self) -> Option<Newest> {
        self.0.locked().as_ref().map(|found| found.newest.clone())
    }

    /// Takes a check's answer, which ends an older failure.
    pub(super) fn set(&self, newest: Newest) {
        *self.0.locked() = Some(Found { newest, fault: None });
    }

    /// Notes how the download of `version` stands.
    pub(super) fn note(&self, version: &str, fault: Option<Fault>) {
        if let Some(found) = self.0.locked().as_mut().filter(|found| found.newest.latest.version == version) {
            found.fault = fault;
        }
    }

    fn fault(&self, version: &str) -> Option<Fault> {
        self.0.locked().as_ref().filter(|found| found.newest.latest.version == version)?.fault.clone()
    }
}

impl App {
    /// Whether the app runs as a title that replaces itself.
    pub fn can_update(&self) -> bool {
        self.plat.own_title().is_some() && self.plat.replaces_itself()
    }

    /// Whether the release installs, or waits to.
    pub fn is_installing_update(&self) -> bool {
        let is_it = |transfer: &Arc<Transfer>| transfer.job().package() == Some(PACKAGE_NAME);
        self.state.with_transfers(|list| list.iter().any(is_it))
    }

    /// The downloaded release, unless it installs already.
    pub fn update_to_install(&self) -> Option<Ready> {
        self.homebrew.ready().filter(|_| !self.is_installing_update())
    }

    /// The downloaded release and cached metadata, unless installing.
    pub fn kept_to_install(&self) -> Option<Kept> {
        self.homebrew.kept().filter(|_| !self.is_installing_update())
    }

    /// The downloading version and progress percentage.
    pub fn downloading_update(&self) -> Option<(String, u8)> {
        let version = self.homebrew.downloading()?;
        let job = release::job(&version);
        let percent = self.state.with_transfers(|list| {
            let transfer = list.iter().find(|transfer| transfer.job() == &job)?;
            let total = transfer.total();
            Some(transfer.done().saturating_mul(100).checked_div(total).unwrap_or(0).min(100) as u8)
        });
        Some((version, percent.unwrap_or(0)))
    }

    /// Why the last download of `version` failed.
    pub fn download_fault(&self, version: &str) -> Option<Fault> {
        self.homebrew.latest.fault(version)
    }

    /// Downloads the newer release found by a check.
    pub fn download_update(&self) {
        let homebrew = &self.homebrew;
        if homebrew.is_busy(Check::App) || !self.can_update() {
            return;
        }
        let Some(newest) = homebrew.missing() else { return };
        if !homebrew.has_wifi.load(Ordering::Relaxed) {
            let fault = Failure::NoWifi.fault();
            self.state.log(Note::update_download_failed(&newest.latest.version, fault.clone()));
            self.refusals.because(Toast::NotStarted, fault);
            return;
        }
        let Some(claim) = Claim::take(homebrew, Check::App) else { return };
        let bring = self.bring_handles(self.run_handles(true));
        let started = self.plat.spawn(
            Worker::UpdateCheck,
            Box::new(move || {
                let _claim = claim;
                let mut downloads = bring.shared.plat.downloads(Trust::Proven);
                bring.run(downloads.as_mut(), &newest);
            }),
        );
        if let Err(error) = started {
            self.state.log(Note::worker_not_started(Worker::UpdateCheck.as_str(), &error));
            self.refusals.because(Toast::NotStarted, &error);
        }
    }

    /// Drops the kept release once its install succeeded.
    pub fn clear_installed_update(&self) {
        let installed =
            self.state.finished_installs().into_iter().any(|install| install.name == PACKAGE_NAME && install.is_ok());
        if installed && self.homebrew.has_ready() {
            self.homebrew.forget_ready();
        }
    }

    /// Removes the downloaded release off the screen thread.
    pub fn delete_update(&self) {
        if self.is_installing_update() {
            return;
        }
        let turn = self.homebrew.clear_ready();
        let writing = WriteGuard::enter(&self.homebrew.writes);
        let sd = self.sd.clone();
        let (io, ready_turn) = (self.homebrew.update_io.clone(), self.homebrew.ready_turn.clone());
        let job = move || {
            let _writing = writing;
            let _io = io.locked();
            if ready_turn.load(Ordering::Acquire) == turn {
                release::discard(sd.as_ref());
            }
        };
        if let Err(error) = self.plat.spawn(Worker::Keep, Box::new(job)) {
            self.state.log(Note::worker_not_started(Worker::Keep.as_str(), &error));
        }
    }

    /// Remembers off-thread that `version` was answered Not now.
    pub fn decline_update(&self, version: &str) {
        let Some(turn) = self.homebrew.decline(version) else {
            return;
        };
        let writing = WriteGuard::enter(&self.homebrew.writes);
        let (sd, state, version) = (self.sd.clone(), self.state.clone(), version.to_string());
        let (io, ready_turn) = (self.homebrew.update_io.clone(), self.homebrew.ready_turn.clone());
        let job = move || {
            let _writing = writing;
            let _io = io.locked();
            if ready_turn.load(Ordering::Acquire) == turn {
                let kept = declined::keep(sd.as_ref(), &version);
                state.log_err(kept, |cause| Note::create_failed(declined::DECLINED_FILE, cause));
            }
        };
        if let Err(error) = self.plat.spawn(Worker::Keep, Box::new(job)) {
            self.state.log(Note::worker_not_started(Worker::Keep.as_str(), &error));
        }
    }

    /// Queues the downloaded release off-thread; logs why it cannot.
    pub fn install_update(&self) {
        let Some(ready) = self.homebrew.ready() else { return };
        if self.is_installing_update() {
            self.state.log(Note::install_already_queued(PACKAGE_NAME));
            return;
        }
        let (open, state) = (self.installer_opener(), self.state.clone());
        let started = self.plat.spawn(
            Worker::Lane,
            Box::new(move || {
                let is_queued = state
                    .with_transfers(|list| list.iter().any(|transfer| transfer.job().package() == Some(PACKAGE_NAME)));
                if is_queued {
                    state.log(Note::install_already_queued(PACKAGE_NAME));
                    return;
                }
                let queued = open().map_err(Fault::from).and_then(|installer| {
                    installer.install_release(PACKAGE_FILE, PACKAGE_NAME, &ready.line, &ready.signature)
                });
                if let Err(fault) = queued {
                    state.log(Note::install_refused(PACKAGE_NAME, fault));
                }
            }),
        );
        if let Err(error) = started {
            let fault = Fault::of_io(&error);
            self.state.log(Note::install_refused(PACKAGE_NAME, fault.clone()));
            self.refusals.because(Toast::NotStarted, fault);
        }
    }

    /// Installs at once, as set, once no other work writes.
    pub fn install_when_free(&self) {
        let homebrew = &self.homebrew;
        let is_due = self.state.settings().app_check.installs()
            && !homebrew.is_running()
            && homebrew.ready().is_some()
            && !self.is_asking(Question::AppCheck);
        if is_due && !self.state.is_writing() && !homebrew.is_install_asked.swap(true, Ordering::AcqRel) {
            self.install_update();
        }
    }
}
