//! Parser and verifier for `retro-games-info` table and ranks indexes.

use std::cmp::Ordering;

use super::super::{ExtrasError, parse_canon_u32, parse_canon_u64, parse_sha256_hex};
use super::MAX_INDEX_BYTES;
use crate::signature::Key;

const RETRO_INDEX_HEADER: &str = "table\trows\tsha256\tbytes\tpacked";
const MAX_TABLE_NAME_LEN: usize = 48;
const RANKS_SUFFIX: &str = ".ranks";

/// One row from `retro-games-info` `tables/index.tsv` or `tables/ranks.index.tsv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetroIndexEntry {
    pub table: String,
    pub rows: u32,
    pub sha256: [u8; 32],
    pub bytes: u64,
    pub packed: u64,
}

/// Parsed 5-column retro table or ranks manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetroIndex {
    entries: Vec<RetroIndexEntry>,
}

impl RetroIndex {
    /// Parses `tables/index.tsv` or `tables/ranks.index.tsv`.
    pub fn parse(bytes: &[u8]) -> Result<RetroIndex, ExtrasError> {
        if bytes.len() > MAX_INDEX_BYTES {
            return Err(ExtrasError::TooLarge);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| ExtrasError::InvalidUtf8)?;
        let mut lines = text.lines();
        if lines.next() != Some(RETRO_INDEX_HEADER) {
            return Err(ExtrasError::BadHeader);
        }
        let mut entries: Vec<RetroIndexEntry> = Vec::new();
        for line in lines {
            let entry = parse_retro_row(line)?;
            if let Some(prev) = entries.last() {
                match entry.table.cmp(&prev.table) {
                    Ordering::Equal => return Err(ExtrasError::DuplicateKey),
                    Ordering::Less => return Err(ExtrasError::UnsortedKeys),
                    Ordering::Greater => {}
                }
            }
            entries.push(entry);
        }
        entries.shrink_to_fit();
        Ok(RetroIndex { entries })
    }

    /// Verifies `signature` under `key` before parsing the manifest.
    pub fn parse_signed(bytes: &[u8], signature: &[u8], key: &Key) -> Result<RetroIndex, ExtrasError> {
        if bytes.len() > MAX_INDEX_BYTES {
            return Err(ExtrasError::TooLarge);
        }
        if !key.has_signed(bytes, signature) {
            return Err(ExtrasError::BadSignature);
        }
        RetroIndex::parse(bytes)
    }

    /// Binary-searches for `table` in the manifest.
    pub fn entry(&self, table: &str) -> Option<&RetroIndexEntry> {
        let pos = self.entries.binary_search_by(|row| row.table.as_str().cmp(table)).ok()?;
        self.entries.get(pos)
    }

    /// Looks up the `<platform>.ranks` row in `ranks.index.tsv`.
    pub fn ranks_for(&self, platform: &str) -> Option<&RetroIndexEntry> {
        if platform.strip_suffix(RANKS_SUFFIX).is_some() {
            self.entry(platform)
        } else {
            self.entry(&format!("{platform}{RANKS_SUFFIX}"))
        }
    }

    /// All manifest rows in ascending table order.
    pub fn entries(&self) -> &[RetroIndexEntry] {
        &self.entries
    }

    /// Number of manifest rows.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the manifest lists no tables.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn parse_retro_row(line: &str) -> Result<RetroIndexEntry, ExtrasError> {
    let mut cols = line.split('\t');
    let table = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let rows_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let sha_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let bytes_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let packed_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    if cols.next().is_some() {
        return Err(ExtrasError::MalformedRow);
    }
    if !is_retro_table_name(table) {
        return Err(ExtrasError::MalformedRow);
    }
    let rows = parse_canon_u32(rows_col).ok_or(ExtrasError::MalformedRow)?;
    let sha256 = parse_sha256_hex(sha_col).ok_or(ExtrasError::MalformedRow)?;
    let bytes = parse_canon_u64(bytes_col).ok_or(ExtrasError::MalformedRow)?;
    let packed = parse_canon_u64(packed_col).ok_or(ExtrasError::MalformedRow)?;
    Ok(RetroIndexEntry { table: table.into(), rows, sha256, bytes, packed })
}

fn is_retro_table_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_TABLE_NAME_LEN || name.contains("..") || name.ends_with('.') {
        return false;
    }
    let first = bytes[0];
    (first.is_ascii_lowercase() || first.is_ascii_digit())
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'-' | b'_'))
}
