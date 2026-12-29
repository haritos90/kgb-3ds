//! Signed core template checks, planning, and batch in-place updates.

mod view;
mod work;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use server::failure::{Failure, Fault};
use server::lock::LockExt;
use server::platform::Fs;
use server::signature::{CORES_KEY, Key};
use server::state::State;
use server::toast::Toast;
use server::wrap::manifest::Manifest;
use server::wrap::sync::jobs::{
    BuildWrapperOutcome, BuildWrapperRequest, ConvertError, CoreTemplateSource, collect_installed_wrappers,
    install_wrapper_with_source,
};
use server::wrap::sync::{CORES_BASE_URL, CoreCacheFs, CoreSync, SyncError, WebCoreFetcher};
use server::wrap::updates::{CoreUpdatePlan, InstalledWrapper};
use ui::Label;

pub(super) use self::view::{CoreAct, CoreBatchSummary, CoreView};
use self::work::{run_batch_worker, run_check_worker, tell_check_failed};
use crate::app::App;
use crate::language;
use crate::nav::Lane;
use crate::platform::Platform;

/// Signed core template source URL, verifying key, and shared cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreSourceConfig {
    pub base_url: String,
    pub pubkey: Option<Key>,
    pub cache: CoreCacheFs,
}

impl CoreSourceConfig {
    /// Production core template source with pinned verifying key.
    #[optimize(size)]
    pub fn production() -> CoreSourceConfig {
        CoreSourceConfig {
            base_url: CORES_BASE_URL.to_string(),
            pubkey: Some(CORES_KEY),
            cache: CoreCacheFs::default_root(),
        }
    }

    /// Builds a validated `CoreSync` when a key is configured.
    #[optimize(size)]
    pub fn sync(&self) -> Result<Option<CoreSync>, Failure> {
        let Some(key) = self.pubkey else { return Ok(None) };
        CoreSync::new(&self.base_url, key.0, self.cache.clone()).map(Some).map_err(SyncError::failure)
    }

    /// Installs one HOME Menu wrapper using this core source.
    #[inline(never)]
    #[optimize(size)]
    pub fn install_wrapper(
        &self,
        sd: &dyn Fs,
        plat: &dyn Platform,
        state: &Arc<State>,
        req: &BuildWrapperRequest<'_>,
        has_wifi: bool,
    ) -> Result<BuildWrapperOutcome, ConvertError> {
        let sync = self.sync()?;
        let fetcher = WebCoreFetcher::new(plat);
        let template_source = match sync.as_ref() {
            Some(sync) => CoreTemplateSource::Live { sync, fetcher: &fetcher, allow_network: has_wifi },
            None => CoreTemplateSource::LocalCache,
        };
        install_wrapper_with_source(sd, plat, plat, state, req, &template_source, || plat.cert_chain())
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

struct CachedView {
    stamp: u32,
    titles_stamp: u32,
    available: bool,
    is_new_3ds: bool,
    view: Arc<CoreView>,
}

#[derive(Default)]
pub(super) struct Live {
    pub(super) state: CoreState,
    pub(super) checked_at: Option<u64>,
    pub(super) manifest: Option<Arc<Manifest>>,
    /// Titles updated while waiting for the title list rescan.
    pub(super) just_updated: Option<(u32, Vec<u64>)>,
    cached: Option<CachedView>,
}

#[derive(Default)]
pub(super) struct Inner {
    pub(super) live: Mutex<Live>,
    stamp: AtomicU32,
}

impl Inner {
    pub(super) fn bump(&self) {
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

    fn store_cached(
        &self,
        stamp: u32,
        titles_stamp: u32,
        available: bool,
        is_new_3ds: bool,
        view: Arc<CoreView>,
    ) -> Arc<CoreView> {
        let mut live = self.inner.live.locked();
        if self.stamp() == stamp {
            live.cached = Some(CachedView { stamp, titles_stamp, available, is_new_3ds, view: view.clone() });
        }
        view
    }

    /// Computes in-memory core update status with zero SD I/O.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn view(&self, app: &App) -> Arc<CoreView> {
        let available = app.core_source.pubkey.is_some();
        let stamp = self.stamp();
        let titles_stamp = app.plat.titles_stamp();
        let is_new_3ds = app.plat.is_new_3ds();
        let (state, checked_at, manifest, just_updated) = {
            let live = self.inner.live.locked();
            if let Some(cached) = &live.cached
                && cached.stamp == stamp
                && cached.titles_stamp == titles_stamp
                && cached.available == available
                && cached.is_new_3ds == is_new_3ds
            {
                return cached.view.clone();
            }
            (live.state.clone(), live.checked_at, live.manifest.clone(), live.just_updated.clone())
        };
        if !available {
            return self.store_cached(stamp, titles_stamp, false, is_new_3ds, Arc::new(CoreView::default()));
        }
        let own = app.plat.own_title().map(|(id, _)| id);
        let (titles_known, game_count, batches, cacheable) = match manifest {
            Some(ref manifest) => {
                let planned = app.plat.with_known_titles_now(|titles, _| {
                    let mut installed = collect_installed_wrappers(titles, own, language::current());
                    if let Some((saved_stamp, ref ids)) = just_updated
                        && saved_stamp == titles_stamp
                    {
                        installed.retain(|item| !ids.contains(&item.title_id));
                    }
                    let plan = CoreUpdatePlan::build(&installed, manifest, is_new_3ds);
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
                    Some((count, summaries)) => (true, count, summaries, true),
                    None => (false, 0, Vec::new(), false),
                }
            }
            None => (false, 0, Vec::new(), true),
        };
        let view = Arc::new(CoreView { available: true, state, checked_at, titles_known, game_count, batches });
        if cacheable { self.store_cached(stamp, titles_stamp, true, is_new_3ds, view) } else { view }
    }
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
        if self.core_source.pubkey.is_none() || self.state.is_closing() {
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
            if notify_failure {
                self.refusals.because(Toast::NotStarted, Failure::NoThread);
            }
        }
    }

    /// Runs an off-thread batch in-place update for outdated core wrappers.
    #[inline(never)]
    #[optimize(size)]
    pub fn update_cores(&self) {
        if self.state.is_closing() {
            return;
        }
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
        let own = self.plat.own_title().map(|(id, _)| id);
        let mut outdated: Vec<InstalledWrapper> = self
            .plat
            .with_known_titles_now(|titles, _| {
                let mut installed = collect_installed_wrappers(titles, own, language::current());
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
        let (sd, plat, state, refusals, inner, open) = (
            self.sd.clone(),
            self.plat.clone(),
            self.state.clone(),
            self.refusals.clone(),
            self.core_updates.inner.clone(),
            self.installer_opener(),
        );
        let job_name = language::string(Label::JobCoreUpdates);
        let started = self.core_updates.lane.start(self, move || {
            run_batch_worker(
                sd.as_ref(),
                plat.as_ref(),
                &state,
                &refusals,
                &inner,
                open,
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
