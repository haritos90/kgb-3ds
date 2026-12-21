//! The roots and the trusted time certificates are checked against.

pub mod floor;

use std::sync::OnceLock;

use crate::x509::Root;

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
    pub roots: &'a [Root<'a>],
    /// Subjects NSS limits by name, refused in any sent authority.
    pub limited: &'a [&'a [u8]],
    /// Certificates that ended before this fail; seconds since 1970.
    pub floor: u64,
}

/// The carried roots, at the trusted time now.
pub fn carried() -> Anchors<'static> {
    Anchors { roots: roots(), limited: limited(), floor: floor::FLOOR.now() }
}

/// What the list holds after its date.
#[derive(Debug, Default)]
struct List<'a> {
    roots: Vec<Root<'a>>,
    limited: Vec<&'a [u8]>,
}

/// The carried list, read once.
fn list() -> &'static List<'static> {
    static READ: OnceLock<List<'static>> = OnceLock::new();
    READ.get_or_init(|| read(LIST).unwrap_or_default())
}

/// The carried roots.
pub fn roots() -> &'static [Root<'static>] {
    &list().roots
}

/// Subjects NSS limits by name in its code, as DER.
pub fn limited() -> &'static [&'static [u8]] {
    &list().limited
}

/// When Mozilla committed the carried list; seconds since 1970.
pub fn listed() -> u64 {
    let date = LIST.strip_prefix(MAGIC).and_then(<[u8]>::first_chunk::<DATE_BYTES>);
    date.map_or(0, |date| u64::from_be_bytes(*date))
}

/// A list's parts; none if any byte is misplaced.
fn read(list: &[u8]) -> Option<List<'_>> {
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
    rest.is_empty().then_some(List { roots, limited })
}

/// The part after its length, and what follows it.
fn part(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = bytes.split_first_chunk::<LENGTH_BYTES>()?;
    rest.split_at_checked(usize::from(u16::from_be_bytes(*length)))
}

#[cfg(test)]
mod tests;
