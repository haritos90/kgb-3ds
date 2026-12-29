//! Off-thread check and batch update workers for core templates.

use std::io;
use std::sync::Arc;

use server::failure::{Failure, Fault};
use server::install::Installer;
use server::lock::LockExt;
use server::platform::Media;
use server::state::{Job, JobEnd, Kind, Reach, Subject};
use server::time;
use server::toast::Toast;
use server::wrap::install::{GameOutcome, rgb565_to_rgb888};
use server::wrap::manifest::Manifest;
use server::wrap::sync::jobs::{CoreSource, CoreUpdateOptions, CoreUpdateReport, run_core_updates};
use server::wrap::sync::{CoreSync, SyncError, WebCoreFetcher};
use server::wrap::updates::InstalledWrapper;
use ui::Label;

use super::{CoreState, Inner};
use crate::language;
use crate::nav::Refusals;

#[optimize(size)]
pub(super) fn restore_idle_state(inner: &Inner) {
    let mut live = inner.live.locked();
    live.state = if live.manifest.is_some() { CoreState::Ok } else { CoreState::Idle };
    drop(live);
    inner.bump();
}

#[optimize(size)]
pub(super) fn tell_check_failed(refusals: &Refusals, fault: &Fault) {
    let name = language::string(Label::MenuCheckCores);
    refusals.toast(Toast::NotChecked, &[&name, &fault.cause(language::current())]);
}

#[expect(clippy::too_many_arguments, reason = "worker task borrows console handles and check state")]
#[inline(never)]
#[optimize(size)]
pub(super) fn run_check_worker(
    sd: &dyn server::platform::Fs,
    plat: &dyn crate::platform::Platform,
    state: &Arc<server::state::State>,
    refusals: &Refusals,
    inner: &Inner,
    sync: &CoreSync,
    base_url: &str,
    job_name: String,
    notify_failure: bool,
) {
    let job = Job::new(Kind::Check, Subject::Title(job_name));
    let active = state.begin(job, 1, Reach::Anywhere);
    if active.transfer.is_cancelled() || state.is_closing() {
        restore_idle_state(inner);
        active.end(JobEnd::Cancelled);
        return;
    }
    let fetched = {
        let fetcher = WebCoreFetcher::new(plat);
        sync.refresh_manifest_for_job(sd, &fetcher, &active.transfer, state)
    };
    active.transfer.add(1);
    let is_cancelled =
        active.transfer.is_cancelled() || state.is_closing() || matches!(fetched, Err(SyncError::Cancelled));
    if is_cancelled {
        restore_idle_state(inner);
        active.end(JobEnd::Cancelled);
        return;
    }
    match fetched {
        Ok(manifest) => {
            let now = time::now();
            let mut live = inner.live.locked();
            live.manifest = Some(Arc::new(manifest));
            live.checked_at = Some(now);
            live.just_updated = None;
            live.state = CoreState::Ok;
            drop(live);
            inner.bump();
            active.end(JobEnd::Done);
        }
        Err(err) => {
            let fault = err.fault(Some(base_url));
            inner.live.locked().state = CoreState::Failed(fault.clone());
            inner.bump();
            active.end(JobEnd::Failed(fault.clone()));
            if notify_failure {
                tell_check_failed(refusals, &fault);
            }
        }
    }
}

#[optimize(size)]
fn fail_batch_not_started(refusals: &Refusals, inner: &Inner, fault: Fault) {
    inner.live.locked().state = CoreState::Failed(fault.clone());
    inner.bump();
    refusals.because(Toast::NotStarted, fault);
}

#[expect(clippy::too_many_arguments, reason = "worker task borrows console handles and batch state")]
#[inline(never)]
#[optimize(size)]
pub(super) fn run_batch_worker(
    sd: &dyn server::platform::Fs,
    plat: &dyn crate::platform::Platform,
    state: &Arc<server::state::State>,
    refusals: &Refusals,
    inner: &Inner,
    open: impl FnOnce() -> io::Result<Arc<Installer>>,
    sync: &CoreSync,
    manifest: &Manifest,
    outdated: &mut [InstalledWrapper],
    is_new_3ds: bool,
    titles_stamp: u32,
    job_name: &str,
) {
    if state.is_closing() {
        restore_idle_state(inner);
        return;
    }
    let installer = match open() {
        Ok(installer) => installer,
        Err(err) => {
            if state.is_closing() {
                restore_idle_state(inner);
            } else {
                fail_batch_not_started(refusals, inner, Fault::of_io(&err));
            }
            return;
        }
    };
    if state.is_closing() {
        restore_idle_state(inner);
        return;
    }
    // Installs wait until the core batch ends.
    let Some(_held) = installer.hold() else {
        if state.is_closing() {
            restore_idle_state(inner);
        } else {
            let failure = if state.is_removing_tickets() { Failure::SweepRunning } else { Failure::AlreadyRunning };
            fail_batch_not_started(refusals, inner, Fault::from(failure));
        }
        return;
    };
    let cert_chain = match plat.cert_chain() {
        Ok(chain) => chain,
        Err(err) => {
            if state.is_closing() {
                restore_idle_state(inner);
            } else {
                fail_batch_not_started(refusals, inner, Fault::of_io(&err));
            }
            return;
        }
    };
    for wrapper in outdated.iter_mut() {
        if state.is_closing() {
            restore_idle_state(inner);
            return;
        }
        wrapper.icon_rgb8 = plat.large_icon(wrapper.title_id, Media::Sd).and_then(|icon| rgb565_to_rgb888(&icon));
    }
    if state.is_closing() {
        restore_idle_state(inner);
        return;
    }
    let fetcher = WebCoreFetcher::new(plat);
    let source = CoreSource { sync, manifest, fetcher: &fetcher };
    let options = CoreUpdateOptions { cert_chain: &cert_chain, is_new_3ds, job_name };
    let result = run_core_updates(sd, plat, plat, state, &source, outdated, &options);
    if state.is_closing() {
        restore_idle_state(inner);
        return;
    }
    match result {
        Ok(report) => finish_batch_report(plat, refusals, inner, titles_stamp, &report),
        Err(Failure::Cancelled) => restore_idle_state(inner),
        Err(fail) => fail_batch_not_started(refusals, inner, Fault::from(fail)),
    }
}

#[inline(never)]
#[optimize(size)]
fn finish_batch_report(
    plat: &dyn crate::platform::Platform,
    refusals: &Refusals,
    inner: &Inner,
    titles_stamp: u32,
    report: &CoreUpdateReport,
) {
    let mut updated_ids = Vec::new();
    let mut first_fail: Option<Failure> = None;
    for batch in &report.batches {
        if let Some(fail) = batch.template_error
            && fail != Failure::Cancelled
        {
            first_fail.get_or_insert(fail);
        }
        for item in &batch.results {
            match item.outcome {
                GameOutcome::Updated(_) => updated_ids.push(item.title_id),
                GameOutcome::Failed(fail) if fail != Failure::Cancelled => {
                    first_fail.get_or_insert(fail);
                }
                GameOutcome::Failed(_) | GameOutcome::SkippedCancelled => {}
            }
        }
    }
    if report.updated > 0 {
        plat.recheck_games();
    }
    let fault =
        report.first_fault.clone().or_else(|| first_fail.map(Fault::from)).unwrap_or_else(|| Failure::Failed.into());
    {
        let mut live = inner.live.locked();
        if !updated_ids.is_empty() {
            match &mut live.just_updated {
                Some((stamp, kept)) if *stamp == titles_stamp => kept.extend(updated_ids),
                slot => *slot = Some((titles_stamp, updated_ids)),
            }
        }
        live.state = if report.failed > 0 { CoreState::Failed(fault.clone()) } else { CoreState::Ok };
    }
    inner.bump();
    if report.failed > 0 {
        let toast = if report.updated > 0 { Toast::NotCompleted } else { Toast::NotStarted };
        refusals.because(toast, fault);
    }
}
