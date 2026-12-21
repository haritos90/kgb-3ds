//! The homebrew check: asks the data branch, keeps its table.

use std::io::{self, Read};

use sha2::{Digest, Sha256};

use super::fetch::{DATA_BASE, FetchError, HASH_NAME, TABLE_NAME};
use super::patch::{self, MAX_PATCH_BYTES, PATCH_DIR, PATCH_SUFFIX};
use super::unpack::gunzip;
use super::{MAX_TABLE_BYTES, Releases, is_sha256_hex};
use crate::bytes::hex;
use crate::failure::{self, Fault};
use crate::net::anchors::floor::Floor;
use crate::platform::Fs;
use crate::signature::{Key, SIGNATURE_BYTES, signature_path};
use crate::state::Note;
use crate::storage::{HASH_FILE, HASH_SIGNATURE_FILE, RELEASES_FILE};
use crate::{card, card::app_path, card::dirs, card::read_capped};

/// The last check's time and the table's app count.
pub const CHECKED_FILE: &str = app_path!("/homebrew.checked");
/// Where a table placed on the card waits.
pub const IMPORT_DIR: &str = app_path!("/import");
/// Most bytes of a published hash file.
const MAX_HASH_BYTES: usize = 128;
/// Most bytes of the check file: two numbers.
const MAX_CHECKED_BYTES: usize = 64;
/// Most bytes of a compressed table or patch.
const MAX_PACKED_BYTES: usize = 1 << 18;
/// Enough of the table for its first line.
const CHECKED_LINE_BYTES: usize = 32;
/// Starts a hash file's second line; older apps ignore it.
const SIGNED_PREFIX: &str = "signed\t";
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
    /// Made before the signed table kept.
    Older,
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
            Failure::Older => failure::Failure::ListOlder.into(),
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

    /// How many apps the kept table lists.
    fn apps(self) -> usize {
        match self {
            Outcome::Updated(apps) | Outcome::Unchanged(apps) | Outcome::Imported(apps) => apps,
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
    // Signed times raise it.
    floor: &Floor,
    fetch: &mut Fetch<'_>,
    // Hears why a card table was refused.
    warn: &mut dyn FnMut(Note),
) -> Result<Outcome, Failure> {
    if has_import(fs) {
        match imported(fs, key) {
            Ok((signed, table)) => match keep(fs, now, floor, &signed, &Kept::read(fs, key), || Ok(table)) {
                Err(Failure::Older) => warn(Failure::Older.note()),
                kept => {
                    let outcome = kept?;
                    remove_import(fs);
                    return Ok(Outcome::Imported(outcome.apps()));
                }
            },
            Err(refused) => warn(refused.note()),
        }
    }
    let signed = vouched(key, &format!("{DATA_BASE}/{HASH_NAME}"), MAX_HASH_BYTES, fetch)?;
    let published = hash_in(&signed.file)?;
    let kept = Kept::read(fs, key);
    keep(fs, now, floor, &signed, &kept, || match patched(fs, kept.hash.as_deref(), &published, fetch) {
        Some(table) => Ok(table.into_bytes()),
        None => whole(&published, fetch),
    })
}

/// The card's hash file: hash, signature and signed time.
struct Kept {
    hash: Option<String>,
    time: Option<u64>,
    is_signed: bool,
}

impl Kept {
    fn read(fs: &dyn Fs, key: &Key) -> Kept {
        let file = read_capped(fs, HASH_FILE, MAX_HASH_BYTES as u64).unwrap_or_default();
        let signature = read_capped(fs, HASH_SIGNATURE_FILE, SIGNATURE_BYTES as u64).unwrap_or_default();
        let is_signed = key.has_signed(&file, &signature);
        let time = is_signed.then(|| signed_time(&file)).flatten();
        Kept { hash: hash_in(&file).ok(), time, is_signed }
    }

    /// The kept table's own time, once vouched.
    fn checked(&self, fs: &dyn Fs) -> u64 {
        let Some(hash) = self.hash.as_deref().filter(|_| self.is_signed) else { return 0 };
        let Ok(table) = read_capped(fs, RELEASES_FILE, MAX_TABLE_BYTES as u64) else { return 0 };
        if !hex(&Sha256::digest(&table)).eq_ignore_ascii_case(hash) {
            return 0;
        }
        Releases::checked_in(&String::from_utf8_lossy(&table))
    }
}

/// Keeps the table `signed` names; `kept` is the card's.
fn keep(
    fs: &dyn Fs,
    now: u64,
    floor: &Floor,
    signed: &Signed,
    kept: &Kept,
    unpacked: impl FnOnce() -> Result<Vec<u8>, Failure>,
) -> Result<Outcome, Failure> {
    let published = hash_in(&signed.file)?;
    let time = signed_time(&signed.file);
    if time < kept.time {
        return Err(Failure::Older);
    }
    // Its signature has just held.
    floor.lift(time.unwrap_or(0));
    let is_same = kept.hash.as_deref() == Some(published.as_str());
    let is_kept = is_same && fs.stat(RELEASES_FILE).is_ok_and(|entry| !entry.is_folder);
    if let Some(apps) = is_kept.then(|| kept_apps(fs)).flatten() {
        if !kept.is_signed || time > kept.time {
            write_signed(fs, signed)?;
        }
        write(fs, CHECKED_FILE, Checked { at: now, apps }.text().as_bytes())?;
        return Ok(Outcome::Unchanged(apps));
    }
    let table = unpacked()?;
    let list = Releases::parse(&String::from_utf8_lossy(&table));
    if list.checked == 0 {
        return Err(Published::Table.unreadable());
    }
    if list.checked < kept.checked(fs) {
        return Err(Failure::Older);
    }
    // Only a vouched table gets here.
    floor.lift(list.checked);
    let apps = list.releases.len();
    // Table first: a lost hash only means a fresh download.
    write(fs, RELEASES_FILE, &table)?;
    write_signed(fs, signed)?;
    write(fs, CHECKED_FILE, Checked { at: now, apps }.text().as_bytes())?;
    Ok(Outcome::Updated(apps))
}

/// Keeps a hash file as published, with its signature.
fn write_signed(fs: &dyn Fs, signed: &Signed) -> Result<(), Failure> {
    write(fs, HASH_FILE, &signed.file)?;
    write(fs, HASH_SIGNATURE_FILE, &signed.signature)
}

/// The check file's two numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Checked {
    /// Seconds since 1970.
    at: u64,
    apps: usize,
}

impl Checked {
    fn text(self) -> String {
        format!("{}\t{}\n", self.at, self.apps)
    }

    fn parse(text: &str) -> Option<Checked> {
        let (at, apps) = text.trim().split_once('\t')?;
        Some(Checked { at: at.parse().ok()?, apps: apps.parse().ok()? })
    }

    fn read(fs: &dyn Fs) -> Option<Checked> {
        let bytes = read_capped(fs, CHECKED_FILE, MAX_CHECKED_BYTES as u64).ok()?;
        Checked::parse(std::str::from_utf8(&bytes).ok()?)
    }
}

/// Apps the kept table lists, from the check file first.
fn kept_apps(fs: &dyn Fs) -> Option<usize> {
    let counted = || {
        let table = read_capped(fs, RELEASES_FILE, MAX_TABLE_BYTES as u64).ok()?;
        Some(Releases::parse(&String::from_utf8_lossy(&table))).filter(|list| list.checked != 0)
    };
    Checked::read(fs).map(|checked| checked.apps).or_else(|| counted().map(|list| list.releases.len()))
}

/// The table unpacked and checked against `published`.
fn verified(packed: &[u8], published: &str) -> Result<Vec<u8>, Failure> {
    let unpacked = |damage| Fault { failure: failure::Failure::TableUnpackFailed, detail: Some(format!("{damage:?}")) };
    let table = gunzip(packed, MAX_TABLE_BYTES).map_err(|damage| Failure::Unreadable(unpacked(damage)))?;
    if !hex(&Sha256::digest(&table)).eq_ignore_ascii_case(published) {
        return Err(Failure::Unreadable(failure::Failure::HashMismatch.into()));
    }
    Ok(table)
}

/// The whole published table.
fn whole(published: &str, fetch: &mut Fetch<'_>) -> Result<Vec<u8>, Failure> {
    verified(&fetch(&format!("{DATA_BASE}/{TABLE_NAME}"), MAX_PACKED_BYTES)?, published)
}

/// The published table patched from `kept`; None on any doubt.
fn patched(fs: &dyn Fs, kept: Option<&str>, published: &str, fetch: &mut Fetch<'_>) -> Option<String> {
    let kept = kept?;
    let table = read_capped(fs, RELEASES_FILE, MAX_TABLE_BYTES as u64).ok()?;
    let packed = fetch(&format!("{DATA_BASE}/{PATCH_DIR}/{kept}{PATCH_SUFFIX}"), MAX_PACKED_BYTES).ok()?;
    let body = gunzip(&packed, MAX_PATCH_BYTES).ok()?;
    patch::apply(std::str::from_utf8(&table).ok()?, std::str::from_utf8(&body).ok()?, kept, published)
}

/// The card's hash file and table, once `key` signed it.
fn imported(fs: &dyn Fs, key: &Key) -> Result<(Signed, Vec<u8>), Failure> {
    let read = |name: &str, most: usize| read_capped(fs, &import_path(name), most as u64);
    let hash_file = read(HASH_NAME, MAX_HASH_BYTES).map_err(|error| Failure::Unreadable(error.into()))?;
    let signature = match read(&signature_path(HASH_NAME), SIGNATURE_BYTES) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(Failure::Unsigned),
        signature => signature.map_err(|_| Failure::BadSignature)?,
    };
    if !key.has_signed(&hash_file, &signature) {
        return Err(Failure::BadSignature);
    }
    let published = hash_in(&hash_file)?;
    let packed = read(TABLE_NAME, MAX_PACKED_BYTES).map_err(|error| Failure::Unreadable(error.into()))?;
    let table = verified(&packed, &published)?;
    if Releases::parse(&String::from_utf8_lossy(&table)).checked == 0 {
        return Err(Published::Table.unreadable());
    }
    Ok((Signed { file: hash_file, signature }, table))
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

/// The kept hash file's signed time, once `key`'s signature holds.
pub fn kept_time(fs: &dyn Fs, key: &Key) -> Option<u64> {
    Kept::read(fs, key).time
}

/// The time a hash file's second line gives.
fn signed_time(file: &[u8]) -> Option<u64> {
    let line = std::str::from_utf8(file).ok()?.lines().nth(1)?;
    line.strip_prefix(SIGNED_PREFIX)?.parse().ok()
}

/// Writes `path` through a part file; failures keep the old.
fn write(fs: &dyn Fs, path: &str, bytes: &[u8]) -> Result<(), Failure> {
    replace(fs, path, bytes).map_err(|error| Failure::NotSaved(error.into()))
}

fn replace(fs: &dyn Fs, path: &str, bytes: &[u8]) -> io::Result<()> {
    [dirs::HOMEBREW, dirs::APP].iter().try_for_each(|dir| card::ensure_dir(fs, dir))?;
    card::write_whole(fs, path, bytes)
}

/// When the table was last checked; 0 without one.
pub fn last_checked(fs: &dyn Fs) -> u64 {
    if let Some(checked) = Checked::read(fs) {
        return checked.at;
    }
    let Ok(mut file) = fs.open(RELEASES_FILE) else { return 0 };
    let mut head = [0; CHECKED_LINE_BYTES];
    let n = file.read_at(0, &mut head).unwrap_or(0);
    Releases::checked_in(&String::from_utf8_lossy(&head[..n]))
}

#[cfg(test)]
mod tests;
