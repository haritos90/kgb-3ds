//! A store's address, and the identity made from it.

use std::fmt;

use sha2::{Digest, Sha256};

use crate::bytes;
use crate::card::dirs;
use crate::failure::{Failure, Fault, Result};
use crate::install::link::{Address, MOST_LINK_BYTES, logged};
use crate::paths;
use crate::store::note::Origin;
use crate::store::words::named;

/// What an address typed without one starts with.
const SCHEME: &str = "https://";
const HEX: u32 = 16;
/// Hex digits of an identity.
const DIGITS: usize = 16;
/// Where Universal-DB's own store lives, which the signed table covers.
const COVERED: &str = "https://db.universal-team.net/unistore/universal-db.unistore";
const COVERED_NAME: &str = "Universal-DB";

/// A store's identity: the start of its address's SHA-256.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StoreId(u64);

impl fmt::Display for StoreId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:01$x}", self.0, DIGITS)
    }
}

/// `text` with plain letters unescaped, other escapes in capitals.
fn unescaped(text: &str) -> String {
    let (mut found, mut rest) = (String::with_capacity(text.len()), text);
    while let Some((before, after)) = rest.split_once('%') {
        found.push_str(before);
        let digits = after.get(..2).filter(|digits| digits.bytes().all(|digit| digit.is_ascii_hexdigit()));
        let byte = digits.and_then(|digits| u8::from_str_radix(digits, HEX).ok());
        rest = if byte.is_some() { &after[2..] } else { after };
        match byte.map(char::from) {
            Some(letter) if letter.is_ascii_alphanumeric() || "-._~".contains(letter) => found.push(letter),
            // A mark that escapes nothing stands for itself.
            _ => {
                found.push('%');
                found.push_str(&bytes::hex(&[byte.unwrap_or(b'%')]));
            }
        }
    }
    found + rest
}

/// `path` without its dots, and without an empty query.
fn plain(path: &str) -> String {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let parts: Vec<String> = path.split('/').skip(1).map(unescaped).collect();
    let mut kept: Vec<&str> = Vec::new();
    for (at, part) in parts.iter().enumerate() {
        match part.as_str() {
            "." => {}
            ".." => {
                kept.pop();
            }
            part => {
                kept.push(part);
                continue;
            }
        }
        // Dots at the end name a folder.
        kept.extend((at + 1 == parts.len()).then_some(""));
    }
    let query = if query.is_empty() { String::new() } else { format!("?{}", unescaped(query)) };
    format!("/{}{query}", kept.join("/"))
}

/// `text` as a store's address: encrypted, without credentials, one spelling.
#[optimize(size)]
pub fn address(text: &str) -> Result<String> {
    let text = text.trim();
    let link = if text.contains("://") { text.into() } else { format!("{SCHEME}{text}") };
    let address = Address::parse(&link)?;
    if !address.is_secure {
        return Err(Fault { failure: Failure::LinkNotEncrypted, detail: Some(named(&logged(&link))) });
    }
    let link = format!("{SCHEME}{}{}", address.authority(), plain(&address.path));
    // Escapes make it longer than what was typed.
    if link.len() > MOST_LINK_BYTES { Err(Failure::LinkTooLong.into()) } else { Ok(link) }
}

/// `link` to show: its query may be a secret.
pub fn shown(link: &str) -> String {
    let link = logged(link);
    named(link.strip_prefix(SCHEME).unwrap_or(&link))
}

/// `info`, if it lies on the host of `link`.
pub(super) fn own_info(link: &str, info: String) -> Option<String> {
    let host = |link: &str| Address::parse(link).ok().map(|address| address.host);
    Some(info).filter(|info| address(info).is_ok() && host(info) == host(link))
}

/// Refuses `link` when the signed table holds its apps already.
pub(super) fn refuse_covered(link: &str) -> Result<()> {
    if address(link).is_ok_and(|link| link == COVERED) {
        return Err(Fault { failure: Failure::StoreCovered, detail: Some(COVERED_NAME.into()) });
    }
    Ok(())
}

impl StoreId {
    /// The store at `link`, as `address` spells it.
    pub fn of(link: &str) -> StoreId {
        let digest: [u8; 32] = Sha256::digest(link).into();
        StoreId(digest.iter().take(size_of::<u64>()).fold(0, |id, byte| id << 8 | u64::from(*byte)))
    }

    /// Reads what `Display` writes.
    pub fn parse(text: &str) -> Option<StoreId> {
        let is_digits = text.len() == DIGITS && text.bytes().all(|byte| byte.is_ascii_hexdigit());
        is_digits.then(|| u64::from_str_radix(text, HEX).ok()).flatten().map(StoreId)
    }

    /// What orders and notes say its apps come from.
    pub fn origin(self) -> Origin {
        Origin::Added(self.to_string())
    }

    /// Where the store's file is kept.
    pub(super) fn file(self) -> String {
        paths::join(dirs::STORES, &format!("{self}.unistore"))
    }

    /// Where the file's index is kept.
    pub(super) fn index(self) -> String {
        paths::join(dirs::STORES, &format!("{self}.index"))
    }
}
