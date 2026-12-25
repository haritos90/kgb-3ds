//! A claimed check: its job, state and notices.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use server::config::Check;
use server::failure::Fault;
use server::games::check::STEPS;
use server::homebrew::check::Failure;
use server::lock::LockExt;
use server::platform::Fs;
use server::signature::Keys;
use server::state::{Active, Counter, Job, JobEnd, Kind, Note, Reach, State, Subject};
use server::toast::Toast;

use super::{CheckState, Homebrew, name};
use crate::language;
use crate::nav::Refusals;
use crate::platform::Platform;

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

/// A claimed check, its listed job and its shared state.
pub(super) struct JobCheck {
    pub(super) check: Check,
    pub(super) checked: Arc<Counter>,
    pub(super) state: Arc<Mutex<CheckState>>,
    pub(super) has_run: Arc<AtomicBool>,
    /// Its job, listed from the start; offline it has none.
    pub(super) row: Option<Active>,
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
        Some(JobCheck { check, checked, state, has_run, row: None, _claim: claim })
    }

    /// Lists its job of `steps`, for a cancel to find.
    pub(super) fn list(&mut self, state: &Arc<State>, steps: u64) {
        self.row = Some(begin_row(state, self.check, steps));
    }

    /// Its listed job, or one listed now.
    pub(super) fn take_row(&mut self, state: &Arc<State>) -> Active {
        self.row.take().unwrap_or_else(|| begin_row(state, self.check, steps(self.check)))
    }

    /// Whether it was cancelled, or the app closes.
    pub(super) fn is_over(&self, state: &State) -> bool {
        state.is_closing() || self.row.as_ref().is_some_and(|row| row.transfer.is_cancelled())
    }

    /// Ends it before it did anything.
    pub(super) fn cancel(mut self) {
        self.row.take().into_iter().for_each(|row| row.end(JobEnd::Cancelled));
    }

    /// Ends it for `fault` before it did anything.
    pub(super) fn fail(mut self, shared: &Shared, fault: &Fault) {
        self.row.take().into_iter().for_each(|row| row.end(JobEnd::Failed(fault.clone())));
        // A start's keeps what the page said before.
        if shared.is_manual {
            *self.state.locked() = CheckState::Failed(fault.clone());
            shared.tell_failure(self.check, fault);
        }
    }

    /// Ends the row `active` as `result` says; why it failed.
    pub(super) fn settle(
        &self,
        shared: &Shared,
        active: Active,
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
                shared.state.log(note(&failure));
                let fault = failure.fault();
                (CheckState::Failed(fault.clone()), JobEnd::Failed(fault.clone()), Some(fault))
            }
        };
        *self.state.locked() = now;
        active.end(end);
        shared.bump();
        failed
    }
}

/// Opens a job for `check`, of `steps`.
fn begin_row(state: &Arc<State>, check: Check, steps: u64) -> Active {
    let active = state.begin(Job::new(Kind::Check, Subject::Check(check)), steps, Reach::Anywhere);
    active.transfer.set_counts_items(true);
    active
}

/// How many steps the job of `check` counts.
pub(super) fn steps(check: Check) -> u64 {
    if check == Check::Games { STEPS } else { 1 }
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
    /// A notice of this run was raised.
    pub(super) is_told: Arc<AtomicBool>,
    pub(super) refusals: Refusals,
    pub(super) stamp: Arc<AtomicU32>,
}

impl Shared {
    pub(super) fn bump(&self) {
        self.stamp.fetch_add(1, Ordering::AcqRel);
    }

    /// Raises a notice of a run by hand.
    pub(super) fn tell(&self, toast: Toast, values: &[&str]) {
        if self.is_manual {
            self.is_told.store(true, Ordering::Release);
            self.refusals.toast(toast, values);
        }
    }

    /// Tells why `check` failed; a table's covers no other notice.
    pub(super) fn tell_failure(&self, check: Check, fault: &Fault) {
        if check == Check::App || !self.is_told.load(Ordering::Acquire) {
            self.tell(Toast::NotChecked, &[&name(check), &fault.cause(language::current())]);
        }
    }
}
