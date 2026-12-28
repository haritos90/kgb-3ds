//! Compact sorted screenshot pointer tables with binary-search lookup.

use std::cmp::Ordering;

use super::super::shard::{MAX_SHOTS, ShotFolder, ShotPointer};
use super::super::{ExtrasError, is_code4, is_title_id, parse_canon_u32, split_cols};
use super::gzip::decompress_gzip_utf8;

/// Maximum compressed size allowed for a shots table.
pub const MAX_SHOTS_PACKED_BYTES: usize = 131_072;
/// Maximum inflated size allowed for a shots table.
pub const MAX_SHOTS_RAW_BYTES: usize = 524_288;

const HEADER_3DS: &str = "title\tfolder\tcount";
const HEADER_DSI: &str = "code\tfolder\tcount\ttitle";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shot3dsRow {
    title_id: u64,
    folder: ShotFolder,
    count: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ShotDsiRow {
    code: [u8; 4],
    title_id: u64,
    folder: ShotFolder,
    count: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ShotsKind {
    ThreeDs(Box<[Shot3dsRow]>),
    Dsi(Box<[ShotDsiRow]>),
}

/// Compact binary-searchable screenshot availability table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShotsTable {
    kind: ShotsKind,
}

impl ShotsTable {
    /// Parses an unpacked `3ds.shots.tsv` table.
    #[optimize(size)]
    #[inline(never)]
    pub fn parse_3ds_tsv(text: &str) -> Result<ShotsTable, ExtrasError> {
        if text.len() > MAX_SHOTS_RAW_BYTES {
            return Err(ExtrasError::TooLarge);
        }
        let mut lines = text.lines();
        if lines.next() != Some(HEADER_3DS) {
            return Err(ExtrasError::BadHeader);
        }
        let mut rows = Vec::new();
        let mut prev: Option<u64> = None;
        for line in lines {
            let mut cols = [""; 3];
            split_cols(line, &mut cols)?;
            let [title_col, folder_col, count_col] = cols;
            let title_id = parse_title_id_u64(title_col)?;
            check_order(prev.as_ref(), &title_id)?;
            prev = Some(title_id);
            let (folder, count) = parse_folder_and_count(folder_col, count_col)?;
            rows.push(Shot3dsRow { title_id, folder, count });
        }
        Ok(ShotsTable { kind: ShotsKind::ThreeDs(rows.into_boxed_slice()) })
    }

    /// Decompresses, optionally verifies SHA-256, and parses `3ds.shots.tsv.gz`.
    #[optimize(size)]
    #[inline(never)]
    pub fn parse_3ds_gz(packed: &[u8], expected_raw_sha256: Option<&[u8; 32]>) -> Result<ShotsTable, ExtrasError> {
        let text = decompress_gzip_utf8(packed, MAX_SHOTS_PACKED_BYTES, MAX_SHOTS_RAW_BYTES, expected_raw_sha256)?;
        ShotsTable::parse_3ds_tsv(&text)
    }

    /// Parses an unpacked `dsi.shots.tsv` table.
    #[optimize(size)]
    #[inline(never)]
    pub fn parse_dsi_tsv(text: &str) -> Result<ShotsTable, ExtrasError> {
        if text.len() > MAX_SHOTS_RAW_BYTES {
            return Err(ExtrasError::TooLarge);
        }
        let mut lines = text.lines();
        if lines.next() != Some(HEADER_DSI) {
            return Err(ExtrasError::BadHeader);
        }
        let mut rows = Vec::new();
        let mut prev: Option<[u8; 4]> = None;
        for line in lines {
            let mut cols = [""; 4];
            split_cols(line, &mut cols)?;
            let [code_col, folder_col, count_col, title_col] = cols;
            let code = parse_code4(code_col)?;
            check_order(prev.as_ref(), &code)?;
            prev = Some(code);
            let (folder, count) = parse_folder_and_count(folder_col, count_col)?;
            let title_id = parse_title_id_u64(title_col)?;
            rows.push(ShotDsiRow { code, title_id, folder, count });
        }
        Ok(ShotsTable { kind: ShotsKind::Dsi(rows.into_boxed_slice()) })
    }

    /// Decompresses, optionally verifies SHA-256, and parses `dsi.shots.tsv.gz`.
    #[optimize(size)]
    #[inline(never)]
    pub fn parse_dsi_gz(packed: &[u8], expected_raw_sha256: Option<&[u8; 32]>) -> Result<ShotsTable, ExtrasError> {
        let text = decompress_gzip_utf8(packed, MAX_SHOTS_PACKED_BYTES, MAX_SHOTS_RAW_BYTES, expected_raw_sha256)?;
        ShotsTable::parse_dsi_tsv(&text)
    }

    /// Binary-searches for `key` and returns its screenshot pointer.
    #[optimize(size)]
    pub fn lookup(&self, key: &str) -> Option<ShotPointer> {
        match &self.kind {
            ShotsKind::ThreeDs(rows) => {
                let target = parse_title_id_u64(key).ok()?;
                let pos = rows.binary_search_by_key(&target, |row| row.title_id).ok()?;
                let row = rows[pos];
                Some(ShotPointer { folder: row.folder, count: row.count, target_id: format!("{:016X}", row.title_id) })
            }
            ShotsKind::Dsi(rows) => {
                let code = parse_code4(key).ok()?;
                let pos = rows.binary_search_by_key(&code, |row| row.code).ok()?;
                let row = rows[pos];
                Some(ShotPointer { folder: row.folder, count: row.count, target_id: format!("{:016X}", row.title_id) })
            }
        }
    }

    /// Number of indexed entries.
    pub fn len(&self) -> usize {
        match &self.kind {
            ShotsKind::ThreeDs(rows) => rows.len(),
            ShotsKind::Dsi(rows) => rows.len(),
        }
    }

    /// Whether the table contains no entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn parse_title_id_u64(text: &str) -> Result<u64, ExtrasError> {
    if !is_title_id(text) {
        return Err(ExtrasError::MalformedRow);
    }
    u64::from_str_radix(text, 16).map_err(|_| ExtrasError::MalformedRow)
}

fn parse_code4(text: &str) -> Result<[u8; 4], ExtrasError> {
    if !is_code4(text) {
        return Err(ExtrasError::MalformedRow);
    }
    text.as_bytes().try_into().map_err(|_| ExtrasError::MalformedRow)
}

fn parse_folder_and_count(folder_col: &str, count_col: &str) -> Result<(ShotFolder, u8), ExtrasError> {
    let folder = ShotFolder::parse(folder_col).ok_or(ExtrasError::InvalidFolder)?;
    let count = parse_canon_u32(count_col).ok_or(ExtrasError::MalformedRow)?;
    if count == 0 || count > u32::from(MAX_SHOTS) {
        return Err(ExtrasError::OutOfBounds);
    }
    Ok((folder, count as u8))
}

fn check_order<T: Ord>(prev: Option<&T>, current: &T) -> Result<(), ExtrasError> {
    if let Some(before) = prev {
        match current.cmp(before) {
            Ordering::Equal => return Err(ExtrasError::DuplicateKey),
            Ordering::Less => return Err(ExtrasError::UnsortedKeys),
            Ordering::Greater => {}
        }
    }
    Ok(())
}
