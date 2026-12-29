//! Signed core template checks, planning, and batch in-place updates.

mod view;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use server::failure::{Failure, Fault};
use server::lock::LockExt;
use server::platform::Media;
use server::signature::{CORES_KEY, Key};
use server::state::{Job, JobEnd, Kind, Reach, Subject};
use server::time;
use server::toast::Toast;
use server::wrap::install::{GameOutcome, rgb565_to_rgb888};
use server::wrap::manifest::Manifest;
use server::wrap::sync::jobs::{
    CoreSource, CoreUpdateOptions, collect_installed_wrappers, run_core_updates, transfer_stopped,
};
use server::wrap::sync::{CORES_BASE_URL, CoreCacheFs, CoreSync, SyncError, WebCoreFetcher};
use server::wrap::updates::{CoreUpdatePlan, InstalledWrapper};
use ui::Label;

pub(super) use self::view::{CoreAct, CoreBatchSummary, CoreView};
use crate::app::App;
use crate::language;
use crate::nav::{Lane, Refusals};

/// Signed core template source URL, verifying key, and shared cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreSourceConfig {
    pub base_url: String,
    pub pubkey: Option<Key>,
    pub cache: CoreCacheFs,
}

impl CoreSourceConfig {
    /// Production source; fails closed until a signing key ships.
    #[optimize(size)]
    pub fn production() -> CoreSourceConfig {
        CoreSourceConfig { base_url: CORES_BASE_URL.to_string(), pubkey: CORES_KEY, cache: CoreCacheFs::default_root() }
    }

    /// Builds a validated `CoreSync` when a key is configured.
    #[optimize(size)]
    pub fn sync(&self) -> Result<Option<CoreSync>, Failure> {
        let Some(key) = self.pubkey else { return Ok(None) };
        CoreSync::new(&self.base_url, key.0, self.cache.clone()).map(Some).map_err(SyncError::failure)
    }
}

/// Live check and batch update state for core templates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CoreState {
    #[default]
    Idle,
    Checking,
    Updating,
    Ok,
    Failed(Fault),
}

#[derive(Default)]
struct Live {
    state: CoreState,
    checked_at: Option<u64>,
    manifest: Option<Arc<Manifest>>,
    /// Titles updated while waiting for the title list rescan.
    just_updated: Option<(u32, Vec<u64>)>,
}

#[derive(Default)]
struct Inner {
    live: Mutex<Live>,
    stamp: AtomicU32,
}

impl Inner {
    fn bump(&self) {
        self.stamp.fetch_add(1, Ordering::AcqRel);
    }
}

/// Off-thread manifest checks and batch updates for core templates.
#[derive(Default)]
pub struct CoreUpdates {
    inner: Arc<Inner>,
    lane: Lane<()>,
}

impl CoreUpdates {
    /// Moves whenever check or batch update state changes.
    pub fn stamp(&self) -> u32 {
        self.inner.stamp.load(Ordering::Acquire)
    }

    /// Reaps any completed background check or batch update.
    pub fn settle(&self) {
        self.lane.take();
    }

    /// Whether no check or batch update runs or waits.
    pub fn is_free(&self) -> bool {
        self.lane.is_free()
    }

    /// Whether a background core job finished and waits for settle.
    pub fn has_result(&self) -> bool {
        self.lane.has_result()
    }

    /// Computes in-memory core update status with zero SD I/O.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn view(&self, app: &App) -> CoreView {
        if app.core_source.pubkey.is_none() {
            return CoreView::default();
        }
        let (state, checked_at, manifest, just_updated) = {
            let live = self.inner.live.locked();
            (live.state.clone(), live.checked_at, live.manifest.clone(), live.just_updated.clone())
        };
        let (titles_known, game_count, batches) = match manifest {
            Some(ref manifest) => {
                let titles_stamp = app.plat.titles_stamp();
                let planned = app.plat.with_known_titles_now(|titles, _| {
                    let mut installed = collect_installed_wrappers(titles, language::current());
                    if let Some((stamp, ref ids)) = just_updated
                        && stamp == titles_stamp
                    {
                        installed.retain(|item| !ids.contains(&item.title_id));
                    }
                    let plan = CoreUpdatePlan::build(&installed, manifest, app.plat.is_new_3ds());
                    let summaries: Vec<CoreBatchSummary> = plan
                        .batches
                        .iter()
                        .map(|batch| {
                            let from_min = batch.games.iter().map(|game| game.core_ver).min().unwrap_or(0);
                            let from_max = batch.games.iter().map(|game| game.core_ver).max().unwrap_or(0);
                            CoreBatchSummary {
                                core: batch.core.clone(),
                                from_min,
                                from_max,
                                target_ver: batch.target_ver,
                                games: batch.games.len(),
                            }
                        })
                        .collect();
                    (plan.game_count(), summaries)
                });
                match planned {
                    Some((count, summaries)) => (true, count, summaries),
                    None => (false, 0, Vec::new()),
                }
            }
            None => (false, 0, Vec::new()),
        };
        CoreView { available: true, state, checked_at, titles_known, game_count, batches }
    }
}

#[optimize(size)]
fn tell_check_failed(refusals: &Refusals, fault: &Fault) {
    let name = language::string(Label::MenuCheckCores);
    refusals.toast(Toast::NotChecked, &[&name, &fault.cause(language::current())]);
}

impl App {
    /// Overrides the core template source URL and key in tests.
    #[cfg(test)]
    pub fn with_core_source(mut self, base_url: impl Into<String>, pubkey: Option<Key>) -> App {
        self.core_source.base_url = base_url.into();
        self.core_source.pubkey = pubkey;
        self
    }

    /// Refreshes the signed core template manifest off the screen thread.
    #[inline(never)]
    #[optimize(size)]
    pub fn check_cores(&self, notify_failure: bool) {
        if self.core_source.pubkey.is_none() {
            return;
        }
        self.core_updates.settle();
        if !self.core_updates.is_free() {
            return;
        }
        if !self.homebrew.has_wifi() {
            let fault = Fault::from(Failure::NoWifi);
            self.core_updates.inner.live.locked().state = CoreState::Failed(fault.clone());
            self.core_updates.inner.bump();
            self.signals.mark_finished();
            if notify_failure {
                tell_check_failed(&self.refusals, &fault);
            }
            return;
        }
        let sync = match self.core_source.sync() {
            Ok(Some(sync)) => sync,
            Ok(None) => return,
            Err(fail) => {
                let fault = Fault::from(fail);
                self.core_updates.inner.live.locked().state = CoreState::Failed(fault.clone());
                self.core_updates.inner.bump();
                if notify_failure {
                    tell_check_failed(&self.refusals, &fault);
                }
                return;
            }
        };
        let prev = {
            let mut live = self.core_updates.inner.live.locked();
            std::mem::replace(&mut live.state, CoreState::Checking)
        };
        self.core_updates.inner.bump();
        let (sd, plat, state, refusals, inner) = (
            self.sd.clone(),
            self.plat.clone(),
            self.state.clone(),
            self.refusals.clone(),
            self.core_updates.inner.clone(),
        );
        let base_url = self.core_source.base_url.clone();
        let job_name = language::string(Label::MenuCheckCores);
        let started = self.core_updates.lane.start(self, move || {
            run_check_worker(
                sd.as_ref(),
                plat.as_ref(),
                &state,
                &refusals,
                &inner,
                &sync,
                &base_url,
                job_name,
                notify_failure,
            );
        });
        if !started {
            self.core_updates.inner.live.locked().state = prev;
            self.core_updates.inner.bump();
            self.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
    }

    /// Runs an off-thread batch in-place update for outdated core wrappers.
    #[inline(never)]
    #[optimize(size)]
    pub fn update_cores(&self) {
        self.core_updates.settle();
        if !self.core_updates.is_free() {
            return;
        }
        let sync = match self.core_source.sync() {
            Ok(Some(sync)) => sync,
            Ok(None) => return,
            Err(fail) => {
                self.refusals.because(Toast::NotStarted, fail);
                return;
            }
        };
        let (manifest, just_updated) = {
            let live = self.core_updates.inner.live.locked();
            (live.manifest.clone(), live.just_updated.clone())
        };
        let Some(manifest) = manifest else { return };
        let is_new_3ds = self.plat.is_new_3ds();
        let titles_stamp = self.plat.titles_stamp();
        let mut outdated: Vec<InstalledWrapper> = self
            .plat
            .with_known_titles_now(|titles, _| {
                let mut installed = collect_installed_wrappers(titles, language::current());
                if let Some((stamp, ref ids)) = just_updated
                    && stamp == titles_stamp
                {
                    installed.retain(|item| !ids.contains(&item.title_id));
                }
                let plan = CoreUpdatePlan::build(&installed, &manifest, is_new_3ds);
                plan.batches.into_iter().flat_map(|batch| batch.games).collect()
            })
            .unwrap_or_default();
        if outdated.is_empty() {
            return;
        }
        let prev = {
            let mut live = self.core_updates.inner.live.locked();
            std::mem::replace(&mut live.state, CoreState::Updating)
        };
        self.core_updates.inner.bump();
        let (sd, plat, state, refusals, inner) = (
            self.sd.clone(),
            self.plat.clone(),
            self.state.clone(),
            self.refusals.clone(),
            self.core_updates.inner.clone(),
        );
        let job_name = language::string(Label::JobCoreUpdates);
        let started = self.core_updates.lane.start(self, move || {
            run_batch_worker(
                sd.as_ref(),
                plat.as_ref(),
                &state,
                &refusals,
                &inner,
                &sync,
                &manifest,
                &mut outdated,
                is_new_3ds,
                titles_stamp,
                &job_name,
            );
        });
        if !started {
            self.core_updates.inner.live.locked().state = prev;
            self.core_updates.inner.bump();
            self.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "worker task borrows console handles and check state")]
#[inline(never)]
#[optimize(size)]
fn run_check_worker(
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
    let fetched = {
        let stop = transfer_stopped(&active.transfer);
        let fetcher = WebCoreFetcher::new(plat);
        sync.refresh_manifest(sd, &fetcher, &stop)
    };
    active.transfer.add(1);
    let is_cancelled = active.transfer.is_cancelled() || matches!(fetched, Err(SyncError::Cancelled));
    if is_cancelled {
        let mut live = inner.live.locked();
        live.state = if live.manifest.is_some() { CoreState::Ok } else { CoreState::Idle };
        drop(live);
        inner.bump();
        active.end(JobEnd::Cancelled);
        return;
    }
    match fetched {
        Ok(manifest) => {
            let now = time::now();
            let mut live = inner.live.locked();
            live.manifest = Some(Arc::new(manifest));
            live.checked_at = Some(now);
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

#[expect(clippy::too_many_arguments, reason = "worker task borrows console handles and batch state")]
#[inline(never)]
#[optimize(size)]
fn run_batch_worker(
    sd: &dyn server::platform::Fs,
    plat: &dyn crate::platform::Platform,
    state: &Arc<server::state::State>,
    refusals: &Refusals,
    inner: &Inner,
    sync: &CoreSync,
    manifest: &Manifest,
    outdated: &mut [InstalledWrapper],
    is_new_3ds: bool,
    titles_stamp: u32,
    job_name: &str,
) {
    let cert_chain = match plat.cert_chain() {
        Ok(chain) => chain,
        Err(err) => {
            let fail = Failure::of_io(&err);
            inner.live.locked().state = CoreState::Failed(fail.into());
            inner.bump();
            refusals.because(Toast::NotStarted, fail);
            return;
        }
    };
    for wrapper in outdated.iter_mut() {
        wrapper.icon_rgb8 = plat.large_icon(wrapper.title_id, Media::Sd).and_then(|icon| rgb565_to_rgb888(&icon));
    }
    let fetcher = WebCoreFetcher::new(plat);
    let source = CoreSource { sync, manifest, fetcher: &fetcher };
    let options = CoreUpdateOptions { cert_chain: &cert_chain, is_new_3ds, job_name };
    match run_core_updates(sd, plat, plat, state, &source, outdated, &options) {
        Ok(report) => finish_batch_report(plat, refusals, inner, titles_stamp, &report),
        Err(Failure::Cancelled) => {
            inner.live.locked().state = CoreState::Ok;
            inner.bump();
        }
        Err(fail) => {
            inner.live.locked().state = CoreState::Failed(fail.into());
            inner.bump();
            refusals.because(Toast::NotStarted, fail);
        }
    }
}

#[inline(never)]
#[optimize(size)]
fn finish_batch_report(
    plat: &dyn crate::platform::Platform,
    refusals: &Refusals,
    inner: &Inner,
    titles_stamp: u32,
    report: &server::wrap::sync::jobs::CoreUpdateReport,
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
    {
        let mut live = inner.live.locked();
        if !updated_ids.is_empty() {
            match &mut live.just_updated {
                Some((stamp, kept)) if *stamp == titles_stamp => kept.extend(updated_ids),
                slot => *slot = Some((titles_stamp, updated_ids)),
            }
        }
        live.state = if report.failed > 0 {
            CoreState::Failed(first_fail.unwrap_or(Failure::Failed).into())
        } else {
            CoreState::Ok
        };
    }
    inner.bump();
    if report.failed > 0 {
        refusals.because(Toast::NotStarted, first_fail.unwrap_or(Failure::Failed));
    }
}
