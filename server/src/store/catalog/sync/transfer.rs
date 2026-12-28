//! Verified HTTPS transfer and cache-first artifact helpers.

use std::io;

use super::super::super::extras::index::{MAX_INDEX_BYTES, StoreIndex};
use super::super::super::extras::shard::{MAX_MANIFEST_BYTES, ShardCache, ShardEntry, ShardManifest};
use super::super::super::extras::{ExtrasError, sha256_matches};
use super::super::cache_fs::{StoreCacheFs, read_bounded, remove_if_exists, write_atomic};
use super::super::url::is_safe_https_url;
use super::{StoreFetcher, SyncError};
use crate::platform::Fs;
use crate::signature::{Key, SIGNATURE_BYTES};

const MAX_REL_PATH_LEN: usize = 128;

pub(super) struct SignedPair {
    pub(super) body: Vec<u8>,
    pub(super) sig: Vec<u8>,
}

pub(super) struct GzSpec<'a> {
    pub(super) base_url: &'a str,
    pub(super) rel_path: &'a str,
    pub(super) cache_path: &'a str,
    pub(super) packed_cap: usize,
    pub(super) packed_sha256: Option<&'a [u8; 32]>,
    pub(super) raw_sha256: &'a [u8; 32],
}

/// Joins an HTTPS base URL with a relative path.
#[inline(never)]
pub fn safe_join_url(base_url: &str, rel_path: &str) -> Result<String, SyncError> {
    if !is_safe_https_url(base_url) || base_url.contains('?') || !is_safe_rel_path(rel_path) {
        return Err(SyncError::UnsafeUrl);
    }
    let joined = format!("{}/{rel_path}", base_url.trim_end_matches('/'));
    if !is_safe_https_url(&joined) {
        return Err(SyncError::UnsafeUrl);
    }
    Ok(joined)
}

pub(super) fn check_stop(stop: &dyn Fn() -> bool) -> Result<(), SyncError> {
    if stop() { Err(SyncError::Cancelled) } else { Ok(()) }
}

pub(super) fn checked_cap(stated: u64, hard_max: usize) -> Result<usize, SyncError> {
    if stated == 0 {
        return Err(SyncError::Extras(ExtrasError::OutOfBounds));
    }
    let cap = usize::try_from(stated).map_err(|_| SyncError::TooLarge)?;
    if cap > hard_max { Err(SyncError::TooLarge) } else { Ok(cap) }
}

#[inline(never)]
pub(super) fn fetch_bounded(
    fetcher: &dyn StoreFetcher,
    url: &str,
    max_bytes: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<u8>, SyncError> {
    if !is_safe_https_url(url) {
        return Err(SyncError::UnsafeUrl);
    }
    check_stop(stop)?;
    let bytes = fetcher.fetch_capped(url, max_bytes, stop)?;
    check_stop(stop)?;
    if bytes.len() > max_bytes {
        return Err(SyncError::TooLarge);
    }
    Ok(bytes)
}

#[inline(never)]
pub(super) fn fetch_signed_pair(
    base_url: &str,
    body_rel: &str,
    sig_rel: &str,
    fetcher: &dyn StoreFetcher,
    stop: &dyn Fn() -> bool,
) -> Result<SignedPair, SyncError> {
    let body_url = safe_join_url(base_url, body_rel)?;
    let sig_url = safe_join_url(base_url, sig_rel)?;
    let body = fetch_bounded(fetcher, &body_url, MAX_INDEX_BYTES, stop)?;
    let sig = fetch_bounded(fetcher, &sig_url, SIGNATURE_BYTES, stop)?;
    Ok(SignedPair { body, sig })
}

#[inline(never)]
pub(super) fn read_signed_pair(fs: &dyn Fs, body_path: &str, sig_path: &str) -> Result<Option<SignedPair>, SyncError> {
    let body = match read_bounded(fs, body_path, MAX_INDEX_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(None),
        Err(err) if err.kind() == io::ErrorKind::FileTooLarge => return Ok(None),
        Err(err) => return Err(SyncError::Io(err)),
    };
    let sig = match read_bounded(fs, sig_path, SIGNATURE_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(None),
        Err(err) if err.kind() == io::ErrorKind::FileTooLarge => return Ok(None),
        Err(err) => return Err(SyncError::Io(err)),
    };
    Ok(Some(SignedPair { body, sig }))
}

#[inline(never)]
pub(super) fn write_signed_pair(
    fs: &dyn Fs,
    body_path: &str,
    sig_path: &str,
    pair: &SignedPair,
) -> Result<(), SyncError> {
    write_atomic(fs, body_path, &pair.body)?;
    write_atomic(fs, sig_path, &pair.sig)?;
    Ok(())
}

#[inline(never)]
pub(super) fn parse_store_index_opt(pair: &SignedPair, pubkey: [u8; 32]) -> Option<StoreIndex> {
    StoreIndex::parse_signed(&pair.body, &pair.sig, &Key(pubkey)).ok()
}

#[inline(never)]
pub(super) fn cached_index_signed_at(
    cache: &StoreCacheFs,
    fs: &dyn Fs,
    pubkey: [u8; 32],
) -> Result<Option<u64>, SyncError> {
    let Some(pair) = read_signed_pair(fs, &cache.index_path(), &cache.index_sig_path())? else {
        return Ok(None);
    };
    Ok(parse_store_index_opt(&pair, pubkey).map(|index| index.signed_at))
}

#[inline(never)]
pub(super) fn ensure_gz_artifact<T, F>(
    fs: &dyn Fs,
    fetcher: &dyn StoreFetcher,
    spec: &GzSpec<'_>,
    stop: &dyn Fn() -> bool,
    parse: F,
) -> Result<T, SyncError>
where
    F: Fn(&[u8], Option<&[u8; 32]>) -> Result<T, ExtrasError>,
{
    match read_bounded(fs, spec.cache_path, spec.packed_cap) {
        Ok(Some(cached)) => {
            let packed_ok = spec.packed_sha256.is_none_or(|want| sha256_matches(&cached, want));
            if packed_ok && let Ok(parsed) = parse(&cached, Some(spec.raw_sha256)) {
                return Ok(parsed);
            }
            remove_if_exists(fs, spec.cache_path)?;
        }
        Ok(None) => {}
        Err(err) if err.kind() == io::ErrorKind::FileTooLarge => remove_if_exists(fs, spec.cache_path)?,
        Err(err) => return Err(SyncError::Io(err)),
    }
    check_stop(stop)?;
    let url = safe_join_url(spec.base_url, spec.rel_path)?;
    let packed = fetch_bounded(fetcher, &url, spec.packed_cap, stop)?;
    if let Some(want) = spec.packed_sha256
        && !sha256_matches(&packed, want)
    {
        return Err(SyncError::Extras(ExtrasError::HashMismatch));
    }
    let parsed = parse(&packed, Some(spec.raw_sha256))?;
    check_stop(stop)?;
    write_atomic(fs, spec.cache_path, &packed)?;
    Ok(parsed)
}

#[inline(never)]
pub(super) fn ensure_manifest_cached(
    cache: &StoreCacheFs,
    base_url: &str,
    fs: &dyn Fs,
    fetcher: &dyn StoreFetcher,
    shard_platform: &str,
    expected_sha256: &[u8; 32],
    stop: &dyn Fn() -> bool,
) -> Result<ShardManifest, SyncError> {
    let cache_path = cache.shard_manifest_path(shard_platform).ok_or(SyncError::InvalidInput)?;
    match read_bounded(fs, &cache_path, MAX_MANIFEST_BYTES) {
        Ok(Some(cached)) => {
            if let Ok(manifest) = ShardManifest::parse_verified(&cached, expected_sha256) {
                return Ok(manifest);
            }
            remove_if_exists(fs, &cache_path)?;
        }
        Ok(None) => {}
        Err(err) if err.kind() == io::ErrorKind::FileTooLarge => remove_if_exists(fs, &cache_path)?,
        Err(err) => return Err(SyncError::Io(err)),
    }
    check_stop(stop)?;
    let url = safe_join_url(base_url, &format!("desc/{shard_platform}/manifest.tsv"))?;
    let bytes = fetch_bounded(fetcher, &url, MAX_MANIFEST_BYTES, stop)?;
    let manifest = ShardManifest::parse_verified(&bytes, expected_sha256)?;
    check_stop(stop)?;
    write_atomic(fs, &cache_path, &bytes)?;
    Ok(manifest)
}

#[expect(clippy::too_many_arguments, reason = "internal helper forwards explicit coordinator inputs")]
#[inline(never)]
pub(super) fn ensure_shard_entry(
    cache: &StoreCacheFs,
    base_url: &str,
    fs: &dyn Fs,
    fetcher: &dyn StoreFetcher,
    shard_cache: &mut ShardCache,
    manifest: &ShardManifest,
    shard_platform: &str,
    bucket: u8,
    lookup_key: &str,
    stop: &dyn Fn() -> bool,
) -> Result<Option<ShardEntry>, SyncError> {
    let row = manifest.entry(bucket);
    if let Some(shard) = cache.load_manifest_shard(fs, shard_cache, manifest, shard_platform, bucket)? {
        return Ok(shard.lookup(lookup_key));
    }
    check_stop(stop)?;
    let rel_path = format!("desc/{shard_platform}/{bucket:02x}.z");
    let url = safe_join_url(base_url, &rel_path)?;
    let packed = fetch_bounded(fetcher, &url, row.z_bytes as usize, stop)?;
    let shard = manifest.open_shard(bucket, shard_platform, &packed)?;
    let entry = shard.lookup(lookup_key);
    check_stop(stop)?;
    cache.store_verified_shard(fs, shard_cache, shard_platform, bucket, &packed, shard)?;
    Ok(entry)
}

fn is_safe_rel_path(path: &str) -> bool {
    if path.is_empty() || path.len() > MAX_REL_PATH_LEN || path.starts_with('/') || path.ends_with('/') {
        return false;
    }
    path.split('/').all(|seg| {
        !seg.is_empty()
            && seg != "."
            && seg != ".."
            && seg.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    })
}
