//! On-demand 256-shard descriptions, screenshot pointers and LRU cache.

mod cache;

use std::cmp::Ordering;

use miniz_oxide::inflate::{TINFLStatus, decompress_to_vec_zlib_with_limit};

pub use cache::{MAX_KEPT, MAX_MANIFEST_BYTES, ShardCache, ShardManifest, ShardManifestRow};

use super::{ExtrasError, is_commit_sha, is_slug_ascii, is_title_id, parse_canon_u32};

/// Number of deterministic shards emitted per platform.
pub const SHARD_COUNT: usize = 256;
/// Maximum compressed bytes allowed for one `.z` shard.
pub const MAX_SHARD_COMPRESSED_BYTES: usize = 16_384;
/// Maximum inflated bytes allowed for one `.z` shard.
pub const MAX_SHARD_RAW_BYTES: usize = 32_768;
/// Maximum unescaped description length in bytes.
pub const MAX_TEXT_BYTES: usize = 4_096;
/// Maximum screenshots numbered per title.
pub const MAX_SHOTS: u8 = 7;

const HEADER_PREFIX: &str = "kgb-desc\t1\t";
const MAX_PLATFORM_LEN: usize = 24;
const MAX_KEY_LEN: usize = 64;
const MAX_SOURCE_LEN: usize = 32;

/// Allowlisted `3dsdb` screenshot directory leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ShotFolder {
    Base = 0,
    DigitalDemos = 1,
    Dsiware = 2,
    KioskDemos = 3,
    RegionFree = 4,
    UnknownOther = 5,
    VirtualConsole = 6,
}

impl ShotFolder {
    /// Parses an allowlisted `3dsdb` screenshot folder leaf.
    pub fn parse(text: &str) -> Option<ShotFolder> {
        match text {
            "base" => Some(ShotFolder::Base),
            "digital-demos" => Some(ShotFolder::DigitalDemos),
            "dsiware" => Some(ShotFolder::Dsiware),
            "kiosk-demos" => Some(ShotFolder::KioskDemos),
            "region-free" => Some(ShotFolder::RegionFree),
            "unknown-other" => Some(ShotFolder::UnknownOther),
            "virtual-console" => Some(ShotFolder::VirtualConsole),
            _ => None,
        }
    }

    /// The canonical folder leaf name.
    pub fn as_str(self) -> &'static str {
        match self {
            ShotFolder::Base => "base",
            ShotFolder::DigitalDemos => "digital-demos",
            ShotFolder::Dsiware => "dsiware",
            ShotFolder::KioskDemos => "kiosk-demos",
            ShotFolder::RegionFree => "region-free",
            ShotFolder::UnknownOther => "unknown-other",
            ShotFolder::VirtualConsole => "virtual-console",
        }
    }
}

/// Verified screenshot pointer for one title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShotPointer {
    pub folder: ShotFolder,
    pub count: u8,
    pub target_id: String,
}

impl ShotPointer {
    /// Reconstructs one `3dsdb` screenshot URL (`1..=count`).
    pub fn url(&self, commit: &str, number: u8) -> Result<String, ExtrasError> {
        if !is_commit_sha(commit) {
            return Err(ExtrasError::InvalidCommit);
        }
        if !is_title_id(&self.target_id) {
            return Err(ExtrasError::MalformedRow);
        }
        if self.count == 0 || self.count > MAX_SHOTS || number == 0 || number > self.count {
            return Err(ExtrasError::OutOfBounds);
        }
        let lower_commit = commit.to_ascii_lowercase();
        let folder = self.folder.as_str();
        let target = &self.target_id;
        Ok(format!(
            "https://raw.githubusercontent.com/ghost-land/3dsdb/{lower_commit}/db/3ds/{folder}/{target}/screenshots/screenshot_{number}.jpg"
        ))
    }

    /// Reconstructs all `3dsdb` screenshot URLs in order.
    pub fn urls(&self, commit: &str) -> Result<Vec<String>, ExtrasError> {
        if self.count == 0 || self.count > MAX_SHOTS {
            return Err(ExtrasError::OutOfBounds);
        }
        (1..=self.count).map(|number| self.url(commit, number)).collect()
    }
}

/// One unescaped description from a shard's text pool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShardText {
    pub source: String,
    pub lang: String,
    pub text: String,
}

/// One title's description and screenshot pointer from a shard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShardEntry {
    pub key: String,
    pub description: Option<ShardText>,
    pub shots: Option<ShotPointer>,
}

/// Validated inflated shard kept as one compact UTF-8 buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shard {
    raw: String,
    platform_end: usize,
    key_count: usize,
    text_count: usize,
}

impl Shard {
    /// Decompresses and validates an RFC 1950 zlib shard.
    pub fn from_zlib(packed: &[u8]) -> Result<Shard, ExtrasError> {
        if packed.len() > MAX_SHARD_COMPRESSED_BYTES {
            return Err(ExtrasError::TooLarge);
        }
        let inflated = decompress_to_vec_zlib_with_limit(packed, MAX_SHARD_RAW_BYTES).map_err(|err| {
            if err.status == TINFLStatus::HasMoreOutput {
                ExtrasError::TooLarge
            } else {
                ExtrasError::CorruptCompression
            }
        })?;
        let raw = String::from_utf8(inflated).map_err(|_| ExtrasError::InvalidUtf8)?;
        Shard::parse_raw(raw)
    }

    /// Validates an already-inflated shard TSV payload.
    pub fn parse_raw(mut raw: String) -> Result<Shard, ExtrasError> {
        if raw.len() > MAX_SHARD_RAW_BYTES {
            return Err(ExtrasError::TooLarge);
        }
        let mut lines = raw.lines();
        let header = lines.next().ok_or(ExtrasError::BadHeader)?;
        let platform = header.strip_prefix(HEADER_PREFIX).ok_or(ExtrasError::BadHeader)?;
        if !is_slug_ascii(platform, MAX_PLATFORM_LEN) {
            return Err(ExtrasError::BadHeader);
        }
        let platform_end = HEADER_PREFIX.len() + platform.len();
        let (key_count, text_count) = validate_body(lines)?;
        raw.shrink_to_fit();
        Ok(Shard { raw, platform_end, key_count, text_count })
    }

    /// Platform named in the shard header.
    pub fn platform(&self) -> &str {
        &self.raw[HEADER_PREFIX.len()..self.platform_end]
    }

    /// Number of indexed `I` rows in this shard.
    pub fn key_count(&self) -> usize {
        self.key_count
    }

    /// Number of pooled `T` texts in this shard.
    pub fn text_count(&self) -> usize {
        self.text_count
    }

    /// Inflated byte length of this shard.
    pub fn raw_bytes(&self) -> usize {
        self.raw.len()
    }

    /// Looks up `key` with early exit on sorted `I` rows.
    pub fn lookup(&self, key: &str) -> Option<ShardEntry> {
        let mut lines = self.raw.lines().skip(1);
        for line in lines.by_ref() {
            let rest = line.strip_prefix("I\t")?;
            let (row_key, tail) = rest.split_once('\t')?;
            match row_key.cmp(key) {
                Ordering::Less => {}
                Ordering::Greater => return None,
                Ordering::Equal => {
                    let (text_idx, shots) = parse_index_tail(row_key, tail).ok()?;
                    let description = match text_idx {
                        Some(wanted) => {
                            let text_line = lines.filter_map(|row| row.strip_prefix("T\t")).nth(wanted)?;
                            Some(parse_text_tail(text_line).ok()?)
                        }
                        None => None,
                    };
                    return Some(ShardEntry { key: row_key.into(), description, shots });
                }
            }
        }
        None
    }
}

/// Validates all `I` and `T` rows after the shard header.
fn validate_body<'a>(lines: impl Iterator<Item = &'a str>) -> Result<(usize, usize), ExtrasError> {
    let mut seen_text = false;
    let mut prev_key: Option<&str> = None;
    let mut max_text_idx: Option<usize> = None;
    let mut key_count = 0usize;
    let mut text_count = 0usize;

    for line in lines {
        if let Some(rest) = line.strip_prefix("I\t") {
            if seen_text {
                return Err(ExtrasError::MalformedRow);
            }
            let (key, tail) = rest.split_once('\t').ok_or(ExtrasError::MalformedRow)?;
            validate_key(key)?;
            if let Some(prev) = prev_key {
                match key.cmp(prev) {
                    Ordering::Equal => return Err(ExtrasError::DuplicateKey),
                    Ordering::Less => return Err(ExtrasError::UnsortedKeys),
                    Ordering::Greater => {}
                }
            }
            prev_key = Some(key);
            let (text_idx, _) = parse_index_tail(key, tail)?;
            if let Some(idx) = text_idx {
                max_text_idx = Some(max_text_idx.map_or(idx, |best| best.max(idx)));
            }
            key_count += 1;
        } else if let Some(rest) = line.strip_prefix("T\t") {
            seen_text = true;
            validate_text_tail(rest, text_count)?;
            text_count += 1;
        } else {
            return Err(ExtrasError::MalformedRow);
        }
    }

    if max_text_idx.is_some_and(|highest| highest >= text_count) {
        return Err(ExtrasError::OutOfBounds);
    }
    Ok((key_count, text_count))
}

fn validate_key(key: &str) -> Result<(), ExtrasError> {
    let valid = !key.is_empty() && key.len() <= MAX_KEY_LEN && key.bytes().all(|byte| byte.is_ascii_graphic());
    if valid { Ok(()) } else { Err(ExtrasError::MalformedRow) }
}

fn parse_index_tail(key: &str, tail: &str) -> Result<(Option<usize>, Option<ShotPointer>), ExtrasError> {
    let mut cols = tail.split('\t');
    let text_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let folder_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let count_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let shot_id_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    if cols.next().is_some() {
        return Err(ExtrasError::MalformedRow);
    }

    let text_idx = if text_col.is_empty() {
        None
    } else {
        Some(parse_canon_u32(text_col).ok_or(ExtrasError::MalformedRow)? as usize)
    };

    let shots = if folder_col.is_empty() && count_col.is_empty() && shot_id_col.is_empty() {
        None
    } else {
        let folder = ShotFolder::parse(folder_col).ok_or(ExtrasError::InvalidFolder)?;
        let count_u32 = parse_canon_u32(count_col).ok_or(ExtrasError::MalformedRow)?;
        if count_u32 == 0 || count_u32 > u32::from(MAX_SHOTS) {
            return Err(ExtrasError::OutOfBounds);
        }
        let target_id = if shot_id_col.is_empty() { key } else { shot_id_col };
        if !is_title_id(target_id) {
            return Err(ExtrasError::MalformedRow);
        }
        Some(ShotPointer { folder, count: count_u32 as u8, target_id: target_id.into() })
    };

    if text_idx.is_none() && shots.is_none() {
        return Err(ExtrasError::MalformedRow);
    }
    Ok((text_idx, shots))
}

fn validate_text_tail(tail: &str, expected_idx: usize) -> Result<(), ExtrasError> {
    let mut cols = tail.split('\t');
    let idx_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let source = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let lang = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let escaped = cols.next().ok_or(ExtrasError::MalformedRow)?;
    if cols.next().is_some() {
        return Err(ExtrasError::MalformedRow);
    }
    let idx = parse_canon_u32(idx_col).ok_or(ExtrasError::MalformedRow)? as usize;
    if idx != expected_idx {
        return Err(ExtrasError::OutOfBounds);
    }
    if !is_slug_ascii(source, MAX_SOURCE_LEN) {
        return Err(ExtrasError::MalformedRow);
    }
    let valid_lang =
        lang.is_empty() || ((2..=3).contains(&lang.len()) && lang.bytes().all(|byte| byte.is_ascii_lowercase()));
    if !valid_lang {
        return Err(ExtrasError::MalformedRow);
    }
    let unescaped = unescape_tsv_text(escaped)?;
    if unescaped.is_empty() {
        return Err(ExtrasError::InvalidText);
    }
    if unescaped.len() > MAX_TEXT_BYTES {
        return Err(ExtrasError::TooLarge);
    }
    Ok(())
}

fn parse_text_tail(tail: &str) -> Result<ShardText, ExtrasError> {
    let mut cols = tail.split('\t');
    let _idx = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let source = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let lang = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let escaped = cols.next().ok_or(ExtrasError::MalformedRow)?;
    if cols.next().is_some() {
        return Err(ExtrasError::MalformedRow);
    }
    let text = unescape_tsv_text(escaped)?;
    Ok(ShardText { source: source.into(), lang: lang.into(), text })
}

/// Unescapes `\\`, `\n`, and `\t` from a shard text field.
pub(crate) fn unescape_tsv_text(escaped: &str) -> Result<String, ExtrasError> {
    if escaped.bytes().any(|byte| byte < 0x20 || byte == 0x7F) {
        return Err(ExtrasError::InvalidText);
    }
    let mut out = String::with_capacity(escaped.len());
    let mut chars = escaped.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                _ => return Err(ExtrasError::InvalidText),
            }
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

/// Deterministic shard key computed from catalog fields.
pub fn shard_key(platform: &str, key: &str, product: Option<&str>) -> String {
    if platform.eq_ignore_ascii_case("3ds") {
        if let Some(prod) = product {
            let mut parts = prod.split('-');
            if let (Some(_), Some(form), Some(code), None) = (parts.next(), parts.next(), parts.next(), parts.next())
                && form != "H"
                && code.len() == 4
                && code.as_bytes()[..3].iter().all(u8::is_ascii_alphanumeric)
            {
                return code[..3].to_ascii_uppercase();
            }
        }
        return key.to_ascii_uppercase();
    }
    if platform.eq_ignore_ascii_case("nds") || platform.eq_ignore_ascii_case("dsi") {
        let clean = key.trim().to_ascii_uppercase();
        if clean.len() == 4 && clean.as_bytes()[..3].iter().all(u8::is_ascii_alphanumeric) {
            return clean[..3].to_string();
        }
        return clean;
    }
    key.trim().to_string()
}

/// Deterministic shard bucket (`0..=255`) using IEEE CRC32.
pub fn shard_bucket(key: &str) -> u8 {
    crc32fast::hash(key.as_bytes()) as u8
}

/// Lowercase two-hex-digit shard filename (`00.z`..`ff.z`).
pub fn shard_filename(bucket: u8) -> String {
    format!("{bucket:02x}.z")
}
