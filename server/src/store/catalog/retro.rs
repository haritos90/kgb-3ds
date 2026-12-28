//! Compact retro platform game table parser and media URL validator.

use std::net::Ipv4Addr;

use super::super::extras::index::decompress_gzip_bounded;
use super::super::extras::{ExtrasError, check_optional_sha256, is_slug_ascii, parse_canon_u32};
use super::super::words::{MOST_NAME_BYTES, is_hidden};
use crate::install::link::{Address, Own};

/// Maximum compressed bytes allowed for one retro platform table.
pub const MAX_RETRO_PACKED_BYTES: usize = 524_288;
/// Maximum inflated bytes allowed for one retro platform table.
pub const MAX_RETRO_RAW_BYTES: usize = 2_097_152;
/// Maximum game rows allowed in one retro platform table.
pub const MAX_RETRO_ROWS: usize = 32_768;

const MAX_PLATFORM_LEN: usize = 24;
const MAX_KEY_LEN: usize = 64;
const MAX_REGION_LEN: usize = 32;
const MAX_PRODUCT_LEN: usize = 32;
const MAX_URL_LEN: usize = 512;
const MIN_YEAR: u32 = 1950;
const MAX_YEAR: u32 = 2100;
const BYTE_ORDER_MARK: char = '\u{FEFF}';

/// One game entry inside a lazily loaded retro platform table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RetroRow {
    pub key: String,
    pub name: String,
    pub region: String,
    pub year: Option<u16>,
    pub publisher: String,
    pub is_hack: bool,
    pub product: Option<String>,
    pub box_url: Option<String>,
    pub snap_url: Option<String>,
}

/// Lazily loaded per-platform retro catalog table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RetroTable {
    platform: String,
    rows: Vec<RetroRow>,
}

#[derive(Clone, Copy)]
struct Columns {
    count: usize,
    key: usize,
    name: usize,
    region: Option<usize>,
    year: Option<usize>,
    publisher: Option<usize>,
    is_hack: Option<usize>,
    product: Option<usize>,
    box_url: Option<usize>,
    snap_url: Option<usize>,
}

impl Columns {
    #[inline(never)]
    fn parse(header: &str) -> Result<Columns, ExtrasError> {
        let trimmed = header.trim_start_matches(BYTE_ORDER_MARK).trim_end_matches('\r');
        let mut count = 0usize;
        let mut key = None;
        let mut name = None;
        let mut region = None;
        let mut year = None;
        let mut publisher = None;
        let mut is_hack = None;
        let mut product = None;
        let mut box_url = None;
        let mut snap_url = None;

        for (idx, col) in trimmed.split('\t').enumerate() {
            count = idx + 1;
            let slot = match col {
                "key" | "id" => Some(&mut key),
                "name" | "title" => Some(&mut name),
                "region" => Some(&mut region),
                "year" => Some(&mut year),
                "publisher" => Some(&mut publisher),
                "is_hack" | "hack" => Some(&mut is_hack),
                "product" => Some(&mut product),
                "box_url" | "box" => Some(&mut box_url),
                "snap_url" | "snap" => Some(&mut snap_url),
                _ => None,
            };
            if let Some(target) = slot {
                if target.is_some() {
                    return Err(ExtrasError::BadHeader);
                }
                *target = Some(idx);
            }
        }

        let key = key.ok_or(ExtrasError::BadHeader)?;
        let name = name.ok_or(ExtrasError::BadHeader)?;
        Ok(Columns { count, key, name, region, year, publisher, is_hack, product, box_url, snap_url })
    }
}

impl RetroTable {
    /// Builds a table directly from validated rows.
    pub fn from_rows(platform: impl Into<String>, rows: Vec<RetroRow>) -> RetroTable {
        RetroTable { platform: platform.into(), rows }
    }

    /// Parses an unpacked retro platform TSV table.
    pub fn parse_tsv(platform: &str, text: &str) -> Result<RetroTable, ExtrasError> {
        if text.len() > MAX_RETRO_RAW_BYTES {
            return Err(ExtrasError::TooLarge);
        }
        if !is_slug_ascii(platform, MAX_PLATFORM_LEN) {
            return Err(ExtrasError::MalformedRow);
        }
        let mut lines = text.lines();
        let header = lines.next().ok_or(ExtrasError::BadHeader)?;
        let columns = Columns::parse(header)?;

        let mut rows = Vec::new();
        for line in lines {
            if rows.len() >= MAX_RETRO_ROWS {
                return Err(ExtrasError::LimitExceeded);
            }
            parse_row(line, &columns, &mut rows)?;
        }
        if has_duplicate_keys(&rows) {
            return Err(ExtrasError::DuplicateKey);
        }
        rows.shrink_to_fit();
        Ok(RetroTable { platform: platform.into(), rows })
    }

    /// Decompresses, optionally verifies SHA-256, and parses a retro table.
    pub fn parse_gz(
        platform: &str,
        packed: &[u8],
        expected_raw_sha256: Option<&[u8; 32]>,
    ) -> Result<RetroTable, ExtrasError> {
        let raw = decompress_gzip_bounded(packed, MAX_RETRO_PACKED_BYTES, MAX_RETRO_RAW_BYTES)?;
        check_optional_sha256(&raw, expected_raw_sha256)?;
        let text = std::str::from_utf8(&raw).map_err(|_| ExtrasError::InvalidUtf8)?;
        RetroTable::parse_tsv(platform, text)
    }

    /// Platform key this table belongs to.
    pub fn platform(&self) -> &str {
        &self.platform
    }

    /// All rows stored in this table.
    pub fn rows(&self) -> &[RetroRow] {
        &self.rows
    }

    /// Number of rows stored in this table.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether this table holds no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Finds one row by key, falling back to ASCII case-insensitivity.
    pub fn lookup(&self, key: &str) -> Option<&RetroRow> {
        self.rows
            .iter()
            .find(|row| row.key == key)
            .or_else(|| self.rows.iter().find(|row| row.key.eq_ignore_ascii_case(key)))
    }
}

#[inline(never)]
fn has_duplicate_keys(rows: &[RetroRow]) -> bool {
    if rows.len() < 2 {
        return false;
    }
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_unstable_by(|lhs, rhs| rows[*lhs].key.cmp(&rows[*rhs].key));
    order.windows(2).any(|pair| rows[pair[0]].key == rows[pair[1]].key)
}

#[inline(never)]
fn parse_row(line: &str, columns: &Columns, out: &mut Vec<RetroRow>) -> Result<(), ExtrasError> {
    let trimmed = line.trim_end_matches('\r');
    let mut key = "";
    let mut name = "";
    let mut region = "";
    let mut year_col = "";
    let mut publisher = "";
    let mut hack_col = "";
    let mut product_col = "";
    let mut box_col = "";
    let mut snap_col = "";
    let mut count = 0usize;

    for (idx, cell) in trimmed.split('\t').enumerate() {
        count = idx + 1;
        if idx == columns.key {
            key = cell;
        } else if idx == columns.name {
            name = cell;
        } else if columns.region == Some(idx) {
            region = cell;
        } else if columns.year == Some(idx) {
            year_col = cell;
        } else if columns.publisher == Some(idx) {
            publisher = cell;
        } else if columns.is_hack == Some(idx) {
            hack_col = cell;
        } else if columns.product == Some(idx) {
            product_col = cell;
        } else if columns.box_url == Some(idx) {
            box_col = cell;
        } else if columns.snap_url == Some(idx) {
            snap_col = cell;
        }
    }
    if count != columns.count {
        return Err(ExtrasError::MalformedRow);
    }

    validate_row_key(key)?;
    validate_clean_text(name, true, MOST_NAME_BYTES)?;
    validate_clean_text(region, false, MAX_REGION_LEN)?;
    validate_clean_text(publisher, false, MOST_NAME_BYTES)?;
    validate_clean_text(product_col, false, MAX_PRODUCT_LEN)?;

    let year = parse_opt_year(year_col)?;
    let is_hack = parse_opt_flag(hack_col)?;
    let product = (!product_col.is_empty()).then(|| product_col.into());
    let box_url = parse_opt_url(box_col)?;
    let snap_url = parse_opt_url(snap_col)?;

    out.push(RetroRow {
        key: key.into(),
        name: name.into(),
        region: region.into(),
        year,
        publisher: publisher.into(),
        is_hack,
        product,
        box_url,
        snap_url,
    });
    Ok(())
}

fn validate_row_key(key: &str) -> Result<(), ExtrasError> {
    let valid = !key.is_empty()
        && key.len() <= MAX_KEY_LEN
        && key.bytes().all(|byte| byte.is_ascii_graphic() && byte != b'<' && byte != b'>');
    if valid { Ok(()) } else { Err(ExtrasError::MalformedRow) }
}

fn validate_clean_text(text: &str, required: bool, max_bytes: usize) -> Result<(), ExtrasError> {
    if text.chars().any(|ch| is_hidden(ch) || matches!(ch, '\u{2028}' | '\u{2029}')) {
        return Err(ExtrasError::InvalidText);
    }
    if required && text.trim().is_empty() {
        return Err(ExtrasError::InvalidText);
    }
    if text.len() > max_bytes {
        return Err(ExtrasError::LimitExceeded);
    }
    Ok(())
}

fn parse_opt_year(text: &str) -> Result<Option<u16>, ExtrasError> {
    if text.is_empty() {
        return Ok(None);
    }
    let val = parse_canon_u32(text).ok_or(ExtrasError::MalformedRow)?;
    if !(MIN_YEAR..=MAX_YEAR).contains(&val) {
        return Err(ExtrasError::OutOfBounds);
    }
    Ok(Some(val as u16))
}

fn parse_opt_flag(text: &str) -> Result<bool, ExtrasError> {
    match text {
        "" | "0" | "false" => Ok(false),
        "1" | "true" => Ok(true),
        _ => Err(ExtrasError::MalformedRow),
    }
}

fn parse_opt_url(text: &str) -> Result<Option<String>, ExtrasError> {
    if text.is_empty() {
        return Ok(None);
    }
    if is_safe_https_url(text) { Ok(Some(text.into())) } else { Err(ExtrasError::InvalidUrl) }
}

/// Whether `url` is a safe public HTTPS link.
pub(crate) fn is_safe_https_url(url: &str) -> bool {
    let is_safe_ascii = !url.is_empty()
        && url.len() <= MAX_URL_LEN
        && url.bytes().all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'<' | b'>' | b'"' | b'\'' | b'\\'));
    if !is_safe_ascii {
        return false;
    }
    let Ok(address) = Address::parse(url) else { return false };
    if !address.is_secure || is_local_host(&address) {
        return false;
    }
    !has_path_traversal(&address.path)
}

fn has_path_traversal(path: &str) -> bool {
    let raw_path = path.split('?').next().unwrap_or(path);
    if raw_path.split('/').any(|segment| segment == ".." || segment == ".") {
        return true;
    }
    // Reject percent-encoded dot segments case-insensitively.
    raw_path.as_bytes().windows(3).any(|win| {
        win[0] == b'%' && win[1] == b'2' && matches!(win[2], b'e' | b'E' | b'f' | b'F')
            || win[0] == b'%' && win[1] == b'5' && matches!(win[2], b'c' | b'C')
    })
}

fn is_local_host(address: &Address) -> bool {
    if address.is_console(&Own::default()) || address.host == "local" || address.host.strip_suffix(".local").is_some() {
        return true;
    }
    address.host.parse::<Ipv4Addr>().is_ok_and(|ip| {
        ip.is_private()
            || ip.is_loopback()
            || ip.is_link_local()
            || ip.is_multicast()
            || ip.is_unspecified()
            || ip.is_broadcast()
    })
}
