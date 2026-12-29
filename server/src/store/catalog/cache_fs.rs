//! Bounded SD cache paths and 2 MiB shard LRU.

mod lru;

use std::io;

use super::super::extras::shard::{Shard, ShardCache, ShardManifest};
use super::Bookmarks;
use super::bookmarks::{self, BookmarkError, BookmarkKey};
use crate::card::{self, app_path, dirs};
use crate::failure::Failure;
use crate::paths;
use crate::platform::Fs;
use crate::storage::PLAY_LATER_FILE;

/// Default SD cache folder under the app's data directory.
pub const DEFAULT_CACHE_ROOT: &str = dirs::STORE;
/// Cross-platform Play later bookmarks file path.
pub const BOOKMARKS_FILE: &str = app_path!("/store/bookmarks.txt");
/// Legacy plain-text 3DS Play later file path.
pub const LEGACY_PLAY_LATER_TXT: &str = app_path!("/play-later.txt");
/// Maximum disk bytes retained across cached `.z` description shards.
pub const SHARD_CACHE_BUDGET: usize = 2 * 1024 * 1024;
/// Maximum bytes read when loading cross-platform bookmarks.
pub const MAX_BOOKMARKS_BYTES: usize = 65_536;

const MAX_PLATFORM_LEN: usize = 32;
const MAX_SLUG_LEN: usize = 64;

/// Validated SD cache root and bounded shard LRU manager.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreCacheFs {
    root: String,
    shard_budget: usize,
}

impl Default for StoreCacheFs {
    fn default() -> StoreCacheFs {
        StoreCacheFs { root: DEFAULT_CACHE_ROOT.into(), shard_budget: SHARD_CACHE_BUDGET }
    }
}

impl StoreCacheFs {
    /// Creates a cache rooted at `root` after validating its path.
    pub fn new(root: &str) -> io::Result<StoreCacheFs> {
        StoreCacheFs::with_shard_budget(root, SHARD_CACHE_BUDGET)
    }

    /// Creates a cache with a custom shard byte cap.
    pub fn with_shard_budget(root: &str, shard_budget: usize) -> io::Result<StoreCacheFs> {
        if shard_budget == 0 || shard_budget > SHARD_CACHE_BUDGET {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let clean = normalize_root(root).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(StoreCacheFs { root: clean.into(), shard_budget })
    }

    /// Normalized SD root path of this cache.
    pub fn root(&self) -> &str {
        &self.root
    }

    /// Configured disk byte limit for cached `.z` shards.
    pub fn shard_budget(&self) -> usize {
        self.shard_budget
    }

    pub fn index_path(&self) -> String {
        format!("{}/store.index.signed", self.root)
    }

    pub fn retro_index_path(&self) -> String {
        format!("{}/retro/index.signed", self.root)
    }

    pub fn retro_ranks_index_path(&self) -> String {
        format!("{}/retro/ranks.index.signed", self.root)
    }

    pub fn retro_table_path(&self, sys: &str) -> Option<String> {
        is_valid_platform_key(sys).then(|| format!("{}/retro/{sys}.tsv.gz", self.root))
    }

    pub fn ranks_path(&self, sys: &str) -> Option<String> {
        is_valid_platform_key(sys).then(|| format!("{}/ranks/{sys}.ranks.tsv.gz", self.root))
    }

    pub fn retro_ranks_path(&self, sys: &str) -> Option<String> {
        is_valid_platform_key(sys).then(|| format!("{}/ranks/retro/{sys}.ranks.tsv.gz", self.root))
    }

    pub fn collections_path(&self) -> String {
        format!("{}/collections.tsv.gz", self.root)
    }

    pub fn shots_path(&self, sys: &str) -> Option<String> {
        is_valid_platform_key(sys).then(|| format!("{}/shots/{sys}.shots.tsv.gz", self.root))
    }

    pub fn shard_manifest_path(&self, sys: &str) -> Option<String> {
        is_valid_platform_key(sys).then(|| format!("{}/desc/{sys}/manifest.tsv", self.root))
    }

    pub fn shard_path(&self, sys: &str, bucket: &str) -> Option<String> {
        (is_valid_platform_key(sys) && is_valid_bucket_hex(bucket))
            .then(|| format!("{}/desc/{sys}/{bucket}.z", self.root))
    }

    pub fn shard_bucket_path(&self, sys: &str, bucket: u8) -> Option<String> {
        is_valid_platform_key(sys).then(|| format!("{}/desc/{sys}/{bucket:02x}.z", self.root))
    }

    pub fn shard_lru_path(&self) -> String {
        format!("{}/desc/lru.tsv", self.root)
    }

    pub fn bookmarks_path(&self) -> String {
        format!("{}/bookmarks.txt", self.root)
    }

    pub fn custom_collection_path(&self, slug: &str) -> Option<String> {
        is_valid_slug(slug).then(|| format!("{}/custom/{slug}.tsv", self.root))
    }

    /// Reads bookmarks, importing `legacy_play_later_path` when absent.
    #[optimize(size)]
    #[inline(never)]
    pub fn load_bookmarks(&self, fs: &dyn Fs, legacy_play_later_path: Option<&str>) -> io::Result<Bookmarks> {
        if let Some(legacy_path) = legacy_play_later_path
            && !is_safe_abs_path(legacy_path)
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if let Some(bytes) = read_bounded(fs, &self.bookmarks_path(), MAX_BOOKMARKS_BYTES)? {
            return Ok(Bookmarks::parse(&String::from_utf8_lossy(&bytes)));
        }
        if let Some(legacy_path) = legacy_play_later_path
            && let Some(bytes) = read_bounded(fs, legacy_path, MAX_BOOKMARKS_BYTES)?
        {
            return Ok(Bookmarks::parse(&String::from_utf8_lossy(&bytes)));
        }
        Ok(Bookmarks::new())
    }

    /// Reads bookmarks, falling back to legacy TSV then txt files.
    #[optimize(size)]
    #[inline(never)]
    pub fn load_bookmarks_migrating(&self, fs: &dyn Fs) -> io::Result<Bookmarks> {
        if let Some(bytes) = read_bounded(fs, &self.bookmarks_path(), MAX_BOOKMARKS_BYTES)? {
            return Ok(Bookmarks::parse(&String::from_utf8_lossy(&bytes)));
        }
        for legacy in [PLAY_LATER_FILE, LEGACY_PLAY_LATER_TXT] {
            if let Some(bytes) = read_bounded(fs, legacy, MAX_BOOKMARKS_BYTES)? {
                return Ok(Bookmarks::parse(&String::from_utf8_lossy(&bytes)));
            }
        }
        Ok(Bookmarks::new())
    }

    /// Reads migrating bookmarks and their turn under the lock.
    #[optimize(size)]
    #[inline(never)]
    pub fn load_bookmarks_with_turn(&self, fs: &dyn Fs) -> io::Result<(Bookmarks, u32)> {
        let _guard = bookmarks::lock();
        let set = self.load_bookmarks_migrating(fs)?;
        Ok((set, bookmarks::turn()))
    }

    #[optimize(size)]
    fn save_bookmarks_locked(&self, fs: &dyn Fs, bookmarks: &Bookmarks) -> io::Result<()> {
        let body = bookmarks.serialize();
        write_atomic(fs, &self.bookmarks_path(), body.as_bytes())?;
        bookmarks::bump_turn();
        Ok(())
    }

    /// Writes `bookmarks` atomically to `<root>/bookmarks.txt`.
    #[optimize(size)]
    #[inline(never)]
    pub fn save_bookmarks(&self, fs: &dyn Fs, bookmarks: &Bookmarks) -> io::Result<()> {
        let _guard = bookmarks::lock();
        self.save_bookmarks_locked(fs, bookmarks)
    }

    /// Toggles `key` under a lock, returning bookmarks and turn.
    #[optimize(size)]
    #[inline(never)]
    pub fn toggle_bookmark_with_turn(
        &self,
        fs: &dyn Fs,
        key: BookmarkKey,
        is_wanted: bool,
    ) -> io::Result<Result<(Bookmarks, u32), BookmarkError>> {
        let _guard = bookmarks::lock();
        let mut set = self.load_bookmarks_migrating(fs)?;
        let changed = if is_wanted {
            match set.add(key) {
                Ok(added) => added,
                Err(err) => return Ok(Err(err)),
            }
        } else {
            set.remove(&key)
        };
        if changed || read_bounded(fs, &self.bookmarks_path(), MAX_BOOKMARKS_BYTES)?.is_none() {
            self.save_bookmarks_locked(fs, &set)?;
        }
        Ok(Ok((set, bookmarks::turn())))
    }

    /// Adds or removes `key` under a lock and persists atomically.
    #[optimize(size)]
    #[inline(never)]
    pub fn toggle_bookmark(
        &self,
        fs: &dyn Fs,
        key: BookmarkKey,
        is_wanted: bool,
    ) -> io::Result<Result<Bookmarks, BookmarkError>> {
        self.toggle_bookmark_with_turn(fs, key, is_wanted).map(|res| res.map(|(set, _)| set))
    }

    /// Stores a compressed shard under the SD LRU budget.
    #[optimize(size)]
    #[inline(never)]
    pub fn put_shard(
        &self,
        fs: &dyn Fs,
        shard_cache: &mut ShardCache,
        platform: &str,
        bucket: u8,
        raw_zlib_bytes: &[u8],
    ) -> io::Result<()> {
        if !is_valid_platform_key(platform) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if raw_zlib_bytes.len() > self.shard_budget {
            return Err(Failure::TooLarge.io(io::ErrorKind::FileTooLarge));
        }
        let shard = Shard::from_zlib(raw_zlib_bytes).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        if shard.platform() != platform {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.store_verified_shard(fs, shard_cache, platform, bucket, raw_zlib_bytes, shard)
    }

    /// Stores an already-verified shard under the SD LRU budget.
    pub(crate) fn store_verified_shard(
        &self,
        fs: &dyn Fs,
        shard_cache: &mut ShardCache,
        platform: &str,
        bucket: u8,
        raw_zlib_bytes: &[u8],
        shard: Shard,
    ) -> io::Result<()> {
        lru::store_verified_shard(self, fs, shard_cache, platform, bucket, raw_zlib_bytes, shard)
    }

    /// Looks up a shard in RAM then SD cache.
    pub fn load_shard<'a>(
        &self,
        fs: &dyn Fs,
        shard_cache: &'a mut ShardCache,
        platform: &str,
        bucket: u8,
        expected_sha256: &[u8; 32],
    ) -> io::Result<Option<&'a Shard>> {
        lru::load_verified_shard(self, fs, shard_cache, None, platform, bucket, expected_sha256)
    }

    /// Looks up a shard verified against a full `ShardManifest`.
    pub(crate) fn load_manifest_shard<'a>(
        &self,
        fs: &dyn Fs,
        shard_cache: &'a mut ShardCache,
        manifest: &ShardManifest,
        platform: &str,
        bucket: u8,
    ) -> io::Result<Option<&'a Shard>> {
        let sha256 = manifest.entry(bucket).sha256;
        lru::load_verified_shard(self, fs, shard_cache, Some(manifest), platform, bucket, &sha256)
    }

    /// Total bytes tracked by the shard LRU on SD.
    pub fn tracked_shard_bytes(&self, fs: &dyn Fs) -> io::Result<usize> {
        lru::tracked_bytes(self, fs)
    }
}

/// Whether `sys` is a safe `[a-z0-9-]+` platform key.
pub fn is_valid_platform_key(sys: &str) -> bool {
    is_dash_token(sys, MAX_PLATFORM_LEN)
}

/// Whether `bucket` is a lowercase 2-hex shard bucket (`00..=ff`).
pub fn is_valid_bucket_hex(bucket: &str) -> bool {
    parse_bucket_hex(bucket).is_some()
}

/// Whether `slug` is a safe `[a-z0-9-]+` custom feed slug.
pub fn is_valid_slug(slug: &str) -> bool {
    is_dash_token(slug, MAX_SLUG_LEN)
}

/// Reads at most `max_bytes`, returning `Ok(None)` when absent.
#[optimize(size)]
#[inline(never)]
pub fn read_bounded(fs: &dyn Fs, path: &str, max_bytes: usize) -> io::Result<Option<Vec<u8>>> {
    if !is_safe_abs_path(path) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    match card::read_kept(fs, path, max_bytes as u64) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Atomically writes `bytes`, creating parents and cleaning failed parts.
#[optimize(size)]
#[inline(never)]
pub fn write_atomic(fs: &dyn Fs, path: &str, bytes: &[u8]) -> io::Result<()> {
    if !is_safe_abs_path(path) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let parent = paths::parent(path);
    if parent != "/" {
        card::ensure_dirs(fs, parent)?;
    }
    if let Err(err) = card::write_whole(fs, path, bytes) {
        card::discard(fs, &card::part_path(path));
        return Err(err);
    }
    Ok(())
}

/// Removes `path` when present, ignoring `NotFound`.
#[optimize(size)]
#[inline(never)]
pub fn remove_if_exists(fs: &dyn Fs, path: &str) -> io::Result<()> {
    if !is_safe_abs_path(path) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    match card::remove_kept(fs, path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn normalize_root(root: &str) -> Option<&str> {
    if !root.starts_with('/') || root.contains('\\') {
        return None;
    }
    let trimmed = root.trim_end_matches('/');
    is_safe_abs_path(trimmed).then_some(trimmed)
}

fn is_safe_abs_path(path: &str) -> bool {
    if !path.starts_with('/') || path == "/" || path.ends_with('/') || path.contains('\\') {
        return false;
    }
    path[1..].split('/').all(paths::is_valid_name)
}

fn is_dash_token(text: &str, max_len: usize) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > max_len {
        return false;
    }
    let is_alnum = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    is_alnum(bytes[0]) && is_alnum(bytes[bytes.len() - 1]) && bytes.iter().all(|&byte| is_alnum(byte) || byte == b'-')
}

pub(super) fn parse_bucket_hex(bucket: &str) -> Option<u8> {
    let bytes = bucket.as_bytes();
    if bytes.len() != 2 {
        return None;
    }
    let hi = lower_hex_nibble(bytes[0])?;
    let lo = lower_hex_nibble(bytes[1])?;
    Some((hi << 4) | lo)
}

fn lower_hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}
