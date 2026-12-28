//! Master manifest parsers, Ed25519 verification and shot pointer tables.

mod gzip;
mod retro;
mod shots;

use std::cmp::Ordering;

pub(crate) use gzip::decompress_zlib_bounded;
pub use gzip::{MAX_GZIP_MEMBERS, decompress_gzip_bounded};
pub use retro::{RetroIndex, RetroIndexEntry};
pub use shots::{MAX_SHOTS_PACKED_BYTES, MAX_SHOTS_RAW_BYTES, ShotsTable};

use super::super::words::is_hidden;
use super::shard::{MAX_SHARD_COMPRESSED_BYTES, MAX_SHARD_RAW_BYTES, SHARD_COUNT};
use super::{ExtrasError, is_commit_sha, is_slug_ascii, parse_canon_u32, parse_canon_u64, parse_sha256_hex};
use crate::signature::Key;

/// Maximum bytes allowed for an index manifest file.
pub const MAX_INDEX_BYTES: usize = 65_536;

const STORE_INDEX_HEADER: &str = "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra";
const DSDB_URL_TEMPLATE: &str =
    "https://raw.githubusercontent.com/ghost-land/3dsdb/{commit}/db/3ds/{folder}/{id}/screenshots/screenshot_{n}.jpg";
const MAX_PLATFORM_LEN: usize = 24;
const MAX_PATH_LEN: usize = 128;

/// One platform's 256-shard manifest entry in `store.index.tsv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DescIndexEntry {
    pub platform: String,
    pub manifest_sha256: [u8; 32],
    pub raw_bytes: u64,
    pub packed_bytes: u64,
    pub count: u32,
    pub shards: u32,
    pub max_raw: u32,
    pub max_z: u32,
    pub with_desc: u32,
    pub with_shots: u32,
}

/// One gzipped shots or ranks artifact row in `store.index.tsv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtifactIndexEntry {
    pub platform: String,
    pub raw_sha256: [u8; 32],
    pub packed_sha256: Option<[u8; 32]>,
    pub raw_bytes: u64,
    pub packed_bytes: u64,
    pub count: u32,
    pub path: String,
}

/// The `collections` artifact entry in `store.index.tsv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionsIndexEntry {
    pub raw_sha256: [u8; 32],
    pub packed_sha256: Option<[u8; 32]>,
    pub raw_bytes: u64,
    pub packed_bytes: u64,
    pub collections: u32,
    pub entries: u32,
    pub path: String,
}

/// Parsed master manifest from `store.index.tsv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreIndex {
    pub schema_version: u32,
    pub signed_at: u64,
    pub dsdb_commit: String,
    pub dsdb_url_template: String,
    desc: Vec<DescIndexEntry>,
    shots: Vec<ArtifactIndexEntry>,
    collections: Option<CollectionsIndexEntry>,
    ranks: Vec<ArtifactIndexEntry>,
}

impl StoreIndex {
    /// Parses `store.index.tsv` without checking an external signature.
    pub fn parse(bytes: &[u8]) -> Result<StoreIndex, ExtrasError> {
        if bytes.len() > MAX_INDEX_BYTES {
            return Err(ExtrasError::TooLarge);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| ExtrasError::InvalidUtf8)?;
        let mut lines = text.lines();
        if lines.next() != Some(STORE_INDEX_HEADER) {
            return Err(ExtrasError::BadHeader);
        }

        let mut builder = StoreIndexBuilder::default();
        for line in lines {
            builder.add_line(line)?;
        }
        builder.finish()
    }

    /// Verifies `signature` under `key` before parsing `store.index.tsv`.
    pub fn parse_signed(bytes: &[u8], signature: &[u8], key: &Key) -> Result<StoreIndex, ExtrasError> {
        if bytes.len() > MAX_INDEX_BYTES {
            return Err(ExtrasError::TooLarge);
        }
        if !key.has_signed(bytes, signature) {
            return Err(ExtrasError::BadSignature);
        }
        StoreIndex::parse(bytes)
    }

    /// Looks up a platform's `desc` manifest entry.
    pub fn desc(&self, platform: &str) -> Option<&DescIndexEntry> {
        let pos = self.desc.binary_search_by(|row| row.platform.as_str().cmp(platform)).ok()?;
        self.desc.get(pos)
    }

    /// Looks up a platform's `shots` table entry.
    pub fn shots(&self, platform: &str) -> Option<&ArtifactIndexEntry> {
        let pos = self.shots.binary_search_by(|row| row.platform.as_str().cmp(platform)).ok()?;
        self.shots.get(pos)
    }

    /// Looks up a platform's `ranks` sidecar entry.
    pub fn ranks(&self, platform: &str) -> Option<&ArtifactIndexEntry> {
        let pos = self.ranks.binary_search_by(|row| row.platform.as_str().cmp(platform)).ok()?;
        self.ranks.get(pos)
    }

    /// Returns the curated `collections` artifact entry, if published.
    pub fn collections(&self) -> Option<&CollectionsIndexEntry> {
        self.collections.as_ref()
    }

    /// All `desc` entries sorted by platform.
    pub fn desc_entries(&self) -> &[DescIndexEntry] {
        &self.desc
    }

    /// All `shots` entries sorted by platform.
    pub fn shots_entries(&self) -> &[ArtifactIndexEntry] {
        &self.shots
    }

    /// All `ranks` entries sorted by platform.
    pub fn ranks_entries(&self) -> &[ArtifactIndexEntry] {
        &self.ranks
    }
}

#[derive(Default)]
struct StoreIndexBuilder {
    schema_version: Option<u32>,
    signed_at: Option<u64>,
    dsdb_commit: Option<String>,
    dsdb_url_template: String,
    seen_meta: Vec<String>,
    desc: Vec<DescIndexEntry>,
    shots: Vec<ArtifactIndexEntry>,
    collections: Option<CollectionsIndexEntry>,
    ranks: Vec<ArtifactIndexEntry>,
}

impl StoreIndexBuilder {
    fn add_line(&mut self, line: &str) -> Result<(), ExtrasError> {
        let mut cols = line.split('\t');
        let kind = cols.next().ok_or(ExtrasError::MalformedRow)?;
        let key = cols.next().ok_or(ExtrasError::MalformedRow)?;
        let hash_or_val = cols.next().ok_or(ExtrasError::MalformedRow)?;
        let raw_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
        let packed_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
        let count_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
        let extra = cols.next().ok_or(ExtrasError::MalformedRow)?;
        if cols.next().is_some() {
            return Err(ExtrasError::MalformedRow);
        }

        let raw_bytes = parse_canon_u64(raw_col).ok_or(ExtrasError::MalformedRow)?;
        let packed_bytes = parse_canon_u64(packed_col).ok_or(ExtrasError::MalformedRow)?;
        let count = parse_canon_u32(count_col).ok_or(ExtrasError::MalformedRow)?;

        match kind {
            "meta" => self.add_meta(key, hash_or_val, extra),
            "desc" => self.add_desc(key, hash_or_val, raw_bytes, packed_bytes, count, extra),
            "shots" => {
                let entry = parse_artifact(key, hash_or_val, raw_bytes, packed_bytes, count, extra)?;
                push_ordered_artifact(&mut self.shots, entry)
            }
            "ranks" => {
                let entry = parse_artifact(key, hash_or_val, raw_bytes, packed_bytes, count, extra)?;
                push_ordered_artifact(&mut self.ranks, entry)
            }
            "collections" => self.add_collections(key, hash_or_val, raw_bytes, packed_bytes, count, extra),
            _ => Err(ExtrasError::MalformedRow),
        }
    }

    fn add_meta(&mut self, key: &str, value: &str, extra: &str) -> Result<(), ExtrasError> {
        if has_disallowed_control(value) || has_disallowed_control(extra) {
            return Err(ExtrasError::InvalidText);
        }
        match key {
            "schema_version" => {
                if self.schema_version.is_some() {
                    return Err(ExtrasError::DuplicateKey);
                }
                let version = parse_canon_u32(value).ok_or(ExtrasError::BadHeader)?;
                if version != 1 {
                    return Err(ExtrasError::BadHeader);
                }
                self.schema_version = Some(version);
            }
            "signed_at" => {
                if self.signed_at.is_some() {
                    return Err(ExtrasError::DuplicateKey);
                }
                let ts = parse_canon_u64(value).ok_or(ExtrasError::MalformedRow)?;
                if ts == 0 {
                    return Err(ExtrasError::OutOfBounds);
                }
                self.signed_at = Some(ts);
            }
            "3dsdb_commit" => {
                if self.dsdb_commit.is_some() {
                    return Err(ExtrasError::DuplicateKey);
                }
                if !is_commit_sha(value) {
                    return Err(ExtrasError::InvalidCommit);
                }
                if !extra.is_empty() && extra != DSDB_URL_TEMPLATE {
                    return Err(ExtrasError::InvalidUrl);
                }
                self.dsdb_commit = Some(value.to_ascii_lowercase());
                self.dsdb_url_template = extra.into();
            }
            _ => {
                if !is_slug_ascii(key, 32) {
                    return Err(ExtrasError::MalformedRow);
                }
                if self.seen_meta.iter().any(|seen| seen == key) {
                    return Err(ExtrasError::DuplicateKey);
                }
                self.seen_meta.push(key.into());
            }
        }
        Ok(())
    }

    fn add_desc(
        &mut self,
        platform: &str,
        hash_col: &str,
        raw_bytes: u64,
        packed_bytes: u64,
        count: u32,
        extra: &str,
    ) -> Result<(), ExtrasError> {
        if !is_slug_ascii(platform, MAX_PLATFORM_LEN) {
            return Err(ExtrasError::MalformedRow);
        }
        check_ascending_platform(self.desc.last().map(|row| row.platform.as_str()), platform)?;
        let manifest_sha256 = parse_sha256_hex(hash_col).ok_or(ExtrasError::MalformedRow)?;
        let (mut shards, mut max_raw, mut max_z, mut with_desc, mut with_shots) = (0, 0, 0, 0, 0);
        for (name, val) in parse_extra_pairs(extra)? {
            match name {
                "shards" => shards = parse_canon_u32(val).ok_or(ExtrasError::MalformedRow)?,
                "max_raw" => max_raw = parse_canon_u32(val).ok_or(ExtrasError::MalformedRow)?,
                "max_z" => max_z = parse_canon_u32(val).ok_or(ExtrasError::MalformedRow)?,
                "with_desc" => with_desc = parse_canon_u32(val).ok_or(ExtrasError::MalformedRow)?,
                "with_shots" => with_shots = parse_canon_u32(val).ok_or(ExtrasError::MalformedRow)?,
                _ => {}
            }
        }
        if shards != SHARD_COUNT as u32
            || max_raw as usize > MAX_SHARD_RAW_BYTES
            || max_z as usize > MAX_SHARD_COMPRESSED_BYTES
        {
            return Err(ExtrasError::OutOfBounds);
        }
        self.desc.push(DescIndexEntry {
            platform: platform.into(),
            manifest_sha256,
            raw_bytes,
            packed_bytes,
            count,
            shards,
            max_raw,
            max_z,
            with_desc,
            with_shots,
        });
        Ok(())
    }

    fn add_collections(
        &mut self,
        key: &str,
        hash_col: &str,
        raw_bytes: u64,
        packed_bytes: u64,
        collections: u32,
        extra: &str,
    ) -> Result<(), ExtrasError> {
        if key != "all" {
            return Err(ExtrasError::MalformedRow);
        }
        if self.collections.is_some() {
            return Err(ExtrasError::DuplicateKey);
        }
        let raw_sha256 = parse_sha256_hex(hash_col).ok_or(ExtrasError::MalformedRow)?;
        let mut packed_sha256 = None;
        let mut path = None;
        let mut entries = 0u32;
        for (name, val) in parse_extra_pairs(extra)? {
            match name {
                "entries" => entries = parse_canon_u32(val).ok_or(ExtrasError::MalformedRow)?,
                "packed_sha256" => packed_sha256 = Some(parse_sha256_hex(val).ok_or(ExtrasError::MalformedRow)?),
                "path" => path = Some(validate_rel_path(val)?),
                _ => {}
            }
        }
        let path = path.ok_or(ExtrasError::MalformedRow)?;
        self.collections = Some(CollectionsIndexEntry {
            raw_sha256,
            packed_sha256,
            raw_bytes,
            packed_bytes,
            collections,
            entries,
            path,
        });
        Ok(())
    }

    fn finish(self) -> Result<StoreIndex, ExtrasError> {
        let schema_version = self.schema_version.ok_or(ExtrasError::BadHeader)?;
        let signed_at = self.signed_at.ok_or(ExtrasError::BadHeader)?;
        let dsdb_commit = self.dsdb_commit.ok_or(ExtrasError::BadHeader)?;
        Ok(StoreIndex {
            schema_version,
            signed_at,
            dsdb_commit,
            dsdb_url_template: self.dsdb_url_template,
            desc: self.desc,
            shots: self.shots,
            collections: self.collections,
            ranks: self.ranks,
        })
    }
}

fn check_ascending_platform(prev: Option<&str>, current: &str) -> Result<(), ExtrasError> {
    if let Some(before) = prev {
        match current.cmp(before) {
            Ordering::Equal => return Err(ExtrasError::DuplicateKey),
            Ordering::Less => return Err(ExtrasError::UnsortedKeys),
            Ordering::Greater => {}
        }
    }
    Ok(())
}

fn parse_artifact(
    platform: &str,
    hash_col: &str,
    raw_bytes: u64,
    packed_bytes: u64,
    count: u32,
    extra: &str,
) -> Result<ArtifactIndexEntry, ExtrasError> {
    if !is_slug_ascii(platform, MAX_PLATFORM_LEN) {
        return Err(ExtrasError::MalformedRow);
    }
    let raw_sha256 = parse_sha256_hex(hash_col).ok_or(ExtrasError::MalformedRow)?;
    let mut packed_sha256 = None;
    let mut path = None;
    for (name, val) in parse_extra_pairs(extra)? {
        match name {
            "packed_sha256" => packed_sha256 = Some(parse_sha256_hex(val).ok_or(ExtrasError::MalformedRow)?),
            "path" => path = Some(validate_rel_path(val)?),
            _ => {}
        }
    }
    let path = path.ok_or(ExtrasError::MalformedRow)?;
    Ok(ArtifactIndexEntry {
        platform: platform.into(),
        raw_sha256,
        packed_sha256,
        raw_bytes,
        packed_bytes,
        count,
        path,
    })
}

fn push_ordered_artifact(list: &mut Vec<ArtifactIndexEntry>, entry: ArtifactIndexEntry) -> Result<(), ExtrasError> {
    check_ascending_platform(list.last().map(|row| row.platform.as_str()), &entry.platform)?;
    list.push(entry);
    Ok(())
}

fn parse_extra_pairs(extra: &str) -> Result<Vec<(&str, &str)>, ExtrasError> {
    if extra.is_empty() {
        return Ok(Vec::new());
    }
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    for item in extra.split(';') {
        let (name, val) = item
            .split_once('=')
            .filter(|(key, value)| !key.is_empty() && !value.is_empty())
            .ok_or(ExtrasError::MalformedRow)?;
        if has_disallowed_control(name) || has_disallowed_control(val) {
            return Err(ExtrasError::InvalidText);
        }
        if pairs.iter().any(|(seen, _)| *seen == name) {
            return Err(ExtrasError::DuplicateKey);
        }
        pairs.push((name, val));
    }
    Ok(pairs)
}

fn has_disallowed_control(text: &str) -> bool {
    text.chars().any(|ch| is_hidden(ch) || matches!(ch, '\u{2028}' | '\u{2029}'))
}

fn validate_rel_path(path: &str) -> Result<String, ExtrasError> {
    if path.is_empty() || path.len() > MAX_PATH_LEN || path.starts_with('/') || path.ends_with('/') {
        return Err(ExtrasError::MalformedRow);
    }
    for segment in path.split('/') {
        let valid = !segment.is_empty()
            && segment != "."
            && segment != ".."
            && segment.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
        if !valid {
            return Err(ExtrasError::MalformedRow);
        }
    }
    Ok(path.into())
}
