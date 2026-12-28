//! Disk-backed 2 MiB LRU persistence for `.z` description shards.

use std::io;

use sha2::{Digest, Sha256};

use super::super::super::extras::shard::{MAX_SHARD_COMPRESSED_BYTES, Shard, ShardCache, ShardManifest};
use super::super::super::extras::{heapsort_by, parse_canon_u32, sha256_matches, split_cols};
use super::{StoreCacheFs, is_valid_platform_key, parse_bucket_hex, read_bounded, remove_if_exists, write_atomic};
use crate::card::FOLDER_ENTRIES_MAX;
use crate::failure::Failure;
use crate::platform::Fs;

const MAX_LRU_INDEX_BYTES: usize = 65_536;
const MAX_LRU_ENTRIES: usize = 1_024;
const MIN_ZLIB_BYTES: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
struct LruEntry {
    platform: String,
    bucket: u8,
    bytes: usize,
}

#[optimize(size)]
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
    let had_existing = entries.iter().any(|entry| entry.bucket == bucket && entry.platform == platform);
    if evict_other_entries(cache, fs, &mut entries, platform, bucket, raw_zlib_bytes.len())?
        && let Err(err) = save_lru(cache, fs, &entries)
    {
        discard_kept(fs, &cache.shard_lru_path());
        return Err(err);
    }
    write_atomic(fs, &target, raw_zlib_bytes)?;
    entries.retain(|entry| !(entry.bucket == bucket && entry.platform == platform));
    entries.push(LruEntry { platform: platform.into(), bucket, bytes: raw_zlib_bytes.len() });
    if let Err(err) = save_lru(cache, fs, &entries) {
        if had_existing {
            discard_kept(fs, &cache.shard_lru_path());
        } else {
            discard_kept(fs, &target);
        }
        return Err(err);
    }
    let digest: [u8; 32] = Sha256::digest(raw_zlib_bytes).into();
    shard_cache.insert_verified(bucket, digest, shard);
    Ok(())
}

#[optimize(size)]
#[inline(never)]
pub(super) fn load_verified_shard<'a>(
    cache: &StoreCacheFs,
    fs: &dyn Fs,
    shard_cache: &'a mut ShardCache,
    manifest: Option<&ShardManifest>,
    platform: &str,
    bucket: u8,
    expected_sha256: &[u8; 32],
) -> io::Result<Option<&'a Shard>> {
    let path = cache.shard_bucket_path(platform, bucket).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let ram_ok = shard_cache.lookup_verified(platform, bucket, expected_sha256).is_some_and(|shard| {
        manifest.is_none_or(|man| {
            let row = man.entry(bucket);
            shard.raw_bytes() == row.raw_bytes as usize
                && shard.key_count() == row.keys as usize
                && shard.text_count() == row.texts as usize
        })
    });
    if ram_ok {
        return Ok(shard_cache.lookup_verified(platform, bucket, expected_sha256));
    }
    shard_cache.remove(platform, bucket);
    let bytes = match read_bounded(fs, &path, MAX_SHARD_COMPRESSED_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(None),
        Err(err) if err.kind() == io::ErrorKind::FileTooLarge => {
            drop_corrupt_shard(cache, fs, platform, bucket, &path)?;
            return Ok(None);
        }
        Err(err) => return Err(err),
    };
    let Some(shard) = verify_sd_shard(manifest, platform, bucket, expected_sha256, &bytes) else {
        drop_corrupt_shard(cache, fs, platform, bucket, &path)?;
        return Ok(None);
    };
    if bytes.len() > cache.shard_budget() {
        drop_corrupt_shard(cache, fs, platform, bucket, &path)?;
        return Ok(None);
    }
    touch_lru(cache, fs, platform, bucket, bytes.len())?;
    shard_cache.insert_verified(bucket, *expected_sha256, shard);
    Ok(shard_cache.lookup_verified(platform, bucket, expected_sha256))
}

#[optimize(size)]
#[inline(never)]
pub(super) fn tracked_bytes(cache: &StoreCacheFs, fs: &dyn Fs) -> io::Result<usize> {
    let entries = load_lru(cache, fs)?;
    Ok(entries.iter().map(|entry| entry.bytes).sum())
}

#[optimize(size)]
fn verify_sd_shard(
    manifest: Option<&ShardManifest>,
    platform: &str,
    bucket: u8,
    expected_sha256: &[u8; 32],
    bytes: &[u8],
) -> Option<Shard> {
    if let Some(man) = manifest {
        return man.open_shard(bucket, platform, bytes).ok();
    }
    if !sha256_matches(bytes, expected_sha256) {
        return None;
    }
    let shard = Shard::from_zlib(bytes).ok()?;
    (shard.platform() == platform).then_some(shard)
}

#[optimize(size)]
#[inline(never)]
fn evict_other_entries(
    cache: &StoreCacheFs,
    fs: &dyn Fs,
    entries: &mut Vec<LruEntry>,
    keep_platform: &str,
    keep_bucket: u8,
    incoming: usize,
) -> io::Result<bool> {
    let mut other_bytes: usize = 0;
    let mut other_count: usize = 0;
    for entry in entries.iter() {
        if !(entry.bucket == keep_bucket && entry.platform == keep_platform) {
            other_bytes = other_bytes.saturating_add(entry.bytes);
            other_count += 1;
        }
    }
    let mut evicted = false;
    while other_bytes.saturating_add(incoming) > cache.shard_budget() || other_count >= MAX_LRU_ENTRIES {
        let Some(pos) =
            entries.iter().position(|entry| !(entry.bucket == keep_bucket && entry.platform == keep_platform))
        else {
            break;
        };
        let victim = entries.remove(pos);
        other_bytes = other_bytes.saturating_sub(victim.bytes);
        other_count -= 1;
        if let Some(path) = cache.shard_bucket_path(&victim.platform, victim.bucket) {
            remove_if_exists(fs, &path)?;
        }
        evicted = true;
    }
    Ok(evicted)
}

#[optimize(size)]
#[inline(never)]
fn evict_to_budget(cache: &StoreCacheFs, fs: &dyn Fs, entries: &mut Vec<LruEntry>) -> io::Result<bool> {
    let mut total: usize = entries.iter().fold(0usize, |acc, entry| acc.saturating_add(entry.bytes));
    let mut evicted = false;
    while (total > cache.shard_budget() || entries.len() > MAX_LRU_ENTRIES) && !entries.is_empty() {
        let victim = entries.remove(0);
        total = total.saturating_sub(victim.bytes);
        if let Some(path) = cache.shard_bucket_path(&victim.platform, victim.bucket) {
            remove_if_exists(fs, &path)?;
        }
        evicted = true;
    }
    Ok(evicted)
}

#[optimize(size)]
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

#[optimize(size)]
#[inline(never)]
fn touch_lru(cache: &StoreCacheFs, fs: &dyn Fs, platform: &str, bucket: u8, bytes: usize) -> io::Result<()> {
    let mut entries = load_lru(cache, fs)?;
    let total: usize = entries.iter().fold(0usize, |acc, entry| acc.saturating_add(entry.bytes));
    let at_tail =
        entries.last().is_some_and(|last| last.bucket == bucket && last.platform == platform && last.bytes == bytes);
    if at_tail && total <= cache.shard_budget() && entries.len() <= MAX_LRU_ENTRIES {
        return Ok(());
    }
    entries.retain(|entry| !(entry.bucket == bucket && entry.platform == platform));
    let evicted = evict_other_entries(cache, fs, &mut entries, platform, bucket, bytes)?;
    entries.push(LruEntry { platform: platform.into(), bucket, bytes });
    if let Err(err) = save_lru(cache, fs, &entries) {
        if evicted {
            discard_kept(fs, &cache.shard_lru_path());
        }
        return Err(err);
    }
    Ok(())
}

#[optimize(size)]
#[inline(never)]
fn load_lru(cache: &StoreCacheFs, fs: &dyn Fs) -> io::Result<Vec<LruEntry>> {
    let path = cache.shard_lru_path();
    match read_bounded(fs, &path, MAX_LRU_INDEX_BYTES) {
        Ok(Some(bytes)) => match parse_lru(&String::from_utf8_lossy(&bytes)) {
            Some(mut entries) if !entries.is_empty() => {
                if evict_to_budget(cache, fs, &mut entries)? {
                    save_lru(cache, fs, &entries)?;
                }
                Ok(entries)
            }
            Some(_) => reconcile_from_disk(cache, fs, false),
            None => reconcile_from_disk(cache, fs, true),
        },
        Ok(None) => reconcile_from_disk(cache, fs, false),
        Err(err) if err.kind() == io::ErrorKind::FileTooLarge => {
            remove_if_exists(fs, &path)?;
            reconcile_from_disk(cache, fs, true)
        }
        Err(err) => Err(err),
    }
}

#[optimize(size)]
#[inline(never)]
fn reconcile_from_disk(cache: &StoreCacheFs, fs: &dyn Fs, had_lru_file: bool) -> io::Result<Vec<LruEntry>> {
    let mut entries = scan_desc_shards(cache, fs)?;
    let evicted = evict_to_budget(cache, fs, &mut entries)?;
    if entries.is_empty() {
        if had_lru_file || evicted {
            remove_if_exists(fs, &cache.shard_lru_path())?;
        }
    } else {
        save_lru(cache, fs, &entries)?;
    }
    Ok(entries)
}

fn discard_kept(fs: &dyn Fs, path: &str) {
    remove_if_exists(fs, path).ok();
}

#[optimize(size)]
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

#[optimize(size)]
#[inline(never)]
fn scan_desc_shards(cache: &StoreCacheFs, fs: &dyn Fs) -> io::Result<Vec<LruEntry>> {
    let desc_root = format!("{}/desc", cache.root());
    let mut platforms = Vec::new();
    match fs.list(&desc_root, &mut |entry| {
        if entry.is_folder && is_valid_platform_key(&entry.name) {
            platforms.push(entry.name);
        }
        platforms.len() < FOLDER_ENTRIES_MAX
    }) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    }
    let mut found: Vec<(u64, LruEntry)> = Vec::new();
    for platform in platforms {
        let folder = format!("{desc_root}/{platform}");
        let mut sub_entries = Vec::new();
        let mut corrupt_buckets = Vec::new();
        match fs.list(&folder, &mut |entry| {
            if !entry.is_folder
                && let Some(stem) = entry.name.strip_suffix(".z")
                && let Some(bucket) = parse_bucket_hex(stem)
            {
                let size = usize::try_from(entry.size).unwrap_or(usize::MAX);
                if size < MIN_ZLIB_BYTES {
                    corrupt_buckets.push(bucket);
                } else {
                    sub_entries.push((entry.mtime.unwrap_or(0), bucket, size));
                }
            }
            sub_entries.len().saturating_add(corrupt_buckets.len()) < FOLDER_ENTRIES_MAX
        }) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        }
        for bucket in corrupt_buckets {
            if let Some(path) = cache.shard_bucket_path(&platform, bucket) {
                remove_if_exists(fs, &path)?;
            }
        }
        for (mtime, bucket, bytes) in sub_entries {
            found.push((mtime, LruEntry { platform: platform.clone(), bucket, bytes }));
        }
    }
    heapsort_by(&mut found, |lhs, rhs| {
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

#[optimize(size)]
#[inline(never)]
fn parse_lru(text: &str) -> Option<Vec<LruEntry>> {
    let mut entries: Vec<LruEntry> = Vec::new();
    for line in text.lines() {
        let mut cols = [""; 3];
        if split_cols(line, &mut cols).is_err() {
            return None;
        }
        let [platform, bucket_col, bytes_col] = cols;
        if !is_valid_platform_key(platform) {
            return None;
        }
        let bucket = parse_bucket_hex(bucket_col)?;
        let bytes = parse_canon_u32(bytes_col)?;
        if bytes == 0 {
            return None;
        }
        if entries.iter().any(|kept| kept.bucket == bucket && kept.platform == platform) {
            return None;
        }
        entries.push(LruEntry { platform: platform.into(), bucket, bytes: bytes as usize });
    }
    Some(entries)
}
