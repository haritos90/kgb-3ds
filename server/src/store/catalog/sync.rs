//! Verified on-demand catalog sync over `StoreCacheFs`.

mod bundle;
mod error;
pub mod loader;
mod media;
mod transfer;
mod web;

use std::io;

use self::bundle::{
    cached_retro_index_pin, check_index_rollback, parse_retro_index_opt, parse_store_index_opt, read_signed_bundle,
    write_signed_bundle,
};
pub use self::error::SyncError;
pub use self::transfer::safe_join_url;
use self::transfer::{
    GzSpec, check_stop, checked_cap, ensure_gz_artifact, ensure_manifest_cached, ensure_shard_entry, fetch_bounded,
    fetch_signed_pair, read_cached_gz_artifact,
};
pub use self::web::WebFetcher;
use super::super::extras::collections::{Collections, MAX_COLLECTIONS_PACKED_BYTES, MAX_CUSTOM_RAW_BYTES};
use super::super::extras::index::{MAX_SHOTS_PACKED_BYTES, RetroIndex, ShotsTable, StoreIndex};
use super::super::extras::ranks::{MAX_RANKS_PACKED_BYTES, RanksTable};
use super::super::extras::shard::{ShardCache, ShardEntry, ShardManifest, shard_bucket, shard_key, shard_lookup_key};
use super::super::extras::{ExtrasError, sha256_matches};
use super::cache_fs::{StoreCacheFs, is_valid_platform_key, read_bounded, remove_if_exists, write_atomic};
use super::url::is_safe_https_url;
use super::{DescShardTarget, MAX_RETRO_PACKED_BYTES, RetroTable, sanitize_safe_key};
use crate::platform::Fs;
use crate::signature::{EXTRAS_KEY, Key, RETRO_KEY};

/// Published base URL for optional Store extras.
pub const EXTRAS_BASE_URL: &str = "https://raw.githubusercontent.com/haritos90/kgb-store-extras/main";
/// Published base URL for retro platform tables.
pub const RETRO_BASE_URL: &str = "https://raw.githubusercontent.com/haritos90/retro-games-info/main";

/// Minimal bounded synchronous HTTPS getter for store sync.
pub trait StoreFetcher {
    fn fetch_capped(&self, url: &str, max_bytes: usize, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, SyncError>;
}

/// Trusted base URLs and per-repo Ed25519 verifying keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreSources {
    pub extras_base_url: String,
    pub retro_base_url: String,
    pub extras_pubkey: Option<[u8; 32]>,
    pub retro_pubkey: [u8; 32],
}

impl StoreSources {
    /// Production catalog sources with pinned extras and retro keys.
    #[optimize(size)]
    pub fn production() -> StoreSources {
        StoreSources::with_keys(Some(EXTRAS_KEY.0), RETRO_KEY.0)
    }

    /// Published catalog base URLs paired with explicit per-repo verifying keys.
    #[optimize(size)]
    pub fn with_keys(extras_pubkey: Option<[u8; 32]>, retro_pubkey: [u8; 32]) -> StoreSources {
        StoreSources {
            extras_base_url: EXTRAS_BASE_URL.into(),
            retro_base_url: RETRO_BASE_URL.into(),
            extras_pubkey,
            retro_pubkey,
        }
    }
}

/// Verified on-demand store catalog sync coordinator.
#[derive(Clone, Debug)]
pub struct StoreSync {
    sources: StoreSources,
    cache: StoreCacheFs,
}

impl StoreSync {
    /// Creates a coordinator using `sources` and `cache`.
    pub fn new(sources: StoreSources, cache: StoreCacheFs) -> StoreSync {
        StoreSync { sources, cache }
    }

    pub fn sources(&self) -> &StoreSources {
        &self.sources
    }

    pub fn cache(&self) -> &StoreCacheFs {
        &self.cache
    }

    /// Loads a verified cached `StoreIndex` without network.
    #[optimize(size)]
    #[inline(never)]
    pub fn load_cached_index(&self, fs: &dyn Fs) -> Result<Option<StoreIndex>, SyncError> {
        let Some(pubkey) = self.sources.extras_pubkey else {
            return Ok(None);
        };
        let Some(pair) = read_signed_bundle(fs, &self.cache.index_path())? else {
            return Ok(None);
        };
        Ok(parse_store_index_opt(&pair, pubkey))
    }

    /// Downloads, verifies and caches `store.index.tsv` with rollback checks.
    #[optimize(size)]
    #[inline(never)]
    pub fn refresh_index(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        stop: &dyn Fn() -> bool,
    ) -> Result<StoreIndex, SyncError> {
        let Some(pubkey) = self.sources.extras_pubkey else {
            return Err(SyncError::NotPublished);
        };
        check_stop(stop)?;
        let pair =
            fetch_signed_pair(&self.sources.extras_base_url, "store.index.tsv", "store.index.tsv.sig", fetcher, stop)?;
        let parsed = StoreIndex::parse_signed(&pair.body, &pair.sig, &Key(pubkey))?;
        check_index_rollback(&self.cache, fs, pubkey, parsed.signed_at, &pair.body)?;
        check_stop(stop)?;
        write_signed_bundle(fs, &self.cache.index_path(), &pair)?;
        Ok(parsed)
    }

    /// Reads optional `retro_index_sha256` pinned by cached verified `StoreIndex`.
    #[optimize(size)]
    #[inline(never)]
    pub fn pinned_retro_index_sha256(&self, fs: &dyn Fs) -> Result<Option<[u8; 32]>, SyncError> {
        let Some(pubkey) = self.sources.extras_pubkey else {
            return Ok(None);
        };
        cached_retro_index_pin(&self.cache, fs, pubkey)
    }

    /// Loads a verified cached `RetroIndex` without network.
    #[optimize(size)]
    #[inline(never)]
    pub fn load_cached_retro_index(&self, fs: &dyn Fs) -> Result<Option<RetroIndex>, SyncError> {
        let Some(pair) = read_signed_bundle(fs, &self.cache.retro_index_path())? else {
            return Ok(None);
        };
        Ok(parse_retro_index_opt(&pair, self.sources.retro_pubkey))
    }

    /// Downloads, verifies and caches `tables/index.tsv` with optional SHA-256 pin.
    #[optimize(size)]
    pub fn refresh_retro_index(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        expected_sha256: Option<[u8; 32]>,
        stop: &dyn Fn() -> bool,
    ) -> Result<RetroIndex, SyncError> {
        self.refresh_retro_index_opt(fs, fetcher, expected_sha256, true, stop)
    }

    #[optimize(size)]
    #[inline(never)]
    fn refresh_retro_index_opt(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        expected_sha256: Option<[u8; 32]>,
        allow_cached_pin: bool,
        stop: &dyn Fn() -> bool,
    ) -> Result<RetroIndex, SyncError> {
        check_stop(stop)?;
        if allow_cached_pin
            && let Some(want) = expected_sha256
            && let Some(cached) = read_signed_bundle(fs, &self.cache.retro_index_path())?
            && sha256_matches(&cached.body, &want)
            && let Some(parsed) = parse_retro_index_opt(&cached, self.sources.retro_pubkey)
        {
            return Ok(parsed);
        }
        let pair =
            fetch_signed_pair(&self.sources.retro_base_url, "tables/index.tsv", "tables/index.tsv.sig", fetcher, stop)?;
        let parsed = RetroIndex::parse_signed(&pair.body, &pair.sig, &Key(self.sources.retro_pubkey))?;
        if let Some(want) = expected_sha256
            && !sha256_matches(&pair.body, &want)
        {
            return Err(SyncError::Extras(ExtrasError::HashMismatch));
        }
        check_stop(stop)?;
        write_signed_bundle(fs, &self.cache.retro_index_path(), &pair)?;
        Ok(parsed)
    }

    /// Refreshes `tables/index.tsv`, applying any pin from cached `StoreIndex`.
    #[optimize(size)]
    #[inline(never)]
    pub fn refresh_retro_index_pinned(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        stop: &dyn Fn() -> bool,
    ) -> Result<RetroIndex, SyncError> {
        check_stop(stop)?;
        let expected = self.pinned_retro_index_sha256(fs)?;
        self.refresh_retro_index_opt(fs, fetcher, expected, true, stop)
    }

    /// Ensures a verified retro platform table from cache or network.
    #[optimize(size)]
    #[inline(never)]
    pub fn ensure_retro_table(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        index: &RetroIndex,
        sys: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<RetroTable, SyncError> {
        let cache_path = self.cache.retro_table_path(sys).ok_or(SyncError::InvalidInput)?;
        let entry = index.entry(sys).ok_or(SyncError::NotPublished)?;
        let packed_cap = checked_cap(entry.packed, MAX_RETRO_PACKED_BYTES)?;
        let rel_path = format!("tables/{sys}.tsv.gz");
        let spec = GzSpec {
            base_url: &self.sources.retro_base_url,
            rel_path: &rel_path,
            cache_path: &cache_path,
            packed_cap,
            packed_sha256: None,
            raw_sha256: &entry.sha256,
        };
        ensure_gz_artifact(fs, fetcher, &spec, stop, |packed, sha| RetroTable::parse_gz(sys, packed, sha))
    }

    /// Ensures a verified platform ranks table from cache or network.
    #[optimize(size)]
    #[inline(never)]
    pub fn ensure_ranks(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        index: &StoreIndex,
        sys: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<RanksTable, SyncError> {
        let cache_path = self.cache.ranks_path(sys).ok_or(SyncError::InvalidInput)?;
        let entry = index.ranks(sys).ok_or(SyncError::NotPublished)?;
        let packed_cap = checked_cap(entry.packed_bytes, MAX_RANKS_PACKED_BYTES)?;
        let spec = GzSpec {
            base_url: &self.sources.extras_base_url,
            rel_path: &entry.path,
            cache_path: &cache_path,
            packed_cap,
            packed_sha256: entry.packed_sha256.as_ref(),
            raw_sha256: &entry.raw_sha256,
        };
        ensure_gz_artifact(fs, fetcher, &spec, stop, RanksTable::parse_gz)
    }

    /// Ensures verified curated collections from cache or network.
    #[optimize(size)]
    #[inline(never)]
    pub fn ensure_collections(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        index: &StoreIndex,
        stop: &dyn Fn() -> bool,
    ) -> Result<Collections, SyncError> {
        let entry = index.collections().ok_or(SyncError::NotPublished)?;
        let packed_cap = checked_cap(entry.packed_bytes, MAX_COLLECTIONS_PACKED_BYTES)?;
        let cache_path = self.cache.collections_path();
        let spec = GzSpec {
            base_url: &self.sources.extras_base_url,
            rel_path: &entry.path,
            cache_path: &cache_path,
            packed_cap,
            packed_sha256: entry.packed_sha256.as_ref(),
            raw_sha256: &entry.raw_sha256,
        };
        ensure_gz_artifact(fs, fetcher, &spec, stop, Collections::parse_gz)
    }

    /// Ensures a verified screenshot table from cache or network.
    #[optimize(size)]
    #[inline(never)]
    pub fn ensure_shots(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        index: &StoreIndex,
        sys: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<ShotsTable, SyncError> {
        let cache_path = self.cache.shots_path(sys).ok_or(SyncError::InvalidInput)?;
        let entry = index.shots(sys).ok_or(SyncError::NotPublished)?;
        let is_3ds = match sys {
            "3ds" => true,
            "dsi" => false,
            _ => return Err(SyncError::Extras(ExtrasError::PlatformMismatch)),
        };
        let packed_cap = checked_cap(entry.packed_bytes, MAX_SHOTS_PACKED_BYTES)?;
        let spec = GzSpec {
            base_url: &self.sources.extras_base_url,
            rel_path: &entry.path,
            cache_path: &cache_path,
            packed_cap,
            packed_sha256: entry.packed_sha256.as_ref(),
            raw_sha256: &entry.raw_sha256,
        };
        ensure_gz_artifact(fs, fetcher, &spec, stop, |packed, sha| {
            if is_3ds { ShotsTable::parse_3ds_gz(packed, sha) } else { ShotsTable::parse_dsi_gz(packed, sha) }
        })
    }

    /// Ensures a verified platform shard manifest from cache or network.
    #[optimize(size)]
    #[inline(never)]
    pub fn ensure_shard_manifest(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        index: &StoreIndex,
        shard_platform: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<ShardManifest, SyncError> {
        if !is_valid_platform_key(shard_platform) {
            return Err(SyncError::InvalidInput);
        }
        let desc = index.desc(shard_platform).ok_or(SyncError::NotPublished)?;
        ensure_manifest_cached(
            &self.cache,
            &self.sources.extras_base_url,
            fs,
            fetcher,
            shard_platform,
            &desc.manifest_sha256,
            stop,
        )
    }

    /// Ensures a verified description shard and looks up `key`.
    #[expect(clippy::too_many_arguments, reason = "explicit dependencies avoid hidden global state")]
    #[optimize(size)]
    #[inline(never)]
    pub fn ensure_desc_shard(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        shard_cache: &mut ShardCache,
        index: &StoreIndex,
        shard_platform: &str,
        key: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<ShardEntry>, SyncError> {
        if !is_valid_platform_key(shard_platform) {
            return Err(SyncError::InvalidInput);
        }
        let clean_key = sanitize_safe_key(key).ok_or(SyncError::InvalidInput)?;
        let bucket = shard_bucket(&shard_key(shard_platform, clean_key, None));
        let lookup_key = shard_lookup_key(shard_platform, clean_key);
        let manifest = self.ensure_shard_manifest(fs, fetcher, index, shard_platform, stop)?;
        ensure_shard_entry(
            &self.cache,
            &self.sources.extras_base_url,
            fs,
            fetcher,
            shard_cache,
            &manifest,
            shard_platform,
            bucket,
            &lookup_key,
            stop,
        )
    }

    /// Ensures a verified description shard for a resolved target.
    #[optimize(size)]
    #[inline(never)]
    pub fn ensure_desc_target(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        shard_cache: &mut ShardCache,
        index: &StoreIndex,
        target: &DescShardTarget,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<ShardEntry>, SyncError> {
        let manifest = self.ensure_shard_manifest(fs, fetcher, index, target.shard_platform, stop)?;
        ensure_shard_entry(
            &self.cache,
            &self.sources.extras_base_url,
            fs,
            fetcher,
            shard_cache,
            &manifest,
            target.shard_platform,
            target.bucket,
            &target.lookup_key,
            stop,
        )
    }

    /// Downloads, validates and caches a custom HTTPS collection feed.
    #[optimize(size)]
    #[inline(never)]
    pub fn fetch_custom_collection(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        slug: &str,
        url: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<Collections, SyncError> {
        let cache_path = self.cache.custom_collection_path(slug).ok_or(SyncError::InvalidInput)?;
        if !is_safe_https_url(url) {
            return Err(SyncError::UnsafeUrl);
        }
        check_stop(stop)?;
        let bytes = fetch_bounded(fetcher, url, MAX_CUSTOM_RAW_BYTES, stop)?;
        let parsed = Collections::parse_custom(&bytes)?;
        check_stop(stop)?;
        write_atomic(fs, &cache_path, &bytes)?;
        Ok(parsed)
    }

    /// Loads a cached custom collection feed, purging corrupt files.
    #[optimize(size)]
    #[inline(never)]
    pub fn load_cached_custom_collection(&self, fs: &dyn Fs, slug: &str) -> Result<Option<Collections>, SyncError> {
        let cache_path = self.cache.custom_collection_path(slug).ok_or(SyncError::InvalidInput)?;
        let bytes = match read_bounded(fs, &cache_path, MAX_CUSTOM_RAW_BYTES) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Ok(None),
            Err(err) if err.kind() == io::ErrorKind::FileTooLarge => {
                remove_if_exists(fs, &cache_path)?;
                return Ok(None);
            }
            Err(err) => return Err(SyncError::Io(err)),
        };
        if let Ok(parsed) = Collections::parse_custom(&bytes) {
            Ok(Some(parsed))
        } else {
            remove_if_exists(fs, &cache_path)?;
            Ok(None)
        }
    }

    /// Loads a verified cached retro table without network.
    #[optimize(size)]
    #[inline(never)]
    pub fn load_cached_retro_table(
        &self,
        fs: &dyn Fs,
        index: &RetroIndex,
        sys: &str,
    ) -> Result<Option<RetroTable>, SyncError> {
        let cache_path = self.cache.retro_table_path(sys).ok_or(SyncError::InvalidInput)?;
        let Some(entry) = index.entry(sys) else { return Ok(None) };
        let packed_cap = checked_cap(entry.packed, MAX_RETRO_PACKED_BYTES)?;
        let spec = GzSpec::cached(&cache_path, packed_cap, None, &entry.sha256);
        read_cached_gz_artifact(fs, &spec, |packed, sha| RetroTable::parse_gz(sys, packed, sha))
    }

    /// Loads a verified cached ranks table without network.
    #[optimize(size)]
    #[inline(never)]
    pub fn load_cached_ranks(
        &self,
        fs: &dyn Fs,
        index: &StoreIndex,
        sys: &str,
    ) -> Result<Option<RanksTable>, SyncError> {
        let cache_path = self.cache.ranks_path(sys).ok_or(SyncError::InvalidInput)?;
        let Some(entry) = index.ranks(sys) else { return Ok(None) };
        let packed_cap = checked_cap(entry.packed_bytes, MAX_RANKS_PACKED_BYTES)?;
        let spec = GzSpec::cached(&cache_path, packed_cap, entry.packed_sha256.as_ref(), &entry.raw_sha256);
        read_cached_gz_artifact(fs, &spec, RanksTable::parse_gz)
    }

    /// Loads verified cached curated collections without network.
    #[optimize(size)]
    #[inline(never)]
    pub fn load_cached_collections(&self, fs: &dyn Fs, index: &StoreIndex) -> Result<Option<Collections>, SyncError> {
        let Some(entry) = index.collections() else { return Ok(None) };
        let packed_cap = checked_cap(entry.packed_bytes, MAX_COLLECTIONS_PACKED_BYTES)?;
        let cache_path = self.cache.collections_path();
        let spec = GzSpec::cached(&cache_path, packed_cap, entry.packed_sha256.as_ref(), &entry.raw_sha256);
        read_cached_gz_artifact(fs, &spec, Collections::parse_gz)
    }
}
