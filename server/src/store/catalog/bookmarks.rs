//! Cross-platform Play-Later bookmark set with legacy migration parser.

use std::error::Error;
use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};

use super::super::extras::parse_canon_u64;
use super::super::words::is_hidden;
use super::StorePlatform;
use crate::lock::LockExt;
use crate::title_id;

/// Maximum cross-platform bookmarks retained in one set.
pub const MAX_BOOKMARKS: usize = 500;

static CHANGING: Mutex<()> = Mutex::new(());
static TURN: AtomicU32 = AtomicU32::new(0);

/// Moves whenever cross-platform bookmarks are saved.
pub fn turn() -> u32 {
    TURN.load(Ordering::Acquire)
}

pub(crate) fn bump_turn() {
    TURN.fetch_add(1, Ordering::Release);
}

pub(crate) fn lock() -> MutexGuard<'static, ()> {
    CHANGING.locked()
}

const MAX_PLATFORM_LEN: usize = 24;
const MAX_KEY_LEN: usize = 64;

/// Why a bookmark operation was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookmarkError {
    Full,
    InvalidKey,
}

impl BookmarkError {
    /// Machine-readable snake_case key for this error.
    pub const fn key(self) -> &'static str {
        match self {
            BookmarkError::Full => "full",
            BookmarkError::InvalidKey => "invalid_key",
        }
    }
}

impl fmt::Display for BookmarkError {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt.write_str(self.key())
    }
}

impl Error for BookmarkError {}

/// Canonical cross-platform bookmark identifier (`<platform>:<key>`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BookmarkKey {
    pub platform: String,
    pub key: String,
}

impl BookmarkKey {
    /// Validates and canonicalizes a `(platform, key)` bookmark pair.
    #[optimize(size)]
    pub fn new(platform: &str, key: &str) -> Option<BookmarkKey> {
        if !is_safe_token(platform, MAX_PLATFORM_LEN) || !is_safe_token(key, MAX_KEY_LEN) {
            return None;
        }
        Some(BookmarkKey { platform: platform.to_ascii_lowercase(), key: key.to_ascii_lowercase() })
    }

    /// Builds a bookmark key for a known `StorePlatform`.
    pub fn for_platform(platform: StorePlatform, key: &str) -> Option<BookmarkKey> {
        BookmarkKey::new(platform.key(), key)
    }

    /// Parses canonical `<platform>:<key>` or legacy 3DS Title ID lines.
    #[optimize(size)]
    pub fn parse(line: &str) -> Option<BookmarkKey> {
        let clean = line.strip_suffix('\r').unwrap_or(line);
        if clean.is_empty() {
            return None;
        }
        if clean.contains('\t') {
            return parse_legacy_tsv_line(clean);
        }
        if let Some((platform, key)) = clean.split_once(':') {
            return BookmarkKey::new(platform, key);
        }
        title_id::parse(clean)
            .map(|_| BookmarkKey { platform: StorePlatform::ThreeDs.key().into(), key: clean.to_ascii_lowercase() })
    }
}

impl fmt::Display for BookmarkKey {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(fmt, "{}:{}", self.platform, self.key)
    }
}

/// Bounded sorted set of cross-platform Play-Later bookmarks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bookmarks {
    items: Vec<BookmarkKey>,
}

impl Bookmarks {
    /// Creates an empty bookmark set.
    pub fn new() -> Bookmarks {
        Bookmarks { items: Vec::new() }
    }

    /// Adds `key`; returns `Ok(false)` if already present.
    #[optimize(size)]
    pub fn add(&mut self, key: BookmarkKey) -> Result<bool, BookmarkError> {
        let canonical = canonicalize(key).ok_or(BookmarkError::InvalidKey)?;
        match self.items.binary_search(&canonical) {
            Ok(_) => Ok(false),
            Err(pos) => {
                if self.items.len() >= MAX_BOOKMARKS {
                    return Err(BookmarkError::Full);
                }
                self.items.insert(pos, canonical);
                Ok(true)
            }
        }
    }

    /// Removes `key`; returns `true` when it was present.
    #[optimize(size)]
    pub fn remove(&mut self, key: &BookmarkKey) -> bool {
        let Some(canonical) = BookmarkKey::new(&key.platform, &key.key) else {
            return false;
        };
        let Ok(pos) = self.items.binary_search(&canonical) else {
            return false;
        };
        self.items.remove(pos);
        true
    }

    /// Whether `key` is in this bookmark set.
    #[optimize(size)]
    pub fn contains(&self, key: &BookmarkKey) -> bool {
        let Some(canonical) = BookmarkKey::new(&key.platform, &key.key) else {
            return false;
        };
        self.items.binary_search(&canonical).is_ok()
    }

    /// Number of bookmarks matching `platform` (ASCII case-insensitive).
    pub fn count_for_platform(&self, platform: &str) -> usize {
        self.items.iter().filter(|item| item.platform.eq_ignore_ascii_case(platform)).count()
    }

    /// Number of bookmarks matching `platform` or its sub-tables.
    pub fn count_for_store_platform(&self, platform: StorePlatform) -> usize {
        self.items.iter().filter(|item| platform.matches_platform_key(&item.platform)).count()
    }

    /// Iterates all bookmarks in canonical ascending order.
    pub fn iter(&self) -> std::slice::Iter<'_, BookmarkKey> {
        self.items.iter()
    }

    /// Total number of stored bookmarks.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether no bookmarks are stored.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Serializes bookmarks deterministically with LF line endings.
    #[optimize(size)]
    pub fn serialize(&self) -> String {
        let cap: usize = self.items.iter().map(|item| item.platform.len() + item.key.len() + 2).sum();
        let mut out = String::with_capacity(cap);
        for item in &self.items {
            out.push_str(&item.platform);
            out.push(':');
            out.push_str(&item.key);
            out.push('\n');
        }
        out
    }

    /// Parses canonical and legacy bookmark lines, skipping invalid entries.
    #[optimize(size)]
    pub fn parse(text: &str) -> Bookmarks {
        let body = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        let mut items: Vec<BookmarkKey> = Vec::new();
        for line in body.lines() {
            if items.len() >= MAX_BOOKMARKS {
                break;
            }
            let Some(key) = BookmarkKey::parse(line) else { continue };
            if let Err(pos) = items.binary_search(&key) {
                items.insert(pos, key);
            }
        }
        items.shrink_to_fit();
        Bookmarks { items }
    }
}

impl<'a> IntoIterator for &'a Bookmarks {
    type Item = &'a BookmarkKey;
    type IntoIter = std::slice::Iter<'a, BookmarkKey>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

fn canonicalize(mut key: BookmarkKey) -> Option<BookmarkKey> {
    if !is_safe_token(&key.platform, MAX_PLATFORM_LEN) || !is_safe_token(&key.key, MAX_KEY_LEN) {
        return None;
    }
    key.platform.make_ascii_lowercase();
    key.key.make_ascii_lowercase();
    Some(key)
}

fn is_safe_token(text: &str, max_len: usize) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty()
        || bytes.len() > max_len
        || !bytes[0].is_ascii_alphanumeric()
        || bytes[bytes.len() - 1] == b'.'
        || text.contains("..")
    {
        return false;
    }
    bytes.iter().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

#[optimize(size)]
fn parse_legacy_tsv_line(line: &str) -> Option<BookmarkKey> {
    let mut parts = line.split('\t');
    let id_col = parts.next()?;
    let added_col = parts.next()?;
    let name_col = parts.next().unwrap_or("");
    if parts.next().is_some() {
        return None;
    }
    title_id::parse(id_col)?;
    parse_canon_u64(added_col)?;
    if name_col.chars().any(|ch| is_hidden(ch) || matches!(ch, '\u{2028}' | '\u{2029}')) {
        return None;
    }
    Some(BookmarkKey { platform: StorePlatform::ThreeDs.key().into(), key: id_col.to_ascii_lowercase() })
}
