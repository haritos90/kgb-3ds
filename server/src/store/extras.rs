//! Parsers and verifiers for optional store extras and retro ranks.

pub mod collections;
pub mod index;
pub mod ranks;
pub mod shard;

use std::cmp::Ordering;
use std::error::Error;
use std::fmt;

use sha2::{Digest, Sha256};

/// Why an extras artifact or record was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtrasError {
    TooLarge,
    CorruptCompression,
    InvalidUtf8,
    BadSignature,
    HashMismatch,
    BadHeader,
    MalformedRow,
    UnsortedKeys,
    DuplicateKey,
    OutOfBounds,
    InvalidUrl,
    InvalidFolder,
    InvalidCommit,
    InvalidText,
    LimitExceeded,
    PlatformMismatch,
}

impl ExtrasError {
    /// Machine-readable snake_case key for this error.
    pub fn key(self) -> &'static str {
        match self {
            ExtrasError::TooLarge => "too_large",
            ExtrasError::CorruptCompression => "corrupt_compression",
            ExtrasError::InvalidUtf8 => "invalid_utf8",
            ExtrasError::BadSignature => "bad_signature",
            ExtrasError::HashMismatch => "hash_mismatch",
            ExtrasError::BadHeader => "bad_header",
            ExtrasError::MalformedRow => "malformed_row",
            ExtrasError::UnsortedKeys => "unsorted_keys",
            ExtrasError::DuplicateKey => "duplicate_key",
            ExtrasError::OutOfBounds => "out_of_bounds",
            ExtrasError::InvalidUrl => "invalid_url",
            ExtrasError::InvalidFolder => "invalid_folder",
            ExtrasError::InvalidCommit => "invalid_commit",
            ExtrasError::InvalidText => "invalid_text",
            ExtrasError::LimitExceeded => "limit_exceeded",
            ExtrasError::PlatformMismatch => "platform_mismatch",
        }
    }
}

impl fmt::Display for ExtrasError {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt.write_str(self.key())
    }
}

impl Error for ExtrasError {}

/// Parses a 64-character ASCII hex SHA-256 digest.
#[optimize(size)]
pub(crate) fn parse_sha256_hex(text: &str) -> Option<[u8; 32]> {
    let bytes = text.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    let (pairs, _) = bytes.as_chunks::<2>();
    for (slot, pair) in out.iter_mut().zip(pairs) {
        let high = hex_nibble(pair[0])?;
        let low = hex_nibble(pair[1])?;
        *slot = (high << 4) | low;
    }
    Some(out)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Whether `bytes` matches `expected` SHA-256 digest.
#[optimize(size)]
pub(crate) fn sha256_matches(bytes: &[u8], expected: &[u8; 32]) -> bool {
    Sha256::digest(bytes).as_slice() == expected
}

/// Checks `bytes` against an optional expected SHA-256 digest.
pub(crate) fn check_optional_sha256(bytes: &[u8], expected: Option<&[u8; 32]>) -> Result<(), ExtrasError> {
    match expected {
        Some(want) if !sha256_matches(bytes, want) => Err(ExtrasError::HashMismatch),
        _ => Ok(()),
    }
}

/// Whether `commit` is a 40-digit ASCII hex commit SHA.
pub(crate) fn is_commit_sha(commit: &str) -> bool {
    commit.len() == 40 && commit.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Parses a canonical non-negative base-10 `u32`.
#[optimize(size)]
pub(crate) fn parse_canon_u32(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if text.len() > 1 && text.starts_with('0') {
        return None;
    }
    text.parse().ok()
}

/// Parses a canonical non-negative base-10 `u64`.
#[optimize(size)]
pub(crate) fn parse_canon_u64(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if text.len() > 1 && text.starts_with('0') {
        return None;
    }
    text.parse().ok()
}

/// Whether `text` is a lowercase ASCII slug within `max_len`.
pub(crate) fn is_slug_ascii(text: &str, max_len: usize) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > max_len {
        return false;
    }
    let first = bytes[0];
    (first.is_ascii_lowercase() || first.is_ascii_digit())
        && bytes.iter().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_'))
}

/// Whether `text` is an uppercase 16-hex Title ID.
pub(crate) fn is_title_id(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'A'..=b'F'))
}

/// Whether `text` is an uppercase 4-char game serial code.
pub(crate) fn is_code4(text: &str) -> bool {
    text.len() == 4 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'A'..=b'Z'))
}

/// Splits `line` into exactly `out.len()` tab-separated fields.
#[optimize(size)]
#[inline(never)]
pub(crate) fn split_cols<'a>(line: &'a str, out: &mut [&'a str]) -> Result<(), ExtrasError> {
    let mut cols = line.split('\t');
    for slot in out.iter_mut() {
        *slot = cols.next().ok_or(ExtrasError::MalformedRow)?;
    }
    if cols.next().is_some() {
        return Err(ExtrasError::MalformedRow);
    }
    Ok(())
}

/// Iterative in-place heapsort keeping binary size small on cold paths.
#[optimize(size)]
pub(crate) fn heapsort_by<T, F: FnMut(&T, &T) -> Ordering>(slice: &mut [T], mut cmp: F) {
    let len = slice.len();
    if len < 2 {
        return;
    }
    for start in (0..len / 2).rev() {
        sift_down(slice, start, len, &mut cmp);
    }
    for end in (1..len).rev() {
        slice.swap(0, end);
        sift_down(slice, 0, end, &mut cmp);
    }
}

#[optimize(size)]
fn sift_down<T, F: FnMut(&T, &T) -> Ordering>(slice: &mut [T], mut root: usize, end: usize, cmp: &mut F) {
    loop {
        let left = root * 2 + 1;
        if left >= end {
            break;
        }
        let mut swap = root;
        if cmp(&slice[swap], &slice[left]).is_lt() {
            swap = left;
        }
        let right = left + 1;
        if right < end && cmp(&slice[swap], &slice[right]).is_lt() {
            swap = right;
        }
        if swap == root {
            break;
        }
        slice.swap(root, swap);
        root = swap;
    }
}

#[cfg(test)]
mod tests;
