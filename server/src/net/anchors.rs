//! The roots and the trusted time certificates are checked against.

pub mod floor;

use std::sync::OnceLock;

use crate::x509::{Root, Roots};

/// Mozilla's roots the checker can enforce, as `tools/roots.py` writes them.
const LIST: &[u8] = include_bytes!("anchors/roots.bin");
/// The list's first bytes; its date and its count follow.
const MAGIC: &[u8] = b"roots-v3\n";
const DATE_BYTES: usize = 8;
const COUNT_BYTES: usize = 2;
const LENGTH_BYTES: usize = 2;
/// A distrust date of all ones: the root has none.
const NO_DATE: u64 = u64::MAX;
/// A path length of 255: the root has none.
const NO_LENGTH: u8 = u8::MAX;

/// What a certificate is checked against.
#[derive(Clone, Copy, Debug)]
pub struct Anchors<'a> {
    pub roots: &'a Roots<'a>,
    /// Certificates that ended before this fail; seconds since 1970.
    pub floor: u64,
}

/// The carried roots, at the trusted time.
pub fn carried() -> Anchors<'static> {
    Anchors { roots: roots(), floor: floor::FLOOR.now() }
}

/// The carried roots, read once.
pub fn roots() -> &'static Roots<'static> {
    static READ: OnceLock<Roots<'static>> = OnceLock::new();
    READ.get_or_init(|| read(LIST).unwrap_or_default())
}

/// When Mozilla committed the carried list; seconds since 1970.
pub fn listed() -> u64 {
    let date = LIST.strip_prefix(MAGIC).and_then(<[u8]>::first_chunk::<DATE_BYTES>);
    date.map_or(0, |date| u64::from_be_bytes(*date))
}

/// A list's roots; none if any byte is misplaced.
fn read(list: &[u8]) -> Option<Roots<'_>> {
    let (_, rest) = list.strip_prefix(MAGIC)?.split_first_chunk::<DATE_BYTES>()?;
    let (count, mut rest) = rest.split_first_chunk::<COUNT_BYTES>()?;
    let count = u16::from_be_bytes(*count);
    let mut roots = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let (subject, after) = part(rest)?;
        let (key, after) = part(after)?;
        let (distrust, after) = after.split_first_chunk::<DATE_BYTES>()?;
        let (&length, after) = after.split_first()?;
        let distrust_after = Some(u64::from_be_bytes(*distrust)).filter(|date| *date != NO_DATE);
        let path_length = (length != NO_LENGTH).then_some(u32::from(length));
        roots.push(Root { subject, key, distrust_after, path_length });
        rest = after;
    }
    let (count, mut rest) = rest.split_first_chunk::<COUNT_BYTES>()?;
    let count = u16::from_be_bytes(*count);
    let mut limited = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let (subject, after) = part(rest)?;
        limited.push(subject);
        rest = after;
    }
    rest.is_empty().then(|| Roots::new(roots, limited))
}

/// The part after its length, and what follows it.
fn part(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = bytes.split_first_chunk::<LENGTH_BYTES>()?;
    rest.split_at_checked(usize::from(u16::from_be_bytes(*length)))
}

#[cfg(test)]
mod tests;
