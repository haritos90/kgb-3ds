//! High-level off-thread loaders for retro catalogs, descriptions, and screenshots.

use std::sync::atomic::{AtomicBool, Ordering};

use super::super::super::details::Shot;
use super::super::super::extras::collections::{Collection, MAX_CUSTOM_COLLECTIONS};
use super::super::super::extras::index::StoreIndex;
use super::super::super::extras::ranks::RanksTable;
use super::super::super::extras::shard::{ShardCache, ShardEntry, ShotPointer};
use super::super::{
    CatalogView, RetroMedia, RetroTable, ShotSources, StorePlatform, resolve_desc_shard, resolve_shots,
};
use super::{StoreFetcher, StoreSync, SyncError};
use crate::homebrew::fetch::FetchError;
use crate::platform::Fs;

/// Loaded retro platform catalog and matching collections.
#[derive(Clone, Debug)]
pub struct PlatformBundle {
    pub platform: StorePlatform,
    pub view: CatalogView,
    pub collections: Vec<Collection>,
}

/// Outcome of loading or syncing one retro platform catalog.
#[derive(Clone, Debug)]
pub enum PlatformLoad {
    Ready(PlatformBundle),
    NotDownloaded,
    Offline,
    Failed,
}

/// Outcome of an on-demand description shard lookup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DescOutcome {
    Found(ShardEntry),
    Missing,
    Offline,
    Failed,
}

/// Outcome of resolving screenshot URLs for a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShotsOutcome {
    Ready(Vec<Shot>),
    Offline,
    Failed,
}

impl StoreSync {
    /// Loads all verified cached custom collection feeds on SD.
    #[optimize(size)]
    #[inline(never)]
    pub fn load_all_cached_custom_collections(&self, fs: &dyn Fs) -> Vec<Collection> {
        let folder = format!("{}/custom", self.cache().root());
        let mut names: Vec<String> = Vec::new();
        let listed = fs.list(&folder, &mut |entry| {
            if !entry.is_folder
                && let Some(slug) = entry.name.strip_suffix(".tsv")
            {
                names.push(slug.to_string());
            }
            names.len() < MAX_CUSTOM_COLLECTIONS
        });
        if listed.is_err() {
            return Vec::new();
        }
        names.sort_unstable();
        let mut out = Vec::new();
        for slug in names {
            if let Ok(Some(feed)) = self.load_cached_custom_collection(fs, &slug) {
                out.extend(feed.all().iter().cloned());
            }
        }
        out
    }
}

/// Builds a shared cancellation check from `stop`.
#[optimize(size)]
pub fn stop_on(stop: &AtomicBool) -> impl Fn() -> bool + '_ {
    move || stop.load(Ordering::Acquire)
}

/// Whether `err` indicates no network or unreachable connectivity.
#[optimize(size)]
fn is_offline(err: &SyncError) -> bool {
    matches!(err, SyncError::Network(inner) if matches!(
        inner.as_ref(),
        FetchError::NoNetwork | FetchError::Unresolved(_) | FetchError::TimedOut
    ))
}

/// Loads one retro platform from cache or network.
#[optimize(size)]
#[inline(never)]
pub fn load_platform_catalog(
    sync: &StoreSync,
    fs: &dyn Fs,
    fetcher: Option<&dyn StoreFetcher>,
    platform: StorePlatform,
    force_network: bool,
    stop: &dyn Fn() -> bool,
) -> PlatformLoad {
    if stop() {
        return PlatformLoad::NotDownloaded;
    }
    if !force_network {
        return load_cached_platform(sync, fs, platform);
    }
    let Some(web) = fetcher else {
        return PlatformLoad::Offline;
    };
    sync_platform(sync, fs, web, platform, stop)
}

#[optimize(size)]
#[inline(never)]
fn load_cached_platform(sync: &StoreSync, fs: &dyn Fs, platform: StorePlatform) -> PlatformLoad {
    let Ok(Some(retro_index)) = sync.load_cached_retro_index(fs) else {
        return PlatformLoad::NotDownloaded;
    };
    let mut tables = Vec::new();
    for &sys in platform.retro_table_keys() {
        if let Ok(Some(table)) = sync.load_cached_retro_table(fs, &retro_index, sys) {
            tables.push(table);
        }
    }
    if tables.is_empty() {
        return PlatformLoad::NotDownloaded;
    }
    let store_index = sync.load_cached_index(fs).ok().flatten();
    let ranks = store_index.as_ref().and_then(|idx| load_cached_ranks_for(sync, fs, idx, platform));
    let mut cols = store_index
        .as_ref()
        .and_then(|idx| sync.load_cached_collections(fs, idx).ok().flatten())
        .map_or_else(Vec::new, |loaded| loaded.all().to_vec());
    cols.extend(sync.load_all_cached_custom_collections(fs));
    PlatformLoad::Ready(build_bundle(platform, &tables, ranks.as_ref(), cols))
}

#[optimize(size)]
#[inline(never)]
fn sync_platform(
    sync: &StoreSync,
    fs: &dyn Fs,
    fetcher: &dyn StoreFetcher,
    platform: StorePlatform,
    stop: &dyn Fn() -> bool,
) -> PlatformLoad {
    let store_index = match sync.refresh_index(fs, fetcher, stop) {
        Ok(idx) => Some(idx),
        Err(ref err) if is_offline(err) => return PlatformLoad::Offline,
        Err(_) => sync.load_cached_index(fs).ok().flatten(),
    };
    let retro_index = match sync.refresh_retro_index_pinned(fs, fetcher, stop) {
        Ok(idx) => idx,
        Err(err) => match sync.load_cached_retro_index(fs).ok().flatten() {
            Some(cached) => cached,
            None => return classify_load_err(&err),
        },
    };
    let mut tables = Vec::new();
    let mut last_err = None;
    for &sys in platform.retro_table_keys() {
        if stop() {
            return PlatformLoad::NotDownloaded;
        }
        match sync.ensure_retro_table(fs, fetcher, &retro_index, sys, stop) {
            Ok(table) => tables.push(table),
            Err(SyncError::NotPublished) => {}
            Err(err) => last_err = Some(err),
        }
    }
    if tables.is_empty() {
        return last_err.as_ref().map_or(PlatformLoad::NotDownloaded, classify_load_err);
    }
    let ranks = store_index.as_ref().and_then(|idx| ensure_ranks_for(sync, fs, fetcher, idx, platform, stop));
    let mut cols = store_index
        .as_ref()
        .and_then(|idx| sync.ensure_collections(fs, fetcher, idx, stop).ok())
        .map_or_else(Vec::new, |loaded| loaded.all().to_vec());
    cols.extend(sync.load_all_cached_custom_collections(fs));
    PlatformLoad::Ready(build_bundle(platform, &tables, ranks.as_ref(), cols))
}

#[optimize(size)]
fn classify_load_err(err: &SyncError) -> PlatformLoad {
    if is_offline(err) { PlatformLoad::Offline } else { PlatformLoad::Failed }
}

#[optimize(size)]
fn load_cached_ranks_for(
    sync: &StoreSync,
    fs: &dyn Fs,
    index: &StoreIndex,
    platform: StorePlatform,
) -> Option<RanksTable> {
    std::iter::once(platform.key())
        .chain(platform.retro_table_keys().iter().copied())
        .find_map(|sys| sync.load_cached_ranks(fs, index, sys).ok().flatten())
}

#[optimize(size)]
fn ensure_ranks_for(
    sync: &StoreSync,
    fs: &dyn Fs,
    fetcher: &dyn StoreFetcher,
    index: &StoreIndex,
    platform: StorePlatform,
    stop: &dyn Fn() -> bool,
) -> Option<RanksTable> {
    std::iter::once(platform.key())
        .chain(platform.retro_table_keys().iter().copied())
        .find_map(|sys| sync.ensure_ranks(fs, fetcher, index, sys, stop).ok())
}

#[optimize(size)]
fn build_bundle(
    platform: StorePlatform,
    tables: &[RetroTable],
    ranks: Option<&RanksTable>,
    all_collections: Vec<Collection>,
) -> PlatformBundle {
    let table = RetroTable::merged(platform.key(), tables);
    let mut matching: Vec<Collection> = Vec::new();
    for col in all_collections {
        if !col.entries.is_empty()
            && platform.matches_platform_key(&col.platform)
            && !matching.iter().any(|seen| seen.id == col.id)
        {
            matching.push(col);
        }
    }
    let view = CatalogView::build(platform, &table, ranks, &matching);
    PlatformBundle { platform, view, collections: matching }
}

/// Ensures verified `StoreIndex` from cache first, then network.
#[optimize(size)]
fn ensure_store_index(
    sync: &StoreSync,
    fs: &dyn Fs,
    fetcher: &dyn StoreFetcher,
    stop: &dyn Fn() -> bool,
) -> Result<StoreIndex, SyncError> {
    if let Some(cached) = sync.load_cached_index(fs)? {
        return Ok(cached);
    }
    sync.refresh_index(fs, fetcher, stop)
}

/// Fetches one description shard on demand via cache first.
#[expect(clippy::too_many_arguments, reason = "explicit dependencies avoid hidden state")]
#[optimize(size)]
#[inline(never)]
pub fn load_description(
    sync: &StoreSync,
    fs: &dyn Fs,
    fetcher: &dyn StoreFetcher,
    shard_cache: &mut ShardCache,
    platform: StorePlatform,
    key: &str,
    product: Option<&str>,
    stop: &dyn Fn() -> bool,
) -> DescOutcome {
    let index = match ensure_store_index(sync, fs, fetcher, stop) {
        Ok(idx) => idx,
        Err(ref err) if is_offline(err) => return DescOutcome::Offline,
        Err(SyncError::NotPublished) => return DescOutcome::Missing,
        Err(_) => return DescOutcome::Failed,
    };
    let Some(target) = resolve_desc_shard(platform, key, product, Some(&index)) else {
        return DescOutcome::Missing;
    };
    match sync.ensure_desc_target(fs, fetcher, shard_cache, &index, &target, stop) {
        Ok(Some(entry)) => DescOutcome::Found(entry),
        Ok(None) => {
            let needs_fallback = product.is_some() && !target.lookup_key.eq_ignore_ascii_case(key);
            if needs_fallback
                && let Ok(Some(entry)) =
                    sync.ensure_desc_shard(fs, fetcher, shard_cache, &index, target.shard_platform, key, stop)
            {
                return DescOutcome::Found(entry);
            }
            DescOutcome::Missing
        }
        Err(ref err) if is_offline(err) => DescOutcome::Offline,
        Err(SyncError::NotPublished) => DescOutcome::Missing,
        Err(_) => DescOutcome::Failed,
    }
}

/// Resolves validated screenshot URLs and screen-split layout for a game.
#[expect(clippy::too_many_arguments, reason = "explicit dependencies avoid hidden state")]
#[optimize(size)]
#[inline(never)]
pub fn load_game_shots(
    sync: &StoreSync,
    fs: &dyn Fs,
    fetcher: &dyn StoreFetcher,
    platform: StorePlatform,
    key: &str,
    code4: Option<&str>,
    pointer: Option<&ShotPointer>,
    stop: &dyn Fn() -> bool,
) -> ShotsOutcome {
    let index = match ensure_store_index(sync, fs, fetcher, stop) {
        Ok(idx) => idx,
        Err(ref err) if is_offline(err) => return ShotsOutcome::Offline,
        Err(SyncError::NotPublished) => return ShotsOutcome::Ready(Vec::new()),
        Err(_) => return ShotsOutcome::Failed,
    };
    let shots = match platform {
        StorePlatform::ThreeDs => {
            let table = sync.ensure_shots(fs, fetcher, &index, "3ds", stop).ok();
            let sources =
                ShotSources { index: Some(&index), shots_table: table.as_ref(), pointer, retro: RetroMedia::default() };
            resolve_shots(StorePlatform::ThreeDs, key, &sources)
        }
        StorePlatform::DsAndDsi => {
            let table_3ds = sync.ensure_shots(fs, fetcher, &index, "3ds", stop).ok();
            let sources = ShotSources {
                index: Some(&index),
                shots_table: table_3ds.as_ref(),
                pointer,
                retro: RetroMedia::default(),
            };
            let mut found = resolve_shots(StorePlatform::DsAndDsi, key, &sources);
            if found.is_empty()
                && let Some(code) = code4
            {
                let table_dsi = sync.ensure_shots(fs, fetcher, &index, "dsi", stop).ok();
                let dsi_sources = ShotSources {
                    index: Some(&index),
                    shots_table: table_dsi.as_ref(),
                    pointer,
                    retro: RetroMedia::default(),
                };
                found = resolve_shots(StorePlatform::DsAndDsi, code, &dsi_sources);
            }
            found
        }
        _ => Vec::new(),
    };
    ShotsOutcome::Ready(shots.into_iter().map(super::super::shots::ResolvedShot::into_shot).collect())
}
