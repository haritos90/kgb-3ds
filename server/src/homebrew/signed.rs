//! A table published with its signed hash, kept on card.

use std::io::{self, Read};

use sha2::{Digest, Sha256};

use super::check::{Failure, Outcome, Published, Signed, read_at_most, signed};
use super::update::{Get, digest_of, not_saved};
use super::{is_hex, is_sha256_hex};
use crate::bytes::hex;
use crate::card::{self, app_path, dirs, read_capped};
use crate::failure::{self, Fault};
use crate::net::anchors::floor::Floor;
use crate::platform::{FileWrite, Fs};
use crate::pump::Buffer;
use crate::signature::{Key, SIGNATURE_BYTES, signature_path};

/// Where a table placed on the card waits.
pub const IMPORT_DIR: &str = app_path!("/import");
/// Most bytes of a published hash file.
pub(super) const MAX_HASH_BYTES: usize = 128;
/// Starts a hash file's second line, before its time.
const SIGNED_PREFIX: &str = "signed\t";
/// Starts its third line, before the icons' hash.
const ICONS_PREFIX: &str = "icons\t";
/// Hex digits of that hash, the first of its SHA-256.
const ICONS_DIGITS: usize = 32;
/// Ends the names of a refused table's files.
const REFUSED_SUFFIX: &str = ".refused";
/// Most bytes of the file with a check's time.
const MAX_CHECKED_BYTES: u64 = 64;

/// Where a table is published and where it is kept.
#[derive(Clone, Copy, Debug)]
pub struct Table {
    /// The repository's files, without a final slash.
    pub base: &'static str,
    /// The table's file name, as published and as placed.
    pub name: &'static str,
    /// The file with its SHA-256; the signature sits beside it.
    pub hash_name: &'static str,
    pub kept: &'static str,
    pub kept_hash: &'static str,
    pub kept_signature: &'static str,
    /// The last check's time.
    pub checked: &'static str,
    pub max_bytes: u64,
}

/// A table in its part file whose signed hash holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    pub path: String,
    hash: Signed,
}

impl Verified {
    /// Fails unless the signed hash spells `digest`.
    pub fn check(&self, digest: &[u8]) -> Result<(), Failure> {
        if spells(&hash_in(&self.hash.file)?, digest) { Ok(()) } else { Err(mismatch()) }
    }
}

/// What one kind of table does around the shared check.
pub trait Keeper {
    /// Puts `table` in place if it reads; its count.
    fn keep(&mut self, table: &Verified) -> Result<usize, Failure>;
    /// What the kept table counts.
    fn count(&mut self) -> Result<usize, Failure>;
    /// Hears why a table on the card was not taken.
    fn refuse(&mut self, why: Fault);
}

pub(super) fn mismatch() -> Failure {
    Failure::Unreadable(failure::Failure::HashMismatch.into())
}

pub(super) fn unreadable(error: io::Error) -> Failure {
    Failure::Unreadable(error.into())
}

/// The hash a hash file holds.
fn hash_in(bytes: &[u8]) -> Result<String, Failure> {
    let text = std::str::from_utf8(bytes).unwrap_or_default();
    let hash = text.split_whitespace().next().unwrap_or_default();
    if is_sha256_hex(hash) { Ok(hash.to_ascii_lowercase()) } else { Err(Published::Hash.unreadable()) }
}

/// The time on a hash file's second line, if any.
fn signed_time(file: &[u8]) -> Option<u64> {
    let digits = std::str::from_utf8(file).ok()?.lines().nth(1)?.strip_prefix(SIGNED_PREFIX)?;
    // Milliseconds, a likely slip, do not fit.
    digits.parse::<u32>().ok().map(u64::from)
}

/// The first digits of the icons' SHA-256.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct IconsHash(String);

impl IconsHash {
    /// The one on a hash file's third line, if any.
    fn read(file: &[u8]) -> Option<IconsHash> {
        let digits = std::str::from_utf8(file).ok()?.lines().nth(2)?.strip_prefix(ICONS_PREFIX)?;
        (digits.len() == ICONS_DIGITS && is_hex(digits)).then(|| IconsHash(digits.to_ascii_lowercase()))
    }

    /// Whether `digest` starts with it.
    pub(super) fn is_of(&self, digest: &[u8]) -> bool {
        digest.get(..ICONS_DIGITS / 2).is_some_and(|start| spells(&self.0, start))
    }
}

/// What a hash file says of its table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stated {
    hash: String,
    /// Seconds since 1970; none in a file without them.
    signed: Option<u64>,
    pub(super) icons: Option<IconsHash>,
}

impl Stated {
    fn read(file: &[u8]) -> Result<Stated, Failure> {
        Ok(Stated { hash: hash_in(file)?, signed: signed_time(file), icons: IconsHash::read(file) })
    }

    /// Refuses a table signed before `kept`; else lifts `floor`.
    fn follow(&self, kept: Option<&Stated>, floor: &Floor, now: u64) -> Result<(), Failure> {
        // No time sorts first; one time names one table.
        let is_older = |kept: &Stated| {
            kept.signed.is_some() && (self.signed < kept.signed || self.signed == kept.signed && self.hash != kept.hash)
        };
        if kept.is_some_and(is_older) {
            return Err(Failure::Older);
        }
        floor.lift(self.signed.unwrap_or(0), now);
        Ok(())
    }
}

/// Whether `hash` spells `digest`.
fn spells(hash: &str, digest: &[u8]) -> bool {
    hex(digest).eq_ignore_ascii_case(hash)
}

/// Whether the files are at fault, not the card.
fn is_lasting(why: &Failure) -> bool {
    use failure::Failure::{HashMismatch, PublishedUnreadable, TooLarge};
    match why {
        Failure::Unsigned | Failure::BadSignature | Failure::Older => true,
        Failure::Unreadable(fault) => matches!(fault.failure, HashMismatch | PublishedUnreadable | TooLarge),
        _ => false,
    }
}

/// `why`, naming the file at `path` too.
fn located(why: &Failure, path: &str) -> Fault {
    let Fault { failure, detail } = why.fault();
    let detail = Some(detail.map_or_else(|| path.to_string(), |detail| format!("{detail}, {path}")));
    Fault { failure, detail }
}

fn import_path(name: &str) -> String {
    format!("{IMPORT_DIR}/{name}")
}

/// Whether the file `name` waits in the import folder.
fn is_placed(fs: &dyn Fs, name: &str) -> bool {
    fs.stat(&import_path(name)).is_ok_and(|entry| !entry.is_folder)
}

/// Writes `path` through a part file; failures keep the old.
fn write(fs: &dyn Fs, path: &str, bytes: &[u8]) -> Result<(), Failure> {
    card::write_whole(fs, path, bytes).map_err(not_saved)
}

/// Writes `body` to the file `part`; returns its SHA-256.
pub(super) fn receive(fs: &dyn Fs, part: &str, most: u64, body: &mut dyn Read) -> Result<Vec<u8>, Failure> {
    card::ensure_dirs(fs, dirs::APP).map_err(not_saved)?;
    let mut file = fs.create(part, None).map_err(not_saved)?;
    let digest = pour(body, file.as_mut(), most)?;
    file.finish().map_err(not_saved)?;
    Ok(digest)
}

/// Writes up to `most` bytes in whole blocks; their SHA-256.
pub(super) fn pour(body: &mut dyn Read, file: &mut dyn FileWrite, most: u64) -> Result<Vec<u8>, Failure> {
    let (mut sha, mut buffer, mut held, mut left) = (Sha256::new(), Buffer::default(), 0, most);
    let mut keep = |bytes: &[u8]| {
        sha.update(bytes);
        file.write(bytes).map_err(not_saved)
    };
    loop {
        let n = match body.read(&mut buffer[held..]) {
            Ok(0) => break,
            Ok(n) => n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(Failure::of_source(&error)),
        };
        left = left.checked_sub(n as u64).ok_or_else(|| Failure::Unreadable(failure::Failure::ReplyTooLarge.into()))?;
        held += n;
        if held == buffer.len() {
            keep(&buffer)?;
            held = 0;
        }
    }
    if held > 0 {
        keep(&buffer[..held])?;
    }
    Ok(sha.finalize().to_vec())
}

impl Table {
    pub(super) fn url(&self, name: &str) -> String {
        format!("{}/{name}", self.base)
    }

    fn part(&self) -> String {
        card::part_path(self.kept)
    }

    /// Puts back what a cut save or check moved.
    pub fn mend(&self, fs: &dyn Fs) {
        for file in [self.kept, self.kept_hash, self.kept_signature, self.checked] {
            // One that stays aside reads as missing.
            card::put_back(fs, file).ok();
        }
        // Its hash waits alone: the check was cut off.
        if is_placed(fs, self.hash_name) && !is_placed(fs, self.name) {
            self.give_back(fs);
        }
    }

    /// Keeps a signed table: the card's, else the published one.
    pub fn check(
        &self,
        fs: &dyn Fs,
        now: u64,
        key: &Key,
        floor: &Floor,
        get: &mut Get<'_>,
        keeper: &mut dyn Keeper,
    ) -> Result<Outcome, Failure> {
        self.mend(fs);
        let outcome = self.settle(fs, now, key, floor, get, keeper)?;
        write(fs, self.checked, format!("{now}\n").as_bytes())?;
        Ok(outcome)
    }

    fn settle(
        &self,
        fs: &dyn Fs,
        now: u64,
        key: &Key,
        floor: &Floor,
        get: &mut Get<'_>,
        keeper: &mut dyn Keeper,
    ) -> Result<Outcome, Failure> {
        let kept = self.stated(fs, key);
        let kept = kept.as_ref();
        if self.has_import(fs) {
            match self.placed(fs, now, key, kept, floor).and_then(|table| keeper.keep(&table)) {
                Ok(count) => {
                    self.remove_import(fs);
                    return Ok(Outcome::Imported(count));
                }
                Err(why) => {
                    let path = if is_lasting(&why) { self.set_aside(fs) } else { self.give_back(fs) };
                    match why {
                        Failure::Unsigned | Failure::BadSignature | Failure::Older | Failure::Unreadable(_) => {
                            keeper.refuse(located(&why, &path));
                        }
                        _ => return Err(why),
                    }
                }
            }
        }
        let Some(table) = self.ask(fs, now, key, kept, floor, get)? else {
            return keeper.count().map(Outcome::Unchanged);
        };
        let kept = keeper.keep(&table);
        if kept.is_err() {
            card::discard(fs, &table.path);
        }
        kept.map(Outcome::Updated)
    }

    /// The published table; none when the kept one is it.
    fn ask(
        &self,
        fs: &dyn Fs,
        now: u64,
        key: &Key,
        kept: Option<&Stated>,
        floor: &Floor,
        get: &mut Get<'_>,
    ) -> Result<Option<Verified>, Failure> {
        let url = self.url(self.hash_name);
        let mut small = |url: &str, most: usize| get(url, &mut |body| read_at_most(body, most));
        let file = small(&url, MAX_HASH_BYTES)?;
        let published = Stated::read(&file)?;
        let is_held = kept.is_some_and(|kept| kept.hash == published.hash)
            && digest_of(fs, self.kept).is_ok_and(|digest| spells(&published.hash, &digest));
        if is_held && kept == Some(&published) {
            return Ok(None);
        }
        let hash = signed(key, &url, file, &mut small)?;
        published.follow(kept, floor, now)?;
        if is_held {
            // The same table, signed at a later time.
            self.write_hash(fs, &hash)?;
            return Ok(None);
        }
        let received = get(&self.url(self.name), &mut |body| receive(fs, &self.part(), self.max_bytes, body));
        match received.and_then(|digest| if spells(&published.hash, &digest) { Ok(()) } else { Err(mismatch()) }) {
            Ok(()) => Ok(Some(Verified { path: self.part(), hash })),
            Err(failure) => {
                card::discard(fs, &self.part());
                Err(failure)
            }
        }
    }

    /// What the kept hash file says, once `key` signed it.
    pub(super) fn stated(&self, fs: &dyn Fs, key: &Key) -> Option<Stated> {
        let file = read_capped(fs, self.kept_hash, MAX_HASH_BYTES as u64).ok()?;
        let signature = read_capped(fs, self.kept_signature, SIGNATURE_BYTES as u64).ok()?;
        Stated::read(&file).ok().filter(|_| key.has_signed(&file, &signature))
    }

    /// Lifts `floor` to the time the kept table was signed.
    pub fn lift(&self, fs: &dyn Fs, now: u64, key: &Key, floor: &Floor) {
        let file = read_capped(fs, self.kept_hash, MAX_HASH_BYTES as u64).unwrap_or_default();
        // Without a time there is no signature to check.
        let kept = signed_time(&file).and_then(|_| self.stated(fs, key));
        floor.lift(kept.and_then(|kept| kept.signed).unwrap_or(0), now);
    }

    /// Whether a table waits on the card.
    pub fn has_import(&self, fs: &dyn Fs) -> bool {
        [self.hash_name, self.name].into_iter().all(|name| is_placed(fs, name))
    }

    /// The table placed on the card, once `key` signed it.
    fn placed(
        &self,
        fs: &dyn Fs,
        now: u64,
        key: &Key,
        kept: Option<&Stated>,
        floor: &Floor,
    ) -> Result<Verified, Failure> {
        let path = self.part();
        card::discard(fs, &path);
        // Moved before it is read: the network never writes here.
        fs.rename(&import_path(self.name), &path).map_err(not_saved)?;
        let read = |name: &str, most: usize| read_capped(fs, &import_path(name), most as u64);
        let file = read(self.hash_name, MAX_HASH_BYTES).map_err(unreadable)?;
        let signature = match read(&signature_path(self.hash_name), SIGNATURE_BYTES) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(Failure::Unsigned),
            Err(error) if error.kind() == io::ErrorKind::FileTooLarge => return Err(Failure::BadSignature),
            signature => signature.map_err(unreadable)?,
        };
        if !key.has_signed(&file, &signature) {
            return Err(Failure::BadSignature);
        }
        Stated::read(&file)?.follow(kept, floor, now)?;
        if fs.stat(&path).map_err(unreadable)?.size > self.max_bytes {
            return Err(Failure::Unreadable(failure::Failure::TooLarge.into()));
        }
        let digest = digest_of(fs, &path).map_err(unreadable)?;
        let table = Verified { path, hash: Signed { file, signature } };
        table.check(&digest).map(|()| table)
    }

    /// Lets the next check try the table again; its path.
    fn give_back(&self, fs: &dyn Fs) -> String {
        let path = import_path(self.name);
        // The network may have placed another since.
        fs.rename(&self.part(), &path).ok();
        path
    }

    /// Hides the files from the next check; the table's path.
    fn set_aside(&self, fs: &dyn Fs) -> String {
        let refused = |name: &str| import_path(name) + REFUSED_SUFFIX;
        let beside = [self.hash_name.to_string(), signature_path(self.hash_name)];
        let beside = beside.map(|name| (import_path(&name), refused(&name)));
        let table = refused(self.name);
        for (from, to) in beside.into_iter().chain([(self.part(), table.clone())]) {
            card::discard(fs, &to);
            fs.rename(&from, &to).ok();
        }
        table
    }

    /// Takes the table's other files, and the folder once empty.
    fn remove_import(&self, fs: &dyn Fs) {
        for name in [self.hash_name.to_string(), signature_path(self.hash_name)] {
            fs.remove_file(&import_path(&name)).ok();
        }
        card::remove_empty(fs, IMPORT_DIR).ok();
    }

    /// Puts `table` in the kept one's place, then its hash.
    pub fn place(&self, fs: &dyn Fs, table: &Verified) -> Result<(), Failure> {
        card::ensure_dirs(fs, dirs::APP).map_err(not_saved)?;
        // Table first: a lost hash only means a fresh download.
        card::replace_with(fs, &table.path, self.kept).map_err(not_saved)?;
        self.write_hash(fs, &table.hash)
    }

    fn write_hash(&self, fs: &dyn Fs, hash: &Signed) -> Result<(), Failure> {
        write(fs, self.kept_hash, &hash.file)?;
        write(fs, self.kept_signature, &hash.signature)
    }

    /// The last check's time; none without a readable one.
    pub fn last_checked(&self, fs: &dyn Fs) -> Option<u64> {
        let bytes = read_capped(fs, self.checked, MAX_CHECKED_BYTES).ok()?;
        std::str::from_utf8(&bytes).ok()?.split_whitespace().next()?.parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_file_holds_its_first_word_in_lower_case() {
        let hash = "AB".repeat(32);
        assert_eq!(hash_in(format!("{hash}  table.tsv\n").as_bytes()), Ok(hash.to_ascii_lowercase()));
        assert_eq!(hash_in(b"not a hash\n"), Err(Published::Hash.unreadable()));
        assert_eq!(hash_in(&[0xFF, 0xFE]), Err(Published::Hash.unreadable()));
    }

    #[test]
    fn the_second_line_holds_the_time_and_any_other_shape_none() {
        let hash = "0123456789abcdef".repeat(4);
        let stated = |rest: &str| Stated::read(format!("{hash}{rest}").as_bytes()).unwrap();
        let file = b"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\nsigned\t1795700000\n";
        assert_eq!(Stated::read(file), Ok(Stated { hash: hash.clone(), signed: Some(1_795_700_000), icons: None }));
        assert_eq!(file.len(), 83);
        for kept in ["\nsigned\t1795700000", "\r\nsigned\t1795700000\r\n", "\nsigned\t1795700000\nmore\n"] {
            assert_eq!(stated(kept).signed, Some(1_795_700_000), "{kept:?}");
        }
        let shapes = [
            "",
            "\n",
            "\nsigned 1795700000\n",
            "\nsigned\t\t1795700000\n",
            "\nsigned\t1795700000 \n",
            "\nsigned\t1795700000000\n",
            "\nsigned\t-5\n",
            "\nsigned\t\n",
            "\nSigned\t1795700000\n",
            "\n\nsigned\t1795700000\n",
            " signed\t1795700000\n",
        ];
        for other in shapes {
            assert_eq!(stated(other), Stated { hash: hash.clone(), signed: None, icons: None }, "{other:?}");
        }
    }

    #[test]
    fn the_third_line_holds_half_the_icons_hash_and_any_other_shape_none() {
        let (table, digest) = ("0123456789abcdef".repeat(4), [0xAB; 32]);
        let icons = |line: &str| Stated::read(format!("{table}\nsigned\t1795700000{line}").as_bytes()).unwrap().icons;
        let half = "ab".repeat(16);
        for line in [format!("\nicons\t{half}\n"), format!("\r\nicons\t{}\r\nmore\n", half.to_ascii_uppercase())] {
            let named = icons(&line).unwrap();
            assert!(named.is_of(&digest) && !named.is_of(&[0xAC; 32]) && !named.is_of(&digest[..15]), "{line:?}");
        }
        let whole = format!("{table}\nsigned\t1795700000\nicons\t{half}\n");
        assert!(whole.len() <= MAX_HASH_BYTES, "{}", whole.len());
        let shapes =
            [String::new(), format!("icons\t{half}"), format!("\nicons {half}\n"), format!("\nicons\t{half}0\n")];
        for other in shapes.into_iter().chain([format!("\nicons\t{}g\n", &half[1..]), format!("\n\nicons\t{half}\n")]) {
            assert_eq!(icons(&other), None, "{other:?}");
        }
    }
}
