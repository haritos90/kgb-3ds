//! The homebrew check: fetches the signed table and keeps it.

use std::io::{self, Read};

use super::fetch::{DATA_BASE, FetchError, HASH_NAME, TABLE_NAME};
use super::news::{Delta, News};
use super::signed::{Keeper, Table, Verified};
use super::update::{Get, not_saved};
use super::{MAX_TABLE_BYTES, Releases, is_table};
use crate::failure::{self, Fault};
use crate::net::anchors::floor::Floor;
use crate::platform::Fs;
use crate::signature::{Key, SIGNATURE_BYTES, signature_path};
use crate::state::Note;
use crate::storage::{HASH_FILE, HASH_SIGNATURE_FILE, NEWS_FILE, RELEASES_FILE};
use crate::{card, card::app_path, card::dirs, card::read_capped};

/// The homebrew table, as published and as kept.
pub const TABLE: Table = Table {
    base: DATA_BASE,
    name: TABLE_NAME,
    hash_name: HASH_NAME,
    kept: RELEASES_FILE,
    kept_hash: HASH_FILE,
    kept_signature: HASH_SIGNATURE_FILE,
    checked: app_path!("/homebrew.checked"),
    max_bytes: MAX_TABLE_BYTES as u64,
};
/// Enough of the table for its header.
const HEADER_BYTES: usize = 512;
/// The status of a file the site lacks.
const NOT_FOUND: u32 = 404;

/// Why a check failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    NoWifi,
    /// The site was unreachable, and how.
    Unreachable(Fault),
    /// The site, if named, answered with another error status.
    Answered(u32, Option<String>),
    /// The secure connection was refused.
    Refused,
    /// No signature came with the file.
    Unsigned,
    /// The signature belongs to another key or file.
    BadSignature,
    /// What came was unreadable, and why.
    Unreadable(Fault),
    /// Writing the table to the card failed.
    NotSaved(Fault),
    /// Signed before the kept table, or at no known time.
    Older,
}

/// A published file that did not hold what it should.
#[derive(Clone, Copy, Debug)]
pub enum Published {
    Table,
    Hash,
    Version,
    Icons,
}

impl Published {
    /// The failure of reading it.
    pub fn unreadable(self) -> Failure {
        let detail = Some(format!("{self:?}"));
        Failure::Unreadable(Fault { failure: failure::Failure::PublishedUnreadable, detail })
    }
}

impl From<FetchError> for Failure {
    fn from(error: FetchError) -> Failure {
        match error {
            FetchError::NoNetwork => Failure::NoWifi,
            FetchError::Refused => Failure::Refused,
            FetchError::Status(status, host) => Failure::Answered(status, host),
            other => Failure::Unreachable(other.fault()),
        }
    }
}

impl Failure {
    /// A body's error; a transport's own error keeps its kind.
    pub(crate) fn of_source(error: &io::Error) -> Failure {
        match error.get_ref().and_then(|inner| inner.downcast_ref::<FetchError>()) {
            Some(fetch) => fetch.clone().into(),
            None => Failure::Unreachable(Fault::of_io(error)),
        }
    }

    /// The failure a person reads.
    pub fn fault(&self) -> Fault {
        match self {
            Failure::NoWifi => failure::Failure::NoWifi.into(),
            Failure::Answered(status, host) => FetchError::Status(*status, host.clone()).fault(),
            Failure::Refused => FetchError::Refused.fault(),
            Failure::Unsigned => failure::Failure::PublishedUnsigned.into(),
            Failure::BadSignature => failure::Failure::PublishedSignatureWrong.into(),
            Failure::Unreachable(fault) | Failure::Unreadable(fault) | Failure::NotSaved(fault) => fault.clone(),
            Failure::Older => failure::Failure::ListOlder.into(),
        }
    }
}

/// What a table's check found, with the count it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A new table was kept.
    Updated(usize),
    /// The table was current; only its time moved.
    Unchanged(usize),
    /// The table came from the card.
    Imported(usize),
}

impl Outcome {
    /// Whether the kept table now differs from before.
    pub fn is_new(self) -> bool {
        !matches!(self, Outcome::Unchanged(_))
    }

    pub fn count(self) -> usize {
        match self {
            Outcome::Updated(count) | Outcome::Unchanged(count) | Outcome::Imported(count) => count,
        }
    }
}

/// The homebrew check's line in the log.
pub fn note(outcome: Outcome) -> Note {
    match outcome {
        Outcome::Updated(apps) => Note::homebrew_updated(apps as u64),
        Outcome::Unchanged(apps) => Note::homebrew_unchanged(apps as u64),
        Outcome::Imported(apps) => Note::homebrew_imported(apps as u64),
    }
}

/// A failed homebrew check's line in the log.
pub fn failure_note(failure: &Failure) -> Note {
    Note::homebrew_check_failed(failure.fault())
}

/// Gets a URL's body, refusing more than so many bytes.
pub type Fetch<'a> = dyn FnMut(&str, usize) -> Result<Vec<u8>, Failure> + 'a;

/// A body read whole; more than `most` bytes is refused.
pub fn read_at_most(body: impl Read, most: usize) -> Result<Vec<u8>, Failure> {
    let mut bytes = Vec::new();
    body.take(most as u64 + 1).read_to_end(&mut bytes).map_err(|error| Failure::of_source(&error))?;
    if bytes.len() > most {
        return Err(Failure::Unreadable(failure::Failure::ReplyTooLarge.into()));
    }
    Ok(bytes)
}

/// A published file and the signature that holds for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signed {
    pub file: Vec<u8>,
    pub signature: Vec<u8>,
}

/// The file at `url` with `key`'s signature, once it holds.
pub fn vouched(key: &Key, url: &str, most: usize, fetch: &mut Fetch<'_>) -> Result<Signed, Failure> {
    let file = fetch(url, most)?;
    signed(key, url, file, fetch)
}

/// `file` from `url`, once its published signature holds.
pub(super) fn signed(key: &Key, url: &str, file: Vec<u8>, fetch: &mut Fetch<'_>) -> Result<Signed, Failure> {
    let signature = match fetch(&signature_path(url), SIGNATURE_BYTES) {
        Err(Failure::Answered(NOT_FOUND, _)) => return Err(Failure::Unsigned),
        Err(Failure::Unreadable(_)) => return Err(Failure::BadSignature),
        signature => signature?,
    };
    if key.has_signed(&file, &signature) { Ok(Signed { file, signature }) } else { Err(Failure::BadSignature) }
}

/// Keeps a signed table: the card's, else the published one.
pub fn check(
    fs: &dyn Fs,
    now: u64,
    key: &Key,
    // Signed times lift it.
    floor: &Floor,
    get: &mut Get<'_>,
    // Hears why a card table was refused.
    warn: &mut dyn FnMut(Note),
) -> Result<Outcome, Failure> {
    card::put_back(fs, NEWS_FILE).ok();
    TABLE.check(fs, now, key, floor, get, &mut Apps { fs, now, warn })
}

/// Whether a table waits on the card.
pub fn has_import(fs: &dyn Fs) -> bool {
    TABLE.has_import(fs)
}

/// Keeps the homebrew table and the marks it brings.
struct Apps<'a> {
    fs: &'a dyn Fs,
    now: u64,
    warn: &'a mut dyn FnMut(Note),
}

/// The apps of the table at `path`; one at least.
fn listed(fs: &dyn Fs, path: &str) -> Result<Releases, Failure> {
    let bytes = read_capped(fs, path, MAX_TABLE_BYTES as u64).map_err(|error| Failure::Unreadable(error.into()))?;
    let list = Releases::parse(&String::from_utf8_lossy(&bytes)).filter(|list| !list.releases.is_empty());
    list.ok_or_else(|| Published::Table.unreadable())
}

impl Keeper for Apps<'_> {
    fn keep(&mut self, table: &Verified) -> Result<usize, Failure> {
        let list = listed(self.fs, &table.path)?;
        let before = Releases::kept(self.fs).releases;
        let delta = Delta::between(&before, &list.releases);
        let news = News::read(self.fs, self.now).after(&delta, self.now, before.is_empty());
        card::ensure_dirs(self.fs, dirs::APP).map_err(not_saved)?;
        // News first: a lost table brings the same news again.
        card::write_whole(self.fs, NEWS_FILE, news.text().as_bytes()).map_err(not_saved)?;
        TABLE.place(self.fs, table)?;
        Ok(list.releases.len())
    }

    fn count(&mut self) -> Result<usize, Failure> {
        Ok(listed(self.fs, RELEASES_FILE)?.releases.len())
    }

    fn refuse(&mut self, why: Fault) {
        (self.warn)(Note::homebrew_check_failed(why));
    }
}

/// When the table was checked; 0 without a readable one.
pub fn last_checked(fs: &dyn Fs) -> u64 {
    // The app starts here, perhaps after a cut save.
    TABLE.mend(fs);
    card::put_back(fs, NEWS_FILE).ok();
    let Ok(mut file) = fs.open(RELEASES_FILE) else { return 0 };
    let mut head = [0; HEADER_BYTES];
    let n = file.read_at(0, &mut head).unwrap_or(0);
    let is_ours = head.get(..n).is_some_and(|head| is_table(&String::from_utf8_lossy(head)));
    TABLE.last_checked(fs).filter(|_| is_ours).unwrap_or(0)
}

#[cfg(test)]
mod tests;
