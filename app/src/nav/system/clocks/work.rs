//! The network check and clock changes, each on a thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use server::clock::{self, Action, ntp, sntp};
use server::failure::Failure;
use server::lock::LockExt;
use server::platform::Worker;
use server::state::{Note, State};
use server::time::Zone;
use server::toast::Toast;

use super::drift_text;
use crate::app::App;
use crate::nav::Refusals;
use crate::platform::Platform;

/// Network time as a check found it.
#[derive(Clone, Copy)]
pub struct Found {
    pub sample: sntp::Sample,
    /// The system time when the reply came.
    pub system: i64,
    /// The zone the system time keeps, for a first check.
    pub zone: Zone,
}

/// Clears a running mark as its job ends.
struct Running(Arc<AtomicBool>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// What the page shares with its threads.
#[derive(Default)]
pub struct Work {
    is_checking: Arc<AtomicBool>,
    is_changing: Arc<AtomicBool>,
    found: Arc<Mutex<Option<Found>>>,
    /// A change ended; the clocks are read again.
    has_changed: Arc<AtomicBool>,
}

/// Asks the network; logs one line for how it went.
fn check(plat: &dyn Platform, state: &State) -> Option<Found> {
    let dns = plat.dns_servers();
    let target = sntp::Target { dns: &dns, host: sntp::HOST, ntp_port: ntp::PORT };
    let sample = sntp::check(plat, &target).map_err(|failure| state.log(failure.note())).ok()?;
    let system = plat.system_time() - sample.at.elapsed().as_millis() as i64;
    let settings = state.settings();
    let zone = settings.zone.unwrap_or_else(|| clock::guess_zone(system, sample.utc));
    let network = clock::local(sample.utc, zone);
    let checked = clock::time_of_day(network, settings.time, settings.language);
    state.log(Note::clock_checked(&checked, &drift_text(network - system)));
    Some(Found { sample, system, zone })
}

/// Reads fresh clocks, plans `action`, and applies the changes.
fn apply_change(
    plat: &dyn Platform,
    action: Action,
    network: Option<(sntp::Sample, Zone)>,
    state: &State,
    refusals: &Refusals,
) {
    let now = match plat.read_clocks() {
        Ok(now) => now,
        Err(error) => {
            refusals.because(Toast::NotChanged, Failure::of_io(&error));
            return state.log(Note::clock_read_failed(&error));
        }
    };
    let planned = Instant::now();
    let local = network.map(|(sample, zone)| clock::local(sample.utc + sample.at.elapsed().as_millis() as i64, zone));
    let Some(plan) = clock::plan(action, now, local) else { return };
    match plat.change_clocks(&plan.changes, planned) {
        Ok(()) => {
            let done = plan.after(planned.elapsed().as_millis() as i64);
            let settings = state.settings();
            state.log(done.note(settings.time, settings.language));
        }
        Err(failed) => state.log(Note::clock_change_failed(failed.call, &failed.error)),
    }
}

impl Work {
    pub fn is_checking(&self) -> bool {
        self.is_checking.load(Ordering::Acquire)
    }

    /// A check's result, since the last call.
    pub fn take_found(&self) -> Option<Found> {
        self.found.locked().take()
    }

    /// Whether a change ended since the last call.
    pub fn take_changed(&self) -> bool {
        self.has_changed.swap(false, Ordering::AcqRel)
    }

    /// Starts a check unless one runs.
    pub fn check(&self, app: &App) {
        if self.is_checking.swap(true, Ordering::AcqRel) {
            return;
        }
        let running = Running(self.is_checking.clone());
        let (plat, state, found) = (app.plat.clone(), app.state.clone(), self.found.clone());
        let job = move || {
            if let Some(result) = check(plat.as_ref(), &state) {
                *found.locked() = Some(result);
            }
            drop(running);
        };
        if let Err(error) = app.plat.spawn(Worker::ClockCheck, Box::new(job)) {
            app.state.log(Note::worker_not_started(Worker::ClockCheck.as_str(), &error));
            app.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
    }

    /// Carries out `action` off-thread, unless a change runs.
    pub fn change(&self, app: &App, action: Action, network: Option<(sntp::Sample, Zone)>) {
        if self.is_changing.swap(true, Ordering::AcqRel) {
            return;
        }
        let running = Running(self.is_changing.clone());
        let (plat, state, refusals) = (app.plat.clone(), app.state.clone(), app.refusals.clone());
        let changed = self.has_changed.clone();
        let job = move || {
            apply_change(plat.as_ref(), action, network, &state, &refusals);
            changed.store(true, Ordering::Release);
            drop(running);
        };
        if let Err(error) = app.plat.spawn(Worker::ClockChange, Box::new(job)) {
            app.state.log(Note::worker_not_started(Worker::ClockChange.as_str(), &error));
            app.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
    }
}
