//! High-level off-thread loaders for retro catalogs, descriptions, and screenshots.

use std::sync::atomic::{AtomicBool, Ordering};

use super::super::super::extras::collections::{Collection, Collections, MAX_CUSTOM_COLLECTIONS};
use super::super::super::extras::index::{RetroIndex, StoreIndex};
use super::super::super::extras::ranks::RanksTable;
use super::super::{CatalogView, RetroTable, StorePlatform};
pub use super::media::{DescOutcome, ShotsOutcome, load_description, load_game_shots};
use super::{StoreFetcher, StoreSync, SyncError};
use crate::failure::Fault;
use crate::homebrew::fetch::FetchError;
use crate::platform::Fs;
use crate::state::State;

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
    Failed(Fault),
    Cancelled,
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
                out.extend(feed.into_vec());
            }
        }
        out
    }
}

/// Builds a shared cancellation check from `stop` and `closing`.
#[optimize(size)]
pub fn stop_on<'a>(stop: &'a AtomicBool, closing: Option<&'a State>) -> impl Fn() -> bool + 'a {
    move || stop.load(Ordering::Acquire) || closing.is_some_and(State::is_closing)
}

/// Whether `err` indicates no network or unreachable connectivity.
#[optimize(size)]
pub(super) fn is_offline(err: &SyncError) -> bool {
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
        return PlatformLoad::Cancelled;
    }
    if !force_network {
        match load_cached_platform(sync, fs, fetcher, platform, stop) {
            PlatformLoad::NotDownloaded => {}
            other => return other,
        }
        let Some(web) = fetcher else {
            return PlatformLoad::NotDownloaded;
        };
        return sync_platform(sync, fs, web, platform, stop);
    }
    let Some(web) = fetcher else {
        return PlatformLoad::Offline;
    };
    sync_platform(sync, fs, web, platform, stop)
}

#[optimize(size)]
#[inline(never)]
fn load_cached_platform(
    sync: &StoreSync,
    fs: &dyn Fs,
    fetcher: Option<&dyn StoreFetcher>,
    platform: StorePlatform,
    stop: &dyn Fn() -> bool,
) -> PlatformLoad {
    if stop() {
        return PlatformLoad::Cancelled;
    }
    let Ok(Some(retro_index)) = sync.load_cached_retro_index(fs) else {
        return PlatformLoad::NotDownloaded;
    };
    let mut tables = Vec::new();
    for &sys in platform.retro_table_keys() {
        if stop() {
            return PlatformLoad::Cancelled;
        }
        if retro_index.entry(sys).is_none() {
            continue;
        }
        let had_cached = sync.cache().retro_table_path(sys).is_some_and(|path| fs.stat(&path).is_ok());
        match sync.load_cached_retro_table(fs, &retro_index, sys) {
            Ok(Some(table)) => tables.push(table),
            Ok(None) if had_cached => {
                let Some(web) = fetcher else {
                    return PlatformLoad::NotDownloaded;
                };
                match sync.ensure_retro_table(fs, web, &retro_index, sys, stop) {
                    Ok(table) => tables.push(table),
                    Err(SyncError::Cancelled) => return PlatformLoad::Cancelled,
                    Err(err) if is_offline(&err) => return PlatformLoad::Offline,
                    Err(_) => return PlatformLoad::NotDownloaded,
                }
            }
            _ => return PlatformLoad::NotDownloaded,
        }
    }
    if stop() {
        return PlatformLoad::Cancelled;
    }
    if tables.is_empty() {
        return PlatformLoad::NotDownloaded;
    }
    let store_index = sync.load_cached_index(fs).ok().flatten();
    if stop() {
        return PlatformLoad::Cancelled;
    }
    let mut ranks = match (store_index.as_ref(), fetcher) {
        (Some(idx), Some(web)) => match ensure_ranks_for(sync, fs, web, idx, platform, stop) {
            Ok(list) => list,
            Err(SyncError::Cancelled) => return PlatformLoad::Cancelled,
            Err(_) => Vec::new(),
        },
        (Some(idx), None) => load_cached_ranks_for(sync, fs, idx, platform, stop),
        (None, _) => Vec::new(),
    };
    if stop() {
        return PlatformLoad::Cancelled;
    }
    let retro_ranks_index = match sync.load_cached_retro_ranks_index(fs) {
        Ok(Some(idx)) => Some(idx),
        Ok(None) => match fetcher {
            Some(web) => match sync.refresh_retro_ranks_index(fs, web, stop) {
                Ok(idx) => Some(idx),
                Err(SyncError::Cancelled) => return PlatformLoad::Cancelled,
                Err(_) => None,
            },
            None => None,
        },
        Err(_) => None,
    };
    if stop() {
        return PlatformLoad::Cancelled;
    }
    if let Some(idx) = retro_ranks_index.as_ref() {
        match fetcher {
            Some(web) => match ensure_retro_ranks_for(sync, fs, web, idx, platform, stop) {
                Ok(list) => ranks.extend(list),
                Err(SyncError::Cancelled) => return PlatformLoad::Cancelled,
                Err(_) => {}
            },
            None => ranks.extend(load_cached_retro_ranks_for(sync, fs, idx, platform, stop)),
        }
    }
    if stop() {
        return PlatformLoad::Cancelled;
    }
    let mut cols = match (store_index.as_ref(), fetcher) {
        (Some(idx), Some(web)) => match sync.ensure_collections(fs, web, idx, stop) {
            Ok(loaded) => loaded.into_vec(),
            Err(SyncError::Cancelled) => return PlatformLoad::Cancelled,
            Err(_) => Vec::new(),
        },
        (Some(idx), None) => {
            sync.load_cached_collections(fs, idx).ok().flatten().map_or_else(Vec::new, Collections::into_vec)
        }
        (None, _) => Vec::new(),
    };
    if stop() {
        return PlatformLoad::Cancelled;
    }
    cols.extend(sync.load_all_cached_custom_collections(fs));
    if stop() {
        return PlatformLoad::Cancelled;
    }
    PlatformLoad::Ready(build_bundle(platform, &tables, &ranks, cols))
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
    if stop() {
        return PlatformLoad::Cancelled;
    }
    let (store_index, refreshed_extras) = match sync.refresh_index(fs, fetcher, stop) {
        Ok(idx) => (Some(idx), true),
        Err(SyncError::Cancelled) => return PlatformLoad::Cancelled,
        Err(SyncError::Network(ref inner)) if matches!(inner.as_ref(), FetchError::NoNetwork) => {
            return PlatformLoad::Offline;
        }
        Err(SyncError::NotPublished) => (None, false),
        Err(_) => (sync.load_cached_index(fs).ok().flatten(), false),
    };
    if stop() {
        return PlatformLoad::Cancelled;
    }
    let expected_pin = match sync.pinned_retro_index_sha256(fs) {
        Ok(pin) => pin,
        Err(err) => return classify_load_err(&err),
    };
    let retro_index = match sync.refresh_retro_index_opt(fs, fetcher, expected_pin, refreshed_extras, stop) {
        Ok(idx) => idx,
        Err(err) => return classify_load_err(&err),
    };
    let mut tables = Vec::new();
    let mut last_err = None;
    for &sys in platform.retro_table_keys() {
        if stop() {
            return PlatformLoad::Cancelled;
        }
        match sync.ensure_retro_table(fs, fetcher, &retro_index, sys, stop) {
            Ok(table) => tables.push(table),
            Err(SyncError::Cancelled) => return PlatformLoad::Cancelled,
            Err(SyncError::NotPublished) => {}
            Err(err) => last_err = Some(err),
        }
    }
    if stop() {
        return PlatformLoad::Cancelled;
    }
    if tables.is_empty() {
        return last_err.as_ref().map_or(PlatformLoad::NotDownloaded, classify_load_err);
    }
    let mut ranks = match store_index.as_ref() {
        Some(idx) if refreshed_extras => match ensure_ranks_for(sync, fs, fetcher, idx, platform, stop) {
            Ok(list) => list,
            Err(SyncError::Cancelled) => return PlatformLoad::Cancelled,
            Err(_) => Vec::new(),
        },
        Some(idx) => load_cached_ranks_for(sync, fs, idx, platform, stop),
        None => Vec::new(),
    };
    if stop() {
        return PlatformLoad::Cancelled;
    }
    let (retro_ranks_index, refreshed_retro_ranks) = match sync.refresh_retro_ranks_index(fs, fetcher, stop) {
        Ok(idx) => (Some(idx), true),
        Err(SyncError::Cancelled) => return PlatformLoad::Cancelled,
        Err(_) => (sync.load_cached_retro_ranks_index(fs).ok().flatten(), false),
    };
    if stop() {
        return PlatformLoad::Cancelled;
    }
    if let Some(idx) = retro_ranks_index.as_ref() {
        if refreshed_retro_ranks {
            match ensure_retro_ranks_for(sync, fs, fetcher, idx, platform, stop) {
                Ok(list) => ranks.extend(list),
                Err(SyncError::Cancelled) => return PlatformLoad::Cancelled,
                Err(_) => {}
            }
        } else {
            ranks.extend(load_cached_retro_ranks_for(sync, fs, idx, platform, stop));
        }
    }
    if stop() {
        return PlatformLoad::Cancelled;
    }
    let mut cols = match store_index.as_ref() {
        Some(idx) if refreshed_extras => match sync.ensure_collections(fs, fetcher, idx, stop) {
            Ok(loaded) => loaded.into_vec(),
            Err(SyncError::Cancelled) => return PlatformLoad::Cancelled,
            Err(_) => Vec::new(),
        },
        Some(idx) => sync.load_cached_collections(fs, idx).ok().flatten().map_or_else(Vec::new, Collections::into_vec),
        None => Vec::new(),
    };
    if stop() {
        return PlatformLoad::Cancelled;
    }
    cols.extend(sync.load_all_cached_custom_collections(fs));
    if stop() {
        return PlatformLoad::Cancelled;
    }
    PlatformLoad::Ready(build_bundle(platform, &tables, &ranks, cols))
}

#[optimize(size)]
fn classify_load_err(err: &SyncError) -> PlatformLoad {
    match err {
        SyncError::Cancelled => PlatformLoad::Cancelled,
        other if is_offline(other) => PlatformLoad::Offline,
        other => PlatformLoad::Failed(other.fault()),
    }
}

#[optimize(size)]
fn rank_keys(platform: StorePlatform) -> Vec<&'static str> {
    let mut keys = vec![platform.key()];
    for &sys in platform.retro_table_keys() {
        if !keys.contains(&sys) {
            keys.push(sys);
        }
    }
    keys
}

#[optimize(size)]
fn load_cached_ranks_for(
    sync: &StoreSync,
    fs: &dyn Fs,
    index: &StoreIndex,
    platform: StorePlatform,
    stop: &dyn Fn() -> bool,
) -> Vec<RanksTable> {
    let mut out = Vec::new();
    for sys in rank_keys(platform) {
        if stop() {
            break;
        }
        if let Ok(Some(table)) = sync.load_cached_ranks(fs, index, sys) {
            out.push(table);
        }
    }
    out
}

#[optimize(size)]
fn ensure_ranks_for(
    sync: &StoreSync,
    fs: &dyn Fs,
    fetcher: &dyn StoreFetcher,
    index: &StoreIndex,
    platform: StorePlatform,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<RanksTable>, SyncError> {
    let mut out = Vec::new();
    for sys in rank_keys(platform) {
        if stop() {
            return Err(SyncError::Cancelled);
        }
        match sync.ensure_ranks(fs, fetcher, index, sys, stop) {
            Ok(table) => out.push(table),
            Err(SyncError::Cancelled) => return Err(SyncError::Cancelled),
            Err(_) => {}
        }
    }
    Ok(out)
}

#[optimize(size)]
fn load_cached_retro_ranks_for(
    sync: &StoreSync,
    fs: &dyn Fs,
    index: &RetroIndex,
    platform: StorePlatform,
    stop: &dyn Fn() -> bool,
) -> Vec<RanksTable> {
    let mut out = Vec::new();
    for sys in rank_keys(platform) {
        if stop() {
            break;
        }
        if let Ok(Some(table)) = sync.load_cached_retro_ranks(fs, index, sys) {
            out.push(table);
        }
    }
    out
}

#[optimize(size)]
fn ensure_retro_ranks_for(
    sync: &StoreSync,
    fs: &dyn Fs,
    fetcher: &dyn StoreFetcher,
    index: &RetroIndex,
    platform: StorePlatform,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<RanksTable>, SyncError> {
    let mut out = Vec::new();
    for sys in rank_keys(platform) {
        if stop() {
            return Err(SyncError::Cancelled);
        }
        match sync.ensure_retro_ranks(fs, fetcher, index, sys, stop) {
            Ok(table) => out.push(table),
            Err(SyncError::Cancelled) => return Err(SyncError::Cancelled),
            Err(_) => {}
        }
    }
    Ok(out)
}

#[optimize(size)]
fn build_bundle(
    platform: StorePlatform,
    tables: &[RetroTable],
    ranks: &[RanksTable],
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
    let view = CatalogView::build_multi(platform, &table, ranks, &matching);
    PlatformBundle { platform, view, collections: matching }
}
