//! A store's address, and the identity made from it.

use std::fmt;

use sha2::{Digest, Sha256};

use crate::card::dirs;
use crate::failure::{Failure, Fault, Result};
use crate::install::link::{Address, MOST_LINK_BYTES, logged};
use crate::paths;
use crate::store::note::Origin;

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

/// `text` as a store's address: encrypted, without credentials, one spelling.
pub fn address(text: &str) -> Result<String> {
    let text = text.trim();
    let link = if text.contains("://") { text.into() } else { format!("{SCHEME}{text}") };
    if link.len() > MOST_LINK_BYTES {
        return Err(Failure::LinkTooLong.into());
    }
    let address = Address::parse(&link)?;
    if !address.is_secure {
        return Err(Fault { failure: Failure::NotEncrypted, detail: Some(logged(&link).into_owned()) });
    }
    Ok(format!("{SCHEME}{}{}", address.authority(), address.path))
}

/// Refuses `link` when the signed table holds its apps already.
pub(super) fn refuse_covered(link: &str) -> Result<()> {
    if address(link).is_ok_and(|link| link == COVERED) {
        return Err(Fault { failure: Failure::StoreListed, detail: Some(COVERED_NAME.into()) });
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
