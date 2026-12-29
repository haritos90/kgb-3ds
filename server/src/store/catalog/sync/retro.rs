//! Retro table and retro ranks index sync helpers.

use super::bundle::{parse_retro_index_opt, read_signed_bundle, write_signed_bundle_if_changed};
use super::transfer::{
    GzSpec, check_stop, checked_cap, ensure_gz_artifact, fetch_signed_pair, read_cached_gz_artifact,
};
use super::{StoreFetcher, StoreSync, SyncError};
use crate::homebrew::fetch::FetchError;
use crate::platform::Fs;
use crate::signature::Key;
use crate::store::catalog::{MAX_RETRO_PACKED_BYTES, RetroTable};
use crate::store::extras::index::RetroIndex;
use crate::store::extras::ranks::{MAX_RANKS_PACKED_BYTES, RanksTable};
use crate::store::extras::{ExtrasError, sha256_matches};

const RETRO_RANKS_SUFFIX: &str = ".ranks";

fn is_retro_tables_index(index: &RetroIndex) -> bool {
    !index.entries().iter().any(|entry| entry.table.ends_with(RETRO_RANKS_SUFFIX))
}

fn is_retro_ranks_index(index: &RetroIndex) -> bool {
    !index.is_empty() && index.entries().iter().all(|entry| entry.table.ends_with(RETRO_RANKS_SUFFIX))
}

fn is_abort(err: &SyncError) -> bool {
    matches!(err, SyncError::Cancelled)
        || matches!(err, SyncError::Network(inner) if matches!(inner.as_ref(), FetchError::NoNetwork))
}

impl StoreSync {
    /// Loads a verified cached `RetroIndex` without network.
    #[optimize(size)]
    #[inline(never)]
    pub fn load_cached_retro_index(&self, fs: &dyn Fs) -> Result<Option<RetroIndex>, SyncError> {
        let Some(pair) = read_signed_bundle(fs, &self.cache.retro_index_path())? else {
            return Ok(None);
        };
        Ok(parse_retro_index_opt(&pair, self.sources.retro_pubkey).filter(is_retro_tables_index))
    }

    /// Downloads, verifies and caches `tables/index.tsv` with optional pin.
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
    pub(super) fn refresh_retro_index_opt(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        expected_sha256: Option<[u8; 32]>,
        allow_cached_pin: bool,
        stop: &dyn Fn() -> bool,
    ) -> Result<RetroIndex, SyncError> {
        self.refresh_retro_index_changed(fs, fetcher, expected_sha256, allow_cached_pin, stop).map(|(index, _)| index)
    }

    #[optimize(size)]
    #[inline(never)]
    fn refresh_retro_index_changed(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        expected_sha256: Option<[u8; 32]>,
        allow_cached_pin: bool,
        stop: &dyn Fn() -> bool,
    ) -> Result<(RetroIndex, bool), SyncError> {
        check_stop(stop)?;
        if allow_cached_pin
            && let Some(want) = expected_sha256
            && let Some(cached) = read_signed_bundle(fs, &self.cache.retro_index_path())?
            && sha256_matches(&cached.body, &want)
            && let Some(parsed) =
                parse_retro_index_opt(&cached, self.sources.retro_pubkey).filter(is_retro_tables_index)
        {
            return Ok((parsed, false));
        }
        let pair =
            fetch_signed_pair(&self.sources.retro_base_url, "tables/index.tsv", "tables/index.tsv.sig", fetcher, stop)?;
        let parsed = RetroIndex::parse_signed(&pair.body, &pair.sig, &Key(self.sources.retro_pubkey))?;
        if !is_retro_tables_index(&parsed) {
            return Err(SyncError::Extras(ExtrasError::MalformedRow));
        }
        if let Some(want) = expected_sha256
            && !sha256_matches(&pair.body, &want)
        {
            return Err(SyncError::Extras(ExtrasError::HashMismatch));
        }
        check_stop(stop)?;
        let changed = write_signed_bundle_if_changed(fs, &self.cache.retro_index_path(), &pair)?;
        Ok((parsed, changed))
    }

    /// Refreshes `tables/index.tsv`, applying any cached `StoreIndex` pin.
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

    /// Loads a verified cached retro ranks index without network.
    #[optimize(size)]
    #[inline(never)]
    pub fn load_cached_retro_ranks_index(&self, fs: &dyn Fs) -> Result<Option<RetroIndex>, SyncError> {
        let Some(pair) = read_signed_bundle(fs, &self.cache.retro_ranks_index_path())? else {
            return Ok(None);
        };
        Ok(parse_retro_index_opt(&pair, self.sources.retro_pubkey).filter(is_retro_ranks_index))
    }

    /// Downloads, verifies and caches `tables/ranks.index.tsv`.
    #[optimize(size)]
    pub fn refresh_retro_ranks_index(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        stop: &dyn Fn() -> bool,
    ) -> Result<RetroIndex, SyncError> {
        self.refresh_retro_ranks_index_changed(fs, fetcher, stop).map(|(index, _)| index)
    }

    #[optimize(size)]
    #[inline(never)]
    fn refresh_retro_ranks_index_changed(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        stop: &dyn Fn() -> bool,
    ) -> Result<(RetroIndex, bool), SyncError> {
        check_stop(stop)?;
        let pair = fetch_signed_pair(
            &self.sources.retro_base_url,
            "tables/ranks.index.tsv",
            "tables/ranks.index.tsv.sig",
            fetcher,
            stop,
        )?;
        let parsed = RetroIndex::parse_signed(&pair.body, &pair.sig, &Key(self.sources.retro_pubkey))?;
        if !is_retro_ranks_index(&parsed) {
            return Err(SyncError::Extras(ExtrasError::MalformedRow));
        }
        check_stop(stop)?;
        let changed = write_signed_bundle_if_changed(fs, &self.cache.retro_ranks_index_path(), &pair)?;
        Ok((parsed, changed))
    }

    /// Ensures a verified retro table from cache or network.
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

    /// Ensures verified retro ranks from cache or network.
    #[optimize(size)]
    #[inline(never)]
    pub fn ensure_retro_ranks(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn StoreFetcher,
        index: &RetroIndex,
        sys: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<RanksTable, SyncError> {
        let cache_path = self.cache.retro_ranks_path(sys).ok_or(SyncError::InvalidInput)?;
        let entry = index.ranks_for(sys).ok_or(SyncError::NotPublished)?;
        let packed_cap = checked_cap(entry.packed, MAX_RANKS_PACKED_BYTES)?;
        let rel_path = format!("tables/{}.tsv.gz", entry.table);
        let spec = GzSpec {
            base_url: &self.sources.retro_base_url,
            rel_path: &rel_path,
            cache_path: &cache_path,
            packed_cap,
            packed_sha256: None,
            raw_sha256: &entry.sha256,
        };
        ensure_gz_artifact(fs, fetcher, &spec, stop, RanksTable::parse_gz)
    }

    /// Loads verified cached retro ranks without network.
    #[optimize(size)]
    #[inline(never)]
    pub fn load_cached_retro_ranks(
        &self,
        fs: &dyn Fs,
        index: &RetroIndex,
        sys: &str,
    ) -> Result<Option<RanksTable>, SyncError> {
        let cache_path = self.cache.retro_ranks_path(sys).ok_or(SyncError::InvalidInput)?;
        let Some(entry) = index.ranks_for(sys) else { return Ok(None) };
        let packed_cap = checked_cap(entry.packed, MAX_RANKS_PACKED_BYTES)?;
        let spec = GzSpec::cached(&cache_path, packed_cap, None, &entry.sha256);
        read_cached_gz_artifact(fs, &spec, RanksTable::parse_gz)
    }

    /// Refreshes the three signed indexes without preloading platform tables.
    #[optimize(size)]
    #[inline(never)]
    pub fn refresh_signed_indexes(&self, fs: &dyn Fs, fetcher: &dyn StoreFetcher, stop: &dyn Fn() -> bool) -> bool {
        if stop() {
            return false;
        }
        let mut changed = false;
        let refreshed_extras = match self.refresh_index_changed(fs, fetcher, stop) {
            Ok((_, index_changed)) => {
                changed |= index_changed;
                true
            }
            Err(ref err) if is_abort(err) => return false,
            Err(_) => false,
        };
        if stop() {
            return changed;
        }
        if let Ok(pin) = self.pinned_retro_index_sha256(fs) {
            match self.refresh_retro_index_changed(fs, fetcher, pin, refreshed_extras, stop) {
                Ok((_, retro_changed)) => changed |= retro_changed,
                Err(ref err) if is_abort(err) => return changed,
                Err(_) => {}
            }
        }
        if stop() {
            return changed;
        }
        if let Ok((_, ranks_changed)) = self.refresh_retro_ranks_index_changed(fs, fetcher, stop) {
            changed |= ranks_changed;
        }
        changed
    }
}
