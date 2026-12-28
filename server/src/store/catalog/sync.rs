//! Verified on-demand catalog sync over `StoreCacheFs`.

mod error;
mod transfer;
mod web;

pub use self::error::SyncError;
pub use self::transfer::safe_join_url;
use self::transfer::{
    GzSpec, cached_index_signed_at, check_stop, checked_cap, ensure_gz_artifact, ensure_manifest_cached,
    ensure_shard_entry, fetch_bounded, fetch_signed_pair, parse_store_index_opt, read_signed_pair, write_signed_pair,
};
pub use self::web::WebFetcher;
use super::super::extras::ExtrasError;
use super::super::extras::collections::{Collections, MAX_COLLECTIONS_PACKED_BYTES, MAX_CUSTOM_RAW_BYTES};
use super::super::extras::index::{MAX_SHOTS_PACKED_BYTES, RetroIndex, ShotsTable, StoreIndex};
use super::super::extras::ranks::{MAX_RANKS_PACKED_BYTES, RanksTable};
use super::super::extras::shard::{ShardCache, ShardEntry, ShardManifest, shard_bucket, shard_key};
use super::cache_fs::{StoreCacheFs, is_valid_platform_key, read_bounded, write_atomic};
use super::url::is_safe_https_url;
use super::{DescShardTarget, MAX_RETRO_PACKED_BYTES, RetroTable, sanitize_safe_key};
use crate::platform::Fs;
use crate::signature::Key;

/// Minimal bounded synchronous HTTPS getter for store sync.
pub trait StoreFetcher {
    fn fetch_capped(&self, url: &str, max_bytes: usize, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, SyncError>;
}

/// Trusted base URLs and Ed25519 verifying key for store sync.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreSources {
    pub extras_base_url: String,
    pub retro_base_url: String,
    pub pubkey: [u8; 32],
}

/// Verified on-demand store catalog sync coordinator.
#[derive(Clone, Debug)]
pub struct StoreSync {
    sources: StoreSources,
    cache: StoreCacheFs,
}

type ShotsParser = fn(&[u8], Option<&[u8; 32]>) -> Result<ShotsTable, ExtrasError>;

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
    #[inline(never)]
    pub fn load_cached_index(&self, fs: &dyn Fs) -> Result<Option<StoreIndex>, SyncError> {
        let Some(pair) = read_signed_pair(fs, &self.cache.index_path(), &self.cache.index_sig_path())? else {
            return Ok(None);
        };
        Ok(parse_store_index_opt(&pair, self.sources.pubkey))
    }

    /// Downloads, verifies and caches `store.index.tsv` with rollback checks.
    #[inline(never)]
    pub fn refresh_index(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        stop: &dyn Fn() -> bool,
    ) -> Result<StoreIndex, SyncError> {
        let pair =
            fetch_signed_pair(&self.sources.extras_base_url, "store.index.tsv", "store.index.tsv.sig", fetcher, stop)?;
        let parsed = StoreIndex::parse_signed(&pair.body, &pair.sig, &Key(self.sources.pubkey))?;
        if let Some(previous_ts) = cached_index_signed_at(&self.cache, fs, self.sources.pubkey)?
            && parsed.signed_at < previous_ts
        {
            return Err(SyncError::Rollback);
        }
        check_stop(stop)?;
        write_signed_pair(fs, &self.cache.index_path(), &self.cache.index_sig_path(), &pair)?;
        Ok(parsed)
    }

    /// Loads a verified cached `RetroIndex` without network.
    #[inline(never)]
    pub fn load_cached_retro_index(&self, fs: &dyn Fs) -> Result<Option<RetroIndex>, SyncError> {
        let Some(pair) = read_signed_pair(fs, &self.cache.retro_index_path(), &self.cache.retro_index_sig_path())?
        else {
            return Ok(None);
        };
        Ok(RetroIndex::parse_signed(&pair.body, &pair.sig, &Key(self.sources.pubkey)).ok())
    }

    /// Downloads, verifies and caches `tables/index.tsv`.
    #[inline(never)]
    pub fn refresh_retro_index(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        stop: &dyn Fn() -> bool,
    ) -> Result<RetroIndex, SyncError> {
        let pair =
            fetch_signed_pair(&self.sources.retro_base_url, "tables/index.tsv", "tables/index.tsv.sig", fetcher, stop)?;
        let parsed = RetroIndex::parse_signed(&pair.body, &pair.sig, &Key(self.sources.pubkey))?;
        check_stop(stop)?;
        write_signed_pair(fs, &self.cache.retro_index_path(), &self.cache.retro_index_sig_path(), &pair)?;
        Ok(parsed)
    }

    /// Ensures a verified retro platform table from cache or network.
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
        let parser: ShotsParser = match sys {
            "3ds" => ShotsTable::parse_3ds_gz,
            "dsi" => ShotsTable::parse_dsi_gz,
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
        ensure_gz_artifact(fs, fetcher, &spec, stop, parser)
    }

    /// Ensures a verified platform shard manifest from cache or network.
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
        let lookup_key = shard_key(shard_platform, clean_key, None);
        let bucket = shard_bucket(&lookup_key);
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

    /// Loads a previously cached custom collection feed from SD.
    #[inline(never)]
    pub fn load_cached_custom_collection(&self, fs: &dyn Fs, slug: &str) -> Result<Option<Collections>, SyncError> {
        let cache_path = self.cache.custom_collection_path(slug).ok_or(SyncError::InvalidInput)?;
        let Some(bytes) = read_bounded(fs, &cache_path, MAX_CUSTOM_RAW_BYTES)? else {
            return Ok(None);
        };
        Ok(Some(Collections::parse_custom(&bytes)?))
    }
}
