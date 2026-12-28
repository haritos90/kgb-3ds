//! Disk-backed 2 MiB LRU persistence for `.z` description shards.

use std::io;

use super::super::super::extras::shard::{MAX_SHARD_COMPRESSED_BYTES, Shard, ShardCache};
use super::super::super::extras::{parse_canon_u32, sha256_matches};
use super::{StoreCacheFs, is_valid_platform_key, parse_bucket_hex, read_bounded, remove_if_exists, write_atomic};
use crate::failure::Failure;
use crate::platform::Fs;

const MAX_LRU_INDEX_BYTES: usize = 65_536;
const MAX_LRU_ENTRIES: usize = 1_024;

#[derive(Clone, Debug, PartialEq, Eq)]
struct LruEntry {
    platform: String,
    bucket: u8,
    bytes: usize,
}

#[inline(never)]
pub(super) fn store_verified_shard(
    cache: &StoreCacheFs,
    fs: &dyn Fs,
    shard_cache: &mut ShardCache,
    platform: &str,
    bucket: u8,
    raw_zlib_bytes: &[u8],
    shard: Shard,
) -> io::Result<()> {
    let target =
        cache.shard_bucket_path(platform, bucket).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    if raw_zlib_bytes.len() > cache.shard_budget() {
        return Err(Failure::TooLarge.io(io::ErrorKind::FileTooLarge));
    }
    if shard.platform() != platform {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut entries = load_lru(cache, fs)?;
    entries.retain(|entry| !(entry.bucket == bucket && entry.platform == platform));
    if evict_for_incoming(cache, fs, &mut entries, raw_zlib_bytes.len())? {
        save_lru(cache, fs, &entries)?;
    }
    write_atomic(fs, &target, raw_zlib_bytes)?;
    entries.push(LruEntry { platform: platform.into(), bucket, bytes: raw_zlib_bytes.len() });
    save_lru(cache, fs, &entries)?;
    shard_cache.insert(bucket, shard);
    Ok(())
}

#[inline(never)]
pub(super) fn load_verified_shard<'a>(
    cache: &StoreCacheFs,
    fs: &dyn Fs,
    shard_cache: &'a mut ShardCache,
    platform: &str,
    bucket: u8,
    expected_sha256: &[u8; 32],
) -> io::Result<Option<&'a Shard>> {
    let path = cache.shard_bucket_path(platform, bucket).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    if shard_cache.lookup(platform, bucket).is_some() {
        return Ok(shard_cache.lookup(platform, bucket));
    }
    let bytes = match read_bounded(fs, &path, MAX_SHARD_COMPRESSED_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(None),
        Err(err) if err.kind() == io::ErrorKind::FileTooLarge => {
            drop_corrupt_shard(cache, fs, platform, bucket, &path)?;
            return Ok(None);
        }
        Err(err) => return Err(err),
    };
    if !sha256_matches(&bytes, expected_sha256) {
        drop_corrupt_shard(cache, fs, platform, bucket, &path)?;
        return Ok(None);
    }
    let Ok(shard) = Shard::from_zlib(&bytes) else {
        drop_corrupt_shard(cache, fs, platform, bucket, &path)?;
        return Ok(None);
    };
    if shard.platform() != platform {
        drop_corrupt_shard(cache, fs, platform, bucket, &path)?;
        return Ok(None);
    }
    touch_lru(cache, fs, platform, bucket, bytes.len())?;
    shard_cache.insert(bucket, shard);
    Ok(shard_cache.lookup(platform, bucket))
}

#[inline(never)]
pub(super) fn tracked_bytes(cache: &StoreCacheFs, fs: &dyn Fs) -> io::Result<usize> {
    let entries = load_lru(cache, fs)?;
    Ok(entries.iter().map(|entry| entry.bytes).sum())
}

#[inline(never)]
fn evict_for_incoming(
    cache: &StoreCacheFs,
    fs: &dyn Fs,
    entries: &mut Vec<LruEntry>,
    incoming: usize,
) -> io::Result<bool> {
    let mut total: usize = entries.iter().map(|entry| entry.bytes).sum();
    let mut evicted = false;
    while (total.saturating_add(incoming) > cache.shard_budget() || entries.len() >= MAX_LRU_ENTRIES)
        && !entries.is_empty()
    {
        let victim = entries.remove(0);
        total = total.saturating_sub(victim.bytes);
        if let Some(path) = cache.shard_bucket_path(&victim.platform, victim.bucket) {
            remove_if_exists(fs, &path)?;
        }
        evicted = true;
    }
    Ok(evicted)
}

#[inline(never)]
fn drop_corrupt_shard(cache: &StoreCacheFs, fs: &dyn Fs, platform: &str, bucket: u8, path: &str) -> io::Result<()> {
    remove_if_exists(fs, path)?;
    let mut entries = load_lru(cache, fs)?;
    let before = entries.len();
    entries.retain(|entry| !(entry.bucket == bucket && entry.platform == platform));
    if entries.len() != before {
        save_lru(cache, fs, &entries)?;
    }
    Ok(())
}

#[inline(never)]
fn touch_lru(cache: &StoreCacheFs, fs: &dyn Fs, platform: &str, bucket: u8, bytes: usize) -> io::Result<()> {
    let mut entries = load_lru(cache, fs)?;
    if entries.last().is_some_and(|last| last.bucket == bucket && last.platform == platform && last.bytes == bytes) {
        return Ok(());
    }
    entries.retain(|entry| !(entry.bucket == bucket && entry.platform == platform));
    entries.push(LruEntry { platform: platform.into(), bucket, bytes });
    save_lru(cache, fs, &entries)
}

#[inline(never)]
fn load_lru(cache: &StoreCacheFs, fs: &dyn Fs) -> io::Result<Vec<LruEntry>> {
    let path = cache.shard_lru_path();
    match read_bounded(fs, &path, MAX_LRU_INDEX_BYTES) {
        Ok(Some(bytes)) => Ok(parse_lru(&String::from_utf8_lossy(&bytes))),
        Ok(None) => scan_desc_shards(cache, fs),
        Err(err) if err.kind() == io::ErrorKind::FileTooLarge => {
            remove_if_exists(fs, &path)?;
            scan_desc_shards(cache, fs)
        }
        Err(err) => Err(err),
    }
}

#[inline(never)]
fn save_lru(cache: &StoreCacheFs, fs: &dyn Fs, entries: &[LruEntry]) -> io::Result<()> {
    let mut out = String::with_capacity(entries.len() * 20);
    for entry in entries {
        out.push_str(&entry.platform);
        out.push('\t');
        push_hex_byte(&mut out, entry.bucket);
        out.push('\t');
        out.push_str(&entry.bytes.to_string());
        out.push('\n');
    }
    write_atomic(fs, &cache.shard_lru_path(), out.as_bytes())
}

#[inline(never)]
fn scan_desc_shards(cache: &StoreCacheFs, fs: &dyn Fs) -> io::Result<Vec<LruEntry>> {
    let desc_root = format!("{}/desc", cache.root());
    let mut platforms = Vec::new();
    match fs.list(&desc_root, &mut |entry| {
        if entry.is_folder && is_valid_platform_key(&entry.name) {
            platforms.push(entry.name);
        }
        platforms.len() < MAX_LRU_ENTRIES
    }) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    }
    let mut found: Vec<(u64, LruEntry)> = Vec::new();
    for platform in platforms {
        let folder = format!("{desc_root}/{platform}");
        let mut sub_entries = Vec::new();
        match fs.list(&folder, &mut |entry| {
            if !entry.is_folder
                && let Some(stem) = entry.name.strip_suffix(".z")
                && let Some(bucket) = parse_bucket_hex(stem)
            {
                sub_entries.push((entry.mtime.unwrap_or(0), bucket, entry.size as usize));
            }
            found.len() + sub_entries.len() < MAX_LRU_ENTRIES
        }) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        }
        for (mtime, bucket, bytes) in sub_entries {
            found.push((mtime, LruEntry { platform: platform.clone(), bucket, bytes }));
        }
    }
    found.sort_unstable_by(|lhs, rhs| {
        lhs.0
            .cmp(&rhs.0)
            .then_with(|| lhs.1.platform.cmp(&rhs.1.platform))
            .then_with(|| lhs.1.bucket.cmp(&rhs.1.bucket))
    });
    Ok(found.into_iter().map(|(_, entry)| entry).collect())
}

fn push_hex_byte(out: &mut String, byte: u8) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out.push(HEX[usize::from(byte >> 4)] as char);
    out.push(HEX[usize::from(byte & 0x0F)] as char);
}

#[inline(never)]
fn parse_lru(text: &str) -> Vec<LruEntry> {
    let mut entries: Vec<LruEntry> = Vec::new();
    for line in text.lines() {
        let mut cols = line.split('\t');
        let (Some(platform), Some(bucket_col), Some(bytes_col), None) =
            (cols.next(), cols.next(), cols.next(), cols.next())
        else {
            continue;
        };
        if !is_valid_platform_key(platform) {
            continue;
        }
        let Some(bucket) = parse_bucket_hex(bucket_col) else { continue };
        let Some(bytes) = parse_canon_u32(bytes_col) else { continue };
        entries.retain(|kept| !(kept.bucket == bucket && kept.platform == platform));
        if entries.len() >= MAX_LRU_ENTRIES {
            entries.remove(0);
        }
        entries.push(LruEntry { platform: platform.into(), bucket, bytes: bytes as usize });
    }
    entries
}
