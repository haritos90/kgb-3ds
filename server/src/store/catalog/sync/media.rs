//! Off-thread on-demand description and game screenshot loaders.

use super::super::super::details::Shot;
use super::super::super::extras::index::{ShotsTable, StoreIndex};
use super::super::super::extras::shard::{ShardCache, ShardEntry, ShotPointer};
use super::super::shots::{ResolvedShot, build_shard_target, shard_candidates};
use super::super::{RetroMedia, ShotSources, StorePlatform, resolve_shots, sanitize_safe_key};
use super::loader::is_offline;
use super::{StoreFetcher, StoreSync, SyncError};
use crate::platform::Fs;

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

/// Ensures verified `StoreIndex` from cache first, then network.
#[optimize(size)]
fn ensure_store_index(
    sync: &StoreSync,
    fs: &dyn Fs,
    fetcher: &dyn StoreFetcher,
    stop: &dyn Fn() -> bool,
) -> Result<StoreIndex, SyncError> {
    if stop() {
        return Err(SyncError::Cancelled);
    }
    if let Some(cached) = sync.load_cached_index(fs)? {
        return Ok(cached);
    }
    sync.refresh_index(fs, fetcher, stop)
}

#[optimize(size)]
fn record_err(slot: &mut Option<SyncError>, err: SyncError) {
    if matches!(err, SyncError::NotPublished) {
        return;
    }
    if slot.as_ref().is_none_or(|prev| !is_offline(prev) && is_offline(&err)) {
        *slot = Some(err);
    }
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
        Err(SyncError::Cancelled | SyncError::NotPublished) => return DescOutcome::Missing,
        Err(ref err) if is_offline(err) => return DescOutcome::Offline,
        Err(_) => return DescOutcome::Failed,
    };
    let Some(clean_key) = sanitize_safe_key(key) else {
        return DescOutcome::Missing;
    };
    let mut last_err: Option<SyncError> = None;
    for &shard_platform in shard_candidates(platform, clean_key) {
        if stop() {
            return DescOutcome::Missing;
        }
        if index.desc(shard_platform).is_none() {
            continue;
        }
        let target = build_shard_target(shard_platform, clean_key, product);
        match sync.ensure_desc_target(fs, fetcher, shard_cache, &index, &target, stop) {
            Ok(Some(entry)) => return DescOutcome::Found(entry),
            Ok(None) => {
                if product.is_some() {
                    let fallback = build_shard_target(shard_platform, clean_key, None);
                    if fallback.bucket != target.bucket {
                        match sync.ensure_desc_target(fs, fetcher, shard_cache, &index, &fallback, stop) {
                            Ok(Some(entry)) => return DescOutcome::Found(entry),
                            Ok(None) | Err(SyncError::NotPublished) => {}
                            Err(SyncError::Cancelled) => return DescOutcome::Missing,
                            Err(err) => record_err(&mut last_err, err),
                        }
                    }
                }
            }
            Err(SyncError::Cancelled) => return DescOutcome::Missing,
            Err(err) => record_err(&mut last_err, err),
        }
    }
    match last_err {
        Some(ref err) if is_offline(err) => DescOutcome::Offline,
        Some(_) => DescOutcome::Failed,
        None => DescOutcome::Missing,
    }
}

#[optimize(size)]
fn fetch_shots_table(
    sync: &StoreSync,
    fs: &dyn Fs,
    fetcher: &dyn StoreFetcher,
    index: &StoreIndex,
    sys: &str,
    stop: &dyn Fn() -> bool,
) -> Result<Option<ShotsTable>, SyncError> {
    match sync.ensure_shots(fs, fetcher, index, sys, stop) {
        Ok(table) => Ok(Some(table)),
        Err(SyncError::NotPublished) => Ok(None),
        Err(err) => Err(err),
    }
}

#[expect(clippy::too_many_arguments, reason = "internal helper forwards explicit coordinator inputs")]
#[optimize(size)]
fn resolve_table_shots(
    sync: &StoreSync,
    fs: &dyn Fs,
    fetcher: &dyn StoreFetcher,
    index: &StoreIndex,
    platform: StorePlatform,
    sys: &str,
    lookup: &str,
    pointer: Option<&ShotPointer>,
    stop: &dyn Fn() -> bool,
    last_err: &mut Option<SyncError>,
) -> Option<Vec<ResolvedShot>> {
    match fetch_shots_table(sync, fs, fetcher, index, sys, stop) {
        Ok(table) => {
            let sources =
                ShotSources { index: Some(index), shots_table: table.as_ref(), pointer, retro: RetroMedia::default() };
            Some(resolve_shots(platform, lookup, &sources))
        }
        Err(SyncError::Cancelled) => None,
        Err(err) => {
            record_err(last_err, err);
            Some(Vec::new())
        }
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
    retro: RetroMedia<'_>,
    stop: &dyn Fn() -> bool,
) -> ShotsOutcome {
    if stop() {
        return ShotsOutcome::Ready(Vec::new());
    }
    let mut last_err: Option<SyncError> = None;
    let index = match ensure_store_index(sync, fs, fetcher, stop) {
        Ok(idx) => Some(idx),
        Err(SyncError::NotPublished) => None,
        Err(SyncError::Cancelled) => return ShotsOutcome::Ready(Vec::new()),
        Err(err) => {
            record_err(&mut last_err, err);
            None
        }
    };
    let mut found = Vec::new();
    if let Some(ref idx) = index {
        match platform {
            StorePlatform::ThreeDs => {
                let Some(list) =
                    resolve_table_shots(sync, fs, fetcher, idx, platform, "3ds", key, pointer, stop, &mut last_err)
                else {
                    return ShotsOutcome::Ready(Vec::new());
                };
                found = list;
            }
            StorePlatform::DsAndDsi => {
                if let Some(code) = code4.filter(|val| !val.is_empty()).or_else(|| (key.len() == 4).then_some(key)) {
                    let Some(list) = resolve_table_shots(
                        sync,
                        fs,
                        fetcher,
                        idx,
                        platform,
                        "dsi",
                        code,
                        pointer,
                        stop,
                        &mut last_err,
                    ) else {
                        return ShotsOutcome::Ready(Vec::new());
                    };
                    found = list;
                }
                if found.is_empty() {
                    let Some(list) =
                        resolve_table_shots(sync, fs, fetcher, idx, platform, "3ds", key, pointer, stop, &mut last_err)
                    else {
                        return ShotsOutcome::Ready(Vec::new());
                    };
                    found = list;
                }
            }
            _ => {}
        }
    }
    if retro.has_media() {
        let mut retro = retro;
        if retro.code4.is_none_or(str::is_empty) {
            retro.code4 = code4.filter(|val| !val.is_empty());
        }
        let sources = ShotSources { retro, ..ShotSources::default() };
        for extra in resolve_shots(platform, key, &sources) {
            if !found.iter().any(|seen| seen.url == extra.url) {
                found.push(extra);
            }
        }
    }
    if found.is_empty()
        && let Some(err) = last_err
    {
        return if is_offline(&err) { ShotsOutcome::Offline } else { ShotsOutcome::Failed };
    }
    ShotsOutcome::Ready(found.into_iter().map(ResolvedShot::into_shot).collect())
}
