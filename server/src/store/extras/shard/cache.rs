//! Shard manifest verification and bounded LRU shard cache.

use super::super::{ExtrasError, parse_canon_u32, parse_sha256_hex, sha256_matches};
use super::{MAX_SHARD_COMPRESSED_BYTES, MAX_SHARD_RAW_BYTES, SHARD_COUNT, Shard};

/// Maximum bytes allowed for a shard manifest file.
pub const MAX_MANIFEST_BYTES: usize = 65_536;
/// Maximum inflated shards held in the LRU cache.
pub const MAX_KEPT: usize = 4;

const MANIFEST_HEADER: &str = "shard\traw_bytes\tz_bytes\tkeys\ttexts\tsha256";

/// One shard's pinned sizes, counts and SHA-256 digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShardManifestRow {
    pub raw_bytes: u32,
    pub z_bytes: u32,
    pub keys: u32,
    pub texts: u32,
    pub sha256: [u8; 32],
}

/// All 256 pinned shard entries from `desc/<sys>/manifest.tsv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShardManifest {
    rows: Box<[ShardManifestRow; SHARD_COUNT]>,
}

impl ShardManifest {
    /// Parses a 256-row shard manifest.
    pub fn parse(bytes: &[u8]) -> Result<ShardManifest, ExtrasError> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(ExtrasError::TooLarge);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| ExtrasError::InvalidUtf8)?;
        let mut lines = text.lines();
        if lines.next() != Some(MANIFEST_HEADER) {
            return Err(ExtrasError::BadHeader);
        }
        let mut rows = Vec::with_capacity(SHARD_COUNT);
        for (idx, line) in lines.enumerate() {
            if idx >= SHARD_COUNT {
                return Err(ExtrasError::MalformedRow);
            }
            rows.push(parse_manifest_row(idx, line)?);
        }
        let boxed: Box<[ShardManifestRow; SHARD_COUNT]> =
            rows.into_boxed_slice().try_into().map_err(|_| ExtrasError::MalformedRow)?;
        Ok(ShardManifest { rows: boxed })
    }

    /// Verifies `expected_sha256` before parsing the manifest.
    pub fn parse_verified(bytes: &[u8], expected_sha256: &[u8; 32]) -> Result<ShardManifest, ExtrasError> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(ExtrasError::TooLarge);
        }
        if !sha256_matches(bytes, expected_sha256) {
            return Err(ExtrasError::HashMismatch);
        }
        ShardManifest::parse(bytes)
    }

    /// Returns the manifest row for `bucket`.
    pub fn entry(&self, bucket: u8) -> &ShardManifestRow {
        &self.rows[usize::from(bucket)]
    }

    /// Verifies a packed `.z` shard's size and SHA-256.
    pub fn verify_shard(&self, bucket: u8, packed: &[u8]) -> Result<&ShardManifestRow, ExtrasError> {
        if packed.len() > MAX_SHARD_COMPRESSED_BYTES {
            return Err(ExtrasError::TooLarge);
        }
        let row = self.entry(bucket);
        if packed.len() != row.z_bytes as usize {
            return Err(ExtrasError::HashMismatch);
        }
        if !sha256_matches(packed, &row.sha256) {
            return Err(ExtrasError::HashMismatch);
        }
        Ok(row)
    }

    /// Verifies, inflates and cross-checks a packed `.z` shard.
    pub fn open_shard(&self, bucket: u8, platform: &str, packed: &[u8]) -> Result<Shard, ExtrasError> {
        let row = self.verify_shard(bucket, packed)?;
        let shard = Shard::from_zlib(packed)?;
        if shard.platform() != platform {
            return Err(ExtrasError::PlatformMismatch);
        }
        if shard.raw_bytes() != row.raw_bytes as usize
            || shard.key_count() != row.keys as usize
            || shard.text_count() != row.texts as usize
        {
            return Err(ExtrasError::MalformedRow);
        }
        Ok(shard)
    }
}

fn parse_manifest_row(idx: usize, line: &str) -> Result<ShardManifestRow, ExtrasError> {
    let mut cols = line.split('\t');
    let shard_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let raw_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let z_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let keys_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let texts_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let sha_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    if cols.next().is_some() {
        return Err(ExtrasError::MalformedRow);
    }
    let expected_hex = format!("{idx:02x}");
    if shard_col != expected_hex {
        return Err(ExtrasError::UnsortedKeys);
    }
    let raw_bytes = parse_canon_u32(raw_col).ok_or(ExtrasError::MalformedRow)?;
    let z_bytes = parse_canon_u32(z_col).ok_or(ExtrasError::MalformedRow)?;
    if raw_bytes as usize > MAX_SHARD_RAW_BYTES || z_bytes as usize > MAX_SHARD_COMPRESSED_BYTES {
        return Err(ExtrasError::TooLarge);
    }
    let keys = parse_canon_u32(keys_col).ok_or(ExtrasError::MalformedRow)?;
    let texts = parse_canon_u32(texts_col).ok_or(ExtrasError::MalformedRow)?;
    let sha256 = parse_sha256_hex(sha_col).ok_or(ExtrasError::MalformedRow)?;
    Ok(ShardManifestRow { raw_bytes, z_bytes, keys, texts, sha256 })
}

#[derive(Clone, Debug)]
struct CachedShard {
    bucket: u8,
    sha256: Option<[u8; 32]>,
    shard: Shard,
}

/// Bounded LRU cache holding at most `MAX_KEPT` inflated shards.
#[derive(Clone, Debug)]
pub struct ShardCache {
    max_kept: usize,
    entries: Vec<CachedShard>,
}

impl Default for ShardCache {
    fn default() -> ShardCache {
        ShardCache::new()
    }
}

impl ShardCache {
    /// Creates a cache holding at most `MAX_KEPT` shards.
    pub fn new() -> ShardCache {
        ShardCache { max_kept: MAX_KEPT, entries: Vec::new() }
    }

    /// Creates a cache capped at `limit.clamp(1, MAX_KEPT)`.
    pub fn with_limit(limit: usize) -> ShardCache {
        ShardCache { max_kept: limit.clamp(1, MAX_KEPT), entries: Vec::new() }
    }

    /// Looks up a cached shard and marks it most-recent.
    pub fn lookup(&mut self, platform: &str, bucket: u8) -> Option<&Shard> {
        let pos = self.entries.iter().position(|entry| entry.bucket == bucket && entry.shard.platform() == platform)?;
        let entry = self.entries.remove(pos);
        self.entries.push(entry);
        self.entries.last().map(|entry| &entry.shard)
    }

    /// Looks up a verified shard matching `expected_sha256` as MRU.
    pub fn lookup_verified(&mut self, platform: &str, bucket: u8, expected_sha256: &[u8; 32]) -> Option<&Shard> {
        let pos = self.entries.iter().position(|entry| entry.bucket == bucket && entry.shard.platform() == platform)?;
        if self.entries[pos].sha256 != Some(*expected_sha256) {
            self.entries.remove(pos);
            return None;
        }
        let entry = self.entries.remove(pos);
        self.entries.push(entry);
        self.entries.last().map(|entry| &entry.shard)
    }

    /// Inserts or refreshes a shard keyed by `(shard.platform(), bucket)`.
    pub fn insert(&mut self, bucket: u8, shard: Shard) {
        self.insert_inner(bucket, None, shard);
    }

    /// Inserts or refreshes a shard pinned to its verified `sha256`.
    pub fn insert_verified(&mut self, bucket: u8, sha256: [u8; 32], shard: Shard) {
        self.insert_inner(bucket, Some(sha256), shard);
    }

    /// Removes `(platform, bucket)` if cached.
    pub fn remove(&mut self, platform: &str, bucket: u8) -> bool {
        let Some(pos) =
            self.entries.iter().position(|entry| entry.bucket == bucket && entry.shard.platform() == platform)
        else {
            return false;
        };
        self.entries.remove(pos);
        true
    }

    fn insert_inner(&mut self, bucket: u8, sha256: Option<[u8; 32]>, shard: Shard) {
        let platform = shard.platform();
        if let Some(pos) =
            self.entries.iter().position(|entry| entry.bucket == bucket && entry.shard.platform() == platform)
        {
            self.entries.remove(pos);
        } else if self.entries.len() >= self.max_kept {
            self.entries.remove(0);
        }
        self.entries.push(CachedShard { bucket, sha256, shard });
    }

    /// Drops all cached shards and releases their memory.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
    }

    /// Number of shards currently cached.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the cache holds no shards.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Total inflated payload bytes currently held in memory.
    pub fn ram_bytes(&self) -> usize {
        self.entries.iter().map(|entry| entry.shard.raw_bytes()).sum()
    }
}
