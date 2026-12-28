//! Curated collections and custom HTTPS collection feed parser.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;

use super::super::words::{drawn, is_hidden};
use super::index::decompress_gzip_bounded;
use super::{ExtrasError, check_optional_sha256, is_slug_ascii, parse_canon_u32};
use crate::install::link::{Address, Own};

/// Maximum compressed bytes for an official collections archive.
pub const MAX_COLLECTIONS_PACKED_BYTES: usize = 262_144;
/// Maximum inflated bytes for an official collections archive.
pub const MAX_COLLECTIONS_RAW_BYTES: usize = 1_048_576;
/// Maximum compressed bytes for a custom collection feed.
pub const MAX_CUSTOM_PACKED_BYTES: usize = 131_072;
/// Maximum raw bytes for a custom collection feed.
pub const MAX_CUSTOM_RAW_BYTES: usize = 262_144;
/// Maximum collections allowed in an official feed.
pub const MAX_COLLECTIONS: usize = 256;
/// Maximum collections allowed in a custom feed.
pub const MAX_CUSTOM_COLLECTIONS: usize = 64;
/// Maximum entries allowed in a single collection.
pub const MAX_ENTRIES_PER_COLLECTION: usize = 250;
/// Maximum total entries allowed in an official feed.
pub const MAX_TOTAL_ENTRIES: usize = 8_192;
/// Maximum total entries allowed in a custom feed.
pub const MAX_CUSTOM_TOTAL_ENTRIES: usize = 2_048;
/// Maximum title length in characters.
pub const MAX_TITLE_LEN: usize = 64;
/// Maximum creator name length in characters.
pub const MAX_CREATOR_LEN: usize = 64;
/// Maximum entry note length in characters.
pub const MAX_NOTE_LEN: usize = 120;
/// Maximum source URL length in bytes.
pub const MAX_URL_LEN: usize = 512;

const COLLECTIONS_HEADER: &str = "kgb-collections\t1";
const GZIP_MAGIC: [u8; 2] = [0x1F, 0x8B];
const MAX_ID_LEN: usize = 64;
const MAX_PLATFORM_LEN: usize = 24;
const MAX_CATEGORY_LEN: usize = 32;
const MAX_KEY_LEN: usize = 64;

#[derive(Clone, Copy)]
struct FeedLimits {
    max_raw: usize,
    max_collections: usize,
    max_total_entries: usize,
    strict_slots: bool,
}

const OFFICIAL_LIMITS: FeedLimits = FeedLimits {
    max_raw: MAX_COLLECTIONS_RAW_BYTES,
    max_collections: MAX_COLLECTIONS,
    max_total_entries: MAX_TOTAL_ENTRIES,
    strict_slots: true,
};

const CUSTOM_LIMITS: FeedLimits = FeedLimits {
    max_raw: MAX_CUSTOM_RAW_BYTES,
    max_collections: MAX_CUSTOM_COLLECTIONS,
    max_total_entries: MAX_CUSTOM_TOTAL_ENTRIES,
    strict_slots: false,
};

/// Entry rank inside a collection: numbered `1..=N` before `HM`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotRank {
    Rank(u16),
    HonorableMention,
}

impl Ord for SlotRank {
    fn cmp(&self, other: &SlotRank) -> Ordering {
        match (*self, *other) {
            (SlotRank::Rank(left), SlotRank::Rank(right)) => left.cmp(&right),
            (SlotRank::Rank(_), SlotRank::HonorableMention) => Ordering::Less,
            (SlotRank::HonorableMention, SlotRank::Rank(_)) => Ordering::Greater,
            (SlotRank::HonorableMention, SlotRank::HonorableMention) => Ordering::Equal,
        }
    }
}

impl PartialOrd for SlotRank {
    fn partial_cmp(&self, other: &SlotRank) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// One ranked or honorable-mention game in a collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionEntry {
    pub rank: SlotRank,
    pub key: String,
    pub note: String,
}

/// One curated or user-supplied collection shelf.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collection {
    pub id: String,
    pub platform: String,
    pub category: String,
    pub title: String,
    pub creator: String,
    pub source_url: String,
    pub expected_count: u16,
    pub entries: Vec<CollectionEntry>,
}

/// Queryable collection shelves grouped by platform and category.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collections {
    items: Vec<Collection>,
}

impl Collections {
    /// Decompresses, optionally checks SHA-256, and parses `collections.tsv.gz`.
    pub fn parse_gz(packed: &[u8], expected_raw_sha256: Option<&[u8; 32]>) -> Result<Collections, ExtrasError> {
        let raw = decompress_gzip_bounded(packed, MAX_COLLECTIONS_PACKED_BYTES, MAX_COLLECTIONS_RAW_BYTES)?;
        check_optional_sha256(&raw, expected_raw_sha256)?;
        let text = std::str::from_utf8(&raw).map_err(|_| ExtrasError::InvalidUtf8)?;
        parse_with_limits(text, OFFICIAL_LIMITS)
    }

    /// Parses an unpacked official `collections.tsv` payload.
    pub fn parse_tsv(text: &str) -> Result<Collections, ExtrasError> {
        parse_with_limits(text, OFFICIAL_LIMITS)
    }

    /// Parses a custom user-supplied plain-TSV or gzip collection feed.
    pub fn parse_custom(bytes: &[u8]) -> Result<Collections, ExtrasError> {
        if bytes.starts_with(&GZIP_MAGIC) {
            let raw = decompress_gzip_bounded(bytes, MAX_CUSTOM_PACKED_BYTES, MAX_CUSTOM_RAW_BYTES)?;
            let text = std::str::from_utf8(&raw).map_err(|_| ExtrasError::InvalidUtf8)?;
            parse_with_limits(text, CUSTOM_LIMITS)
        } else {
            if bytes.len() > MAX_CUSTOM_RAW_BYTES {
                return Err(ExtrasError::TooLarge);
            }
            let text = std::str::from_utf8(bytes).map_err(|_| ExtrasError::InvalidUtf8)?;
            parse_with_limits(text, CUSTOM_LIMITS)
        }
    }

    /// All parsed collections sorted by id.
    pub fn all(&self) -> &[Collection] {
        &self.items
    }

    /// Binary-searches for one collection by `id`.
    pub fn by_id(&self, id: &str) -> Option<&Collection> {
        let pos = self.items.binary_search_by(|col| col.id.as_str().cmp(id)).ok()?;
        self.items.get(pos)
    }

    /// Returns all collections for `platform`.
    pub fn for_platform(&self, platform: &str) -> Vec<&Collection> {
        self.items.iter().filter(|col| col.platform == platform).collect()
    }

    /// Returns all collections matching `platform` and `category`.
    pub fn for_platform_and_category(&self, platform: &str, category: &str) -> Vec<&Collection> {
        self.items.iter().filter(|col| col.platform == platform && col.category == category).collect()
    }

    /// Distinct sorted platforms present in these collections.
    pub fn platforms(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.items.iter().map(|col| col.platform.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// Distinct sorted categories available for `platform`.
    pub fn categories_for(&self, platform: &str) -> Vec<&str> {
        let mut names: Vec<&str> =
            self.items.iter().filter(|col| col.platform == platform).map(|col| col.category.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// Number of collections.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether no collections are present.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Total game entries across all collections.
    pub fn total_entries(&self) -> usize {
        self.items.iter().map(|col| col.entries.len()).sum()
    }
}

fn parse_with_limits(text: &str, limits: FeedLimits) -> Result<Collections, ExtrasError> {
    if text.len() > limits.max_raw {
        return Err(ExtrasError::TooLarge);
    }
    let mut lines = text.lines();
    if lines.next() != Some(COLLECTIONS_HEADER) {
        return Err(ExtrasError::BadHeader);
    }

    let mut items: Vec<Collection> = Vec::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut total_entries = 0usize;

    for line in lines {
        if let Some(rest) = line.strip_prefix("C\t") {
            if items.len() >= limits.max_collections {
                return Err(ExtrasError::LimitExceeded);
            }
            let collection = parse_collection_row(rest, limits.strict_slots)?;
            if by_id.contains_key(&collection.id) {
                return Err(ExtrasError::DuplicateKey);
            }
            let pos = items.len();
            by_id.insert(collection.id.clone(), pos);
            items.push(collection);
        } else if let Some(rest) = line.strip_prefix("M\t") {
            if total_entries >= limits.max_total_entries {
                return Err(ExtrasError::LimitExceeded);
            }
            let (col_id, entry) = parse_member_row(rest)?;
            let pos = *by_id.get(col_id).ok_or(ExtrasError::OutOfBounds)?;
            let col = &mut items[pos];
            if col.entries.len() >= MAX_ENTRIES_PER_COLLECTION {
                return Err(ExtrasError::LimitExceeded);
            }
            col.entries.push(entry);
            total_entries += 1;
        } else {
            return Err(ExtrasError::MalformedRow);
        }
    }

    for col in &mut items {
        finalize_collection(col, limits.strict_slots)?;
    }
    items.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    items.shrink_to_fit();
    Ok(Collections { items })
}

fn parse_collection_row(rest: &str, strict_slots: bool) -> Result<Collection, ExtrasError> {
    let mut cols = rest.split('\t');
    let id = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let platform = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let category = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let title = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let creator = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let source_url = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let expected_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    if cols.next().is_some() {
        return Err(ExtrasError::MalformedRow);
    }

    if !is_slug_ascii(id, MAX_ID_LEN)
        || !is_slug_ascii(platform, MAX_PLATFORM_LEN)
        || !is_slug_ascii(category, MAX_CATEGORY_LEN)
    {
        return Err(ExtrasError::MalformedRow);
    }
    validate_text_field(title, true, MAX_TITLE_LEN)?;
    validate_text_field(creator, true, MAX_CREATOR_LEN)?;
    validate_https_url(source_url)?;

    let expected_u32 = parse_canon_u32(expected_col).ok_or(ExtrasError::MalformedRow)?;
    if (strict_slots && expected_u32 == 0) || expected_u32 as usize > MAX_ENTRIES_PER_COLLECTION {
        return Err(ExtrasError::LimitExceeded);
    }

    Ok(Collection {
        id: id.into(),
        platform: platform.into(),
        category: category.into(),
        title: title.into(),
        creator: creator.into(),
        source_url: source_url.into(),
        expected_count: expected_u32 as u16,
        entries: Vec::new(),
    })
}

fn parse_member_row(rest: &str) -> Result<(&str, CollectionEntry), ExtrasError> {
    let mut cols = rest.split('\t');
    let col_id = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let rank_col = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let key = cols.next().ok_or(ExtrasError::MalformedRow)?;
    let note = cols.next().ok_or(ExtrasError::MalformedRow)?;
    if cols.next().is_some() {
        return Err(ExtrasError::MalformedRow);
    }

    let rank = parse_slot_rank(rank_col)?;
    validate_member_key(key)?;
    validate_text_field(note, false, MAX_NOTE_LEN)?;
    Ok((col_id, CollectionEntry { rank, key: key.into(), note: note.into() }))
}

fn parse_slot_rank(text: &str) -> Result<SlotRank, ExtrasError> {
    if text == "HM" {
        return Ok(SlotRank::HonorableMention);
    }
    let num = parse_canon_u32(text).ok_or(ExtrasError::MalformedRow)?;
    if num == 0 || num as usize > MAX_ENTRIES_PER_COLLECTION {
        return Err(ExtrasError::OutOfBounds);
    }
    Ok(SlotRank::Rank(num as u16))
}

fn validate_member_key(key: &str) -> Result<(), ExtrasError> {
    let valid = !key.is_empty()
        && key.len() <= MAX_KEY_LEN
        && key.bytes().all(|byte| byte.is_ascii_graphic() && byte != b'<' && byte != b'>');
    if valid { Ok(()) } else { Err(ExtrasError::MalformedRow) }
}

fn validate_text_field(text: &str, required: bool, max_chars: usize) -> Result<(), ExtrasError> {
    if text.chars().any(|ch| is_hidden(ch) || matches!(ch, '\u{2028}' | '\u{2029}' | '<' | '>')) {
        return Err(ExtrasError::InvalidText);
    }
    if (required || !text.is_empty()) && drawn(text).is_empty() {
        return Err(ExtrasError::InvalidText);
    }
    if text.chars().count() > max_chars {
        return Err(ExtrasError::LimitExceeded);
    }
    Ok(())
}

fn validate_https_url(url: &str) -> Result<(), ExtrasError> {
    let is_safe_ascii =
        url.bytes().all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'<' | b'>' | b'"' | b'\'' | b'\\'));
    if url.len() > MAX_URL_LEN || !is_safe_ascii {
        return Err(ExtrasError::InvalidUrl);
    }
    let address = Address::parse(url).map_err(|_| ExtrasError::InvalidUrl)?;
    if !address.is_secure || is_local_host(&address) {
        return Err(ExtrasError::InvalidUrl);
    }
    Ok(())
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

fn finalize_collection(col: &mut Collection, strict_slots: bool) -> Result<(), ExtrasError> {
    if col.entries.is_empty() {
        return Err(ExtrasError::OutOfBounds);
    }
    let mut seen_keys = HashSet::with_capacity(col.entries.len());
    let mut ranked: Vec<u16> = Vec::new();
    for entry in &col.entries {
        if !seen_keys.insert(entry.key.as_str()) {
            return Err(ExtrasError::DuplicateKey);
        }
        if let SlotRank::Rank(slot) = entry.rank {
            ranked.push(slot);
        }
    }
    ranked.sort_unstable();
    if ranked.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(ExtrasError::DuplicateKey);
    }
    if (strict_slots || col.expected_count > 0) && ranked.len() != usize::from(col.expected_count) {
        return Err(ExtrasError::OutOfBounds);
    }
    for (idx, slot) in ranked.iter().enumerate() {
        if usize::from(*slot) != idx + 1 {
            return Err(ExtrasError::OutOfBounds);
        }
    }
    col.entries.sort_unstable_by(|left, right| left.rank.cmp(&right.rank).then_with(|| left.key.cmp(&right.key)));
    col.entries.shrink_to_fit();
    Ok(())
}
