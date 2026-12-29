//! Verified HTTPS transfer and cache-first artifact helpers.

use std::io;

use super::super::super::extras::index::MAX_INDEX_BYTES;
use super::super::super::extras::shard::{MAX_MANIFEST_BYTES, ShardCache, ShardEntry, ShardManifest};
use super::super::super::extras::{ExtrasError, sha256_matches};
use super::super::cache_fs::{StoreCacheFs, read_bounded, remove_if_exists, write_atomic};
use super::super::url::is_safe_https_url;
use super::{StoreFetcher, SyncError};
use crate::platform::Fs;
use crate::signature::SIGNATURE_BYTES;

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

impl<'a> GzSpec<'a> {
    pub(super) fn cached(
        cache_path: &'a str,
        packed_cap: usize,
        packed_sha256: Option<&'a [u8; 32]>,
        raw_sha256: &'a [u8; 32],
    ) -> GzSpec<'a> {
        GzSpec { base_url: "", rel_path: "", cache_path, packed_cap, packed_sha256, raw_sha256 }
    }
}

/// Joins an HTTPS base URL with a relative path.
#[optimize(size)]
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

#[optimize(size)]
pub(super) fn check_stop(stop: &dyn Fn() -> bool) -> Result<(), SyncError> {
    if stop() { Err(SyncError::Cancelled) } else { Ok(()) }
}

#[optimize(size)]
pub(super) fn checked_cap(stated: u64, hard_max: usize) -> Result<usize, SyncError> {
    if stated == 0 {
        return Err(SyncError::Extras(ExtrasError::OutOfBounds));
    }
    let cap = usize::try_from(stated).map_err(|_| SyncError::TooLarge)?;
    if cap > hard_max { Err(SyncError::TooLarge) } else { Ok(cap) }
}

#[optimize(size)]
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

#[optimize(size)]
#[inline(never)]
pub(super) fn fetch_signed_pair(
    base_url: &str,
    body_rel: &str,
    sig_rel: &str,
    fetcher: &dyn StoreFetcher,
    stop: &dyn Fn() -> bool,
) -> Result<SignedPair, SyncError> {
    check_stop(stop)?;
    let body_url = safe_join_url(base_url, body_rel)?;
    let sig_url = safe_join_url(base_url, sig_rel)?;
    let body = fetch_bounded(fetcher, &body_url, MAX_INDEX_BYTES, stop)?;
    let sig = fetch_bounded(fetcher, &sig_url, SIGNATURE_BYTES, stop)?;
    Ok(SignedPair { body, sig })
}

#[optimize(size)]
#[inline(never)]
fn read_cached_gz_bytes(fs: &dyn Fs, spec: &GzSpec<'_>) -> Result<Option<Vec<u8>>, SyncError> {
    match read_bounded(fs, spec.cache_path, spec.packed_cap) {
        Ok(Some(cached)) => {
            let size_ok = cached.len() == spec.packed_cap;
            let packed_ok = size_ok && spec.packed_sha256.is_none_or(|want| sha256_matches(&cached, want));
            if packed_ok {
                return Ok(Some(cached));
            }
            remove_if_exists(fs, spec.cache_path)?;
        }
        Ok(None) => {}
        Err(err) if err.kind() == io::ErrorKind::FileTooLarge => remove_if_exists(fs, spec.cache_path)?,
        Err(err) => return Err(SyncError::Io(err)),
    }
    Ok(None)
}

#[optimize(size)]
#[inline(never)]
fn fetch_verified_gz_bytes(
    fetcher: &dyn StoreFetcher,
    spec: &GzSpec<'_>,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<u8>, SyncError> {
    check_stop(stop)?;
    let url = safe_join_url(spec.base_url, spec.rel_path)?;
    let packed = fetch_bounded(fetcher, &url, spec.packed_cap, stop)?;
    if packed.len() != spec.packed_cap {
        return Err(SyncError::Extras(ExtrasError::HashMismatch));
    }
    if let Some(want) = spec.packed_sha256
        && !sha256_matches(&packed, want)
    {
        return Err(SyncError::Extras(ExtrasError::HashMismatch));
    }
    Ok(packed)
}

#[optimize(size)]
#[inline(never)]
pub(super) fn read_cached_gz_artifact<T, F>(fs: &dyn Fs, spec: &GzSpec<'_>, parse: F) -> Result<Option<T>, SyncError>
where
    F: Fn(&[u8], Option<&[u8; 32]>) -> Result<T, ExtrasError>,
{
    let Some(cached) = read_cached_gz_bytes(fs, spec)? else {
        return Ok(None);
    };
    if let Ok(parsed) = parse(&cached, Some(spec.raw_sha256)) {
        return Ok(Some(parsed));
    }
    remove_if_exists(fs, spec.cache_path)?;
    Ok(None)
}

#[optimize(size)]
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
    check_stop(stop)?;
    if let Some(cached) = read_cached_gz_bytes(fs, spec)? {
        if let Ok(parsed) = parse(&cached, Some(spec.raw_sha256)) {
            return Ok(parsed);
        }
        remove_if_exists(fs, spec.cache_path)?;
    }
    let packed = fetch_verified_gz_bytes(fetcher, spec, stop)?;
    let parsed = parse(&packed, Some(spec.raw_sha256))?;
    check_stop(stop)?;
    write_atomic(fs, spec.cache_path, &packed)?;
    Ok(parsed)
}

#[optimize(size)]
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
    check_stop(stop)?;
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
#[optimize(size)]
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
    check_stop(stop)?;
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

#[optimize(size)]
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
