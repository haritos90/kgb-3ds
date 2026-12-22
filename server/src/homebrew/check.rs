//! The homebrew check: fetches the signed table and keeps it.

use std::io::{self, Read};

use sha2::{Digest, Sha256};

use super::fetch::{DATA_BASE, FetchError, HASH_NAME, TABLE_NAME};
use super::news::{Delta, News};
use super::{MAX_TABLE_BYTES, Releases, is_sha256_hex, is_table};
use crate::bytes::hex;
use crate::failure::{self, Fault};
use crate::platform::Fs;
use crate::signature::{Key, SIGNATURE_BYTES, signature_path};
use crate::state::Note;
use crate::storage::{HASH_FILE, HASH_SIGNATURE_FILE, NEWS_FILE, RELEASES_FILE};
use crate::{card, card::app_path, card::dirs, card::read_capped};

/// The last check's time.
pub const CHECKED_FILE: &str = app_path!("/homebrew.checked");
/// Where a table placed on the card waits.
pub const IMPORT_DIR: &str = app_path!("/import");
/// Most bytes of a published hash file.
const MAX_HASH_BYTES: usize = 128;
/// Most bytes of the check file.
const MAX_CHECKED_BYTES: usize = 64;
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
}

/// A published file that did not hold what it should.
#[derive(Clone, Copy, Debug)]
pub enum Published {
    Table,
    Hash,
    Version,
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

    /// The failure's line in the log.
    pub fn note(&self) -> Note {
        Note::homebrew_check_failed(self.fault())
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
        }
    }
}

/// What a check found, with the count of apps.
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
    /// The check's line in the log.
    pub fn note(self) -> Note {
        match self {
            Outcome::Updated(apps) => Note::homebrew_updated(apps as u64),
            Outcome::Unchanged(apps) => Note::homebrew_unchanged(apps as u64),
            Outcome::Imported(apps) => Note::homebrew_imported(apps as u64),
        }
    }

    /// Whether the kept table now differs from before.
    pub fn is_new(self) -> bool {
        !matches!(self, Outcome::Unchanged(_))
    }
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
fn signed(key: &Key, url: &str, file: Vec<u8>, fetch: &mut Fetch<'_>) -> Result<Signed, Failure> {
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
    fetch: &mut Fetch<'_>,
    // Hears why a card table was refused.
    warn: &mut dyn FnMut(Note),
) -> Result<Outcome, Failure> {
    if has_import(fs) {
        match imported(fs, key) {
            Ok(table) => {
                let apps = keep(fs, now, &table)?;
                remove_import(fs);
                return Ok(Outcome::Imported(apps));
            }
            Err(refused) => warn(refused.note()),
        }
    }
    let url = format!("{DATA_BASE}/{HASH_NAME}");
    let file = fetch(&url, MAX_HASH_BYTES)?;
    let published = hash_in(&file)?;
    if let Some(kept) = Table::kept(fs, key).filter(|kept| kept.hash == published) {
        write_checked(fs, now)?;
        return Ok(Outcome::Unchanged(kept.list.releases.len()));
    }
    let signed = signed(key, &url, file, fetch)?;
    let table = Table::of(signed, fetch(&format!("{DATA_BASE}/{TABLE_NAME}"), MAX_TABLE_BYTES)?)?;
    keep(fs, now, &table).map(Outcome::Updated)
}

/// A table whose bytes hash to its signed hash.
struct Table {
    hash: String,
    signed: Signed,
    bytes: Vec<u8>,
    list: Releases,
}

impl Table {
    /// `bytes`, when they match `signed` and list an app.
    fn of(signed: Signed, bytes: Vec<u8>) -> Result<Table, Failure> {
        let hash = hash_in(&signed.file)?;
        if !hex(&Sha256::digest(&bytes)).eq_ignore_ascii_case(&hash) {
            return Err(Failure::Unreadable(failure::Failure::HashMismatch.into()));
        }
        let list = Releases::parse(&String::from_utf8_lossy(&bytes)).filter(|list| !list.releases.is_empty());
        let list = list.ok_or_else(|| Published::Table.unreadable())?;
        Ok(Table { hash, signed, bytes, list })
    }

    /// The card's table; none once a byte of it changed.
    fn kept(fs: &dyn Fs, key: &Key) -> Option<Table> {
        let read = |path: &str, most: usize| read_capped(fs, path, most as u64).ok();
        let signed =
            Signed { file: read(HASH_FILE, MAX_HASH_BYTES)?, signature: read(HASH_SIGNATURE_FILE, SIGNATURE_BYTES)? };
        let is_signed = key.has_signed(&signed.file, &signed.signature);
        Table::of(signed, is_signed.then(|| read(RELEASES_FILE, MAX_TABLE_BYTES)).flatten()?).ok()
    }
}

/// Keeps `table` and what it changes; returns its app count.
fn keep(fs: &dyn Fs, now: u64, table: &Table) -> Result<usize, Failure> {
    let before = Releases::kept(fs).releases;
    let delta = Delta::between(&before, &table.list.releases);
    let news = News::read(fs, now).after(&delta, now, before.is_empty());
    // News first: a lost table brings the same news again.
    write(fs, NEWS_FILE, news.text().as_bytes())?;
    // Table first: a lost hash only means a fresh download.
    write(fs, RELEASES_FILE, &table.bytes)?;
    write(fs, HASH_FILE, &table.signed.file)?;
    write(fs, HASH_SIGNATURE_FILE, &table.signed.signature)?;
    write_checked(fs, now)?;
    Ok(table.list.releases.len())
}

/// The table placed on the card, once `key` signed it.
fn imported(fs: &dyn Fs, key: &Key) -> Result<Table, Failure> {
    let read = |name: &str, most: usize| read_capped(fs, &import_path(name), most as u64);
    let file = read(HASH_NAME, MAX_HASH_BYTES).map_err(|error| Failure::Unreadable(error.into()))?;
    let signature = match read(&signature_path(HASH_NAME), SIGNATURE_BYTES) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(Failure::Unsigned),
        signature => signature.map_err(|_| Failure::BadSignature)?,
    };
    if !key.has_signed(&file, &signature) {
        return Err(Failure::BadSignature);
    }
    let bytes = read(TABLE_NAME, MAX_TABLE_BYTES).map_err(|error| Failure::Unreadable(error.into()))?;
    Table::of(Signed { file, signature }, bytes)
}

/// Whether a table waits on the card.
pub fn has_import(fs: &dyn Fs) -> bool {
    [HASH_NAME, TABLE_NAME].iter().all(|name| fs.stat(&import_path(name)).is_ok())
}

fn import_path(name: &str) -> String {
    format!("{IMPORT_DIR}/{name}")
}

/// Takes the used files away, and the folder once empty.
fn remove_import(fs: &dyn Fs) {
    for name in [HASH_NAME.to_string(), signature_path(HASH_NAME), TABLE_NAME.to_string()] {
        fs.remove_file(&import_path(&name)).ok();
    }
    card::remove_empty(fs, IMPORT_DIR).ok();
}

/// The hash a hash file holds.
fn hash_in(bytes: &[u8]) -> Result<String, Failure> {
    let text = std::str::from_utf8(bytes).unwrap_or_default();
    let hash = text.split_whitespace().next().unwrap_or_default();
    if is_sha256_hex(hash) { Ok(hash.to_ascii_lowercase()) } else { Err(Published::Hash.unreadable()) }
}

/// Writes `path` through a part file; failures keep the old.
fn write(fs: &dyn Fs, path: &str, bytes: &[u8]) -> Result<(), Failure> {
    replace(fs, path, bytes).map_err(|error| Failure::NotSaved(error.into()))
}

fn replace(fs: &dyn Fs, path: &str, bytes: &[u8]) -> io::Result<()> {
    [dirs::HOMEBREW, dirs::APP].iter().try_for_each(|dir| card::ensure_dir(fs, dir))?;
    card::write_whole(fs, path, bytes)
}

/// Keeps when the table was last known current.
fn write_checked(fs: &dyn Fs, now: u64) -> Result<(), Failure> {
    write(fs, CHECKED_FILE, format!("{now}\n").as_bytes())
}

/// The check file's time; a count may follow it.
fn read_checked(fs: &dyn Fs) -> Option<u64> {
    let bytes = read_capped(fs, CHECKED_FILE, MAX_CHECKED_BYTES as u64).ok()?;
    std::str::from_utf8(&bytes).ok()?.split_whitespace().next()?.parse().ok()
}

/// When the table was checked; 0 without a readable one.
pub fn last_checked(fs: &dyn Fs) -> u64 {
    let Ok(mut file) = fs.open(RELEASES_FILE) else { return 0 };
    let mut head = [0; HEADER_BYTES];
    let n = file.read_at(0, &mut head).unwrap_or(0);
    let is_ours = head.get(..n).is_some_and(|head| is_table(&String::from_utf8_lossy(head)));
    read_checked(fs).filter(|_| is_ours).unwrap_or(0)
}

#[cfg(test)]
mod tests;
