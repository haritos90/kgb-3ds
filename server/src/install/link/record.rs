//! A kept part's source, length and flushed bytes.

use sha2::{Digest, Sha256};

use super::MOST_LINK_BYTES;
use super::address::{HOP_BYTES, Hop};
use super::proof::{MOST_VALIDATOR_BYTES, Validator};
use crate::card::FAT_FILE_MAX_BYTES;
use crate::paths;

/// The first bytes of every record.
const MAGIC: &[u8; 4] = b"KGBd";
/// The layout below; any other is read as unknown.
const VERSION: u8 = 2;
/// The layout before the flags and the last hop.
const FIRST_VERSION: u8 = 1;
/// The longest landing path kept.
pub const MOST_TARGET_BYTES: usize = 1024;
const SUM_BYTES: usize = 32;
/// Magic, version, landing, length, flushed, validator kind, flags, hop.
const FIXED_BYTES: usize = 4 + 1 + 1 + 8 + 8 + 1 + 1 + HOP_BYTES;
/// Flag for links without query or credentials.
const WHOLE_LINK: u8 = 1;
/// Every field at its longest, with its length's bytes.
pub const MOST_RECORD_BYTES: usize =
    FIXED_BYTES + 1 + MOST_VALIDATOR_BYTES + 2 + MOST_LINK_BYTES + 2 + MOST_TARGET_BYTES + SUM_BYTES;

/// Where a whole part goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Landing {
    /// Into the system's installer, from the card.
    Install,
    /// Onto this path, as the Homebrew Launcher reads it.
    Place(String),
}

/// A kept part's source and how far it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// The link without credentials, query or fragment.
    pub link: String,
    pub landing: Landing,
    /// The whole file's bytes.
    pub length: u64,
    /// None only for a whole part, kept to install.
    pub validator: Option<Validator>,
    /// Bytes flushed to the card before this record.
    pub flushed: u64,
    /// Where the first bytes came from; unknown in older records.
    pub hop: Option<Hop>,
    /// Link had no query or credentials.
    pub is_whole_link: bool,
}

/// Reads fields in turn; any shortfall is a damaged record.
struct Fields<'a> {
    bytes: &'a [u8],
}

impl<'a> Fields<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.bytes.split_at_checked(n)?;
        self.bytes = rest;
        Some(taken)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|taken| taken[0])
    }

    fn number(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    /// A text of at most `most` bytes, after its length.
    fn text(&mut self, length_bytes: usize, most: usize) -> Option<String> {
        let length = self.take(length_bytes)?.iter().rev().fold(0, |sum, byte| sum << 8 | usize::from(*byte));
        let text = std::str::from_utf8(self.take(length).filter(|_| length <= most)?).ok()?;
        (!text.chars().any(char::is_control)).then(|| text.to_string())
    }
}

/// `text` after its length in `length_bytes` little-endian bytes.
fn put(bytes: &mut Vec<u8>, text: &str, length_bytes: usize) {
    bytes.extend_from_slice(&text.len().to_le_bytes()[..length_bytes]);
    bytes.extend_from_slice(text.as_bytes());
}

impl Record {
    /// Whether every field is within its bounds and kind.
    pub fn is_sound(&self) -> bool {
        let is_target = match &self.landing {
            Landing::Install => true,
            Landing::Place(path) => {
                path.len() <= MOST_TARGET_BYTES && path != "/" && paths::normalize(path).as_deref() == Some(path)
            }
        };
        let is_link =
            !self.link.is_empty() && self.link.len() <= MOST_LINK_BYTES && !self.link.chars().any(char::is_control);
        is_target
            && is_link
            && (1..=FAT_FILE_MAX_BYTES).contains(&self.length)
            && self.flushed <= self.length
            && self.validator.as_ref().map_or(self.flushed == self.length, Validator::is_valid)
    }

    /// The record's bytes; none when a field is unbounded.
    #[optimize(size)]
    pub fn encode(&self) -> Option<Vec<u8>> {
        if !self.is_sound() {
            return None;
        }
        let mut bytes = Vec::with_capacity(MOST_RECORD_BYTES);
        bytes.extend_from_slice(MAGIC);
        bytes.push(VERSION);
        bytes.push(match self.landing {
            Landing::Install => 0,
            Landing::Place(_) => 1,
        });
        bytes.extend_from_slice(&self.length.to_le_bytes());
        bytes.extend_from_slice(&self.flushed.to_le_bytes());
        bytes.push(match self.validator {
            Some(Validator::Tag(_)) => 0,
            Some(Validator::Modified(_)) => 1,
            None => 2,
        });
        put(&mut bytes, self.validator.as_ref().map_or("", Validator::as_str), 1);
        bytes.push(if self.is_whole_link { WHOLE_LINK } else { 0 });
        bytes.extend_from_slice(&self.hop?);
        put(&mut bytes, &self.link, 2);
        put(&mut bytes, if let Landing::Place(path) = &self.landing { path } else { "" }, 2);
        let sum = Sha256::digest(&bytes);
        bytes.extend_from_slice(&sum);
        Some(bytes)
    }

    /// A record from its bytes; none when damaged or unknown.
    #[optimize(size)]
    pub fn decode(bytes: &[u8]) -> Option<Record> {
        let body = bytes.len().checked_sub(SUM_BYTES).filter(|_| bytes.len() <= MOST_RECORD_BYTES)?;
        if Sha256::digest(&bytes[..body]).as_slice() != &bytes[body..] {
            return None;
        }
        let mut fields = Fields { bytes: &bytes[..body] };
        (fields.take(4)? == MAGIC).then_some(())?;
        let version = fields.byte()?;
        (version == VERSION || version == FIRST_VERSION).then_some(())?;
        let is_placed = match fields.byte()? {
            0 => false,
            1 => true,
            _ => return None,
        };
        let (length, flushed, kind) = (fields.number()?, fields.number()?, fields.byte()?);
        let value = fields.text(1, MOST_VALIDATOR_BYTES)?;
        let validator = match kind {
            0 => Some(Validator::Tag(value)),
            1 => Some(Validator::Modified(value)),
            2 if version == VERSION && value.is_empty() => None,
            _ => return None,
        };
        let (is_whole_link, hop) = if version == FIRST_VERSION {
            (false, None)
        } else {
            let flags = fields.byte()?;
            (flags & !WHOLE_LINK == 0).then_some(())?;
            (flags == WHOLE_LINK, Some(fields.take(HOP_BYTES)?.try_into().ok()?))
        };
        let link = fields.text(2, MOST_LINK_BYTES)?;
        let target = fields.text(2, MOST_TARGET_BYTES)?;
        let landing = if is_placed { Landing::Place(target) } else { target.is_empty().then_some(Landing::Install)? };
        let record = Record { link, landing, length, validator, flushed, hop, is_whole_link };
        (fields.bytes.is_empty() && record.is_sound()).then_some(record)
    }
}

#[cfg(test)]
pub(super) mod tests;
