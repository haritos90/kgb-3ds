//! The app's newest release: downloaded, checked, kept until installed.

pub mod declined;

use std::io::{self, Read};
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::check::{Failure, Signed};
use super::latest::{MAX_LATEST_BYTES, Newest};
use crate::cia::Header;
use crate::failure::{self, Fault};
use crate::platform::{Fs, System};
use crate::pump::{self, Buffer, Sink, Source};
use crate::signature::{Key, Release, SIGNATURE_BYTES, signature_path};
use crate::state::{Job, JobEnd, Kind, Note, Reach, State, Subject, Transfer};
use crate::undo::{self, Room};
use crate::{NAME, card, card::app_path, card::read_kept};

/// Where a downloaded release waits.
pub const UPDATE_DIR: &str = app_path!("/update");
/// The package as the release names it.
pub const PACKAGE_NAME: &str = concat!(lang::app_id!(), ".cia");
/// The package, kept until installed.
pub const PACKAGE_FILE: &str = app_path!("/update/", lang::app_id!(), ".cia");
/// Its `version.txt` as published; its signature sits beside it.
const RELEASE_FILE: &str = app_path!("/update/version.txt");
/// A package's fixed header, which tells its size.
const HEAD_BYTES: usize = 0x20;
/// Room kept beside the package for its version file.
const RELEASE_ROOM_BYTES: u64 = 4096;

/// Takes a body as it arrives; returns what it kept.
pub type Take<'a> = dyn FnMut(&mut dyn Read) -> Result<Vec<u8>, Failure> + 'a;
/// Gets a URL, its body handed to a taker.
pub type Get<'a> = dyn FnMut(&str, &mut Take<'_>) -> Result<Vec<u8>, Failure> + 'a;
/// As `Get`, for the job given; its cancel ends it.
pub type GetFor<'a> = dyn FnMut(&Transfer, &str, &mut Take<'_>) -> Result<Vec<u8>, Failure> + 'a;

/// A release on the card, signed and newer than running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ready {
    pub version: String,
    /// The signed line of `version.txt`, without its end.
    pub line: String,
    pub signature: Vec<u8>,
}

impl Ready {
    /// The release `newest` names, as its signed line.
    #[optimize(size)]
    fn of(newest: &Newest) -> Option<Ready> {
        let line = std::str::from_utf8(&newest.proof.file).ok()?.strip_suffix('\n')?;
        let (version, signature) = (newest.latest.version.clone(), newest.proof.signature.clone());
        Some(Ready { version, line: line.into(), signature })
    }

    /// What `key` vouches for: the package's hash.
    #[optimize(size)]
    fn release(&self, key: &Key) -> Option<Release> {
        Release::vouched(key, &self.line, &self.signature)
    }
}

/// The job that downloads `version`.
#[optimize(size)]
pub fn job(version: &str) -> Job {
    Job::new(Kind::Download, Subject::Title(format!("{NAME} {version}")))
}

/// The release kept on the card: signed, whole and newer.
#[optimize(size)]
pub fn kept(fs: &dyn Fs, key: &Key, running: &str) -> Option<Ready> {
    let file = read_kept(fs, RELEASE_FILE, MAX_LATEST_BYTES as u64).ok()?;
    let signature = read_kept(fs, &signature_path(RELEASE_FILE), SIGNATURE_BYTES as u64).ok()?;
    let newest = Newest::of(Signed { file, signature })?;
    let ready = Ready::of(&newest).filter(|ready| ready.release(key).is_some())?;
    let is_whole = fs.stat(PACKAGE_FILE).is_ok_and(|entry| !entry.is_folder);
    (is_whole && newest.latest.is_newer_than(running)).then_some(ready)
}

/// The kept release, or nothing left of a stale one.
#[optimize(size)]
pub fn tidy(fs: &dyn Fs, key: &Key, running: &str) -> Option<Ready> {
    let ready = kept(fs, key, running);
    if ready.is_none() && fs.stat(UPDATE_DIR).is_ok() {
        discard(fs);
    }
    ready
}

/// Removes the kept release, whatever is left of it.
#[optimize(size)]
pub fn discard(fs: &dyn Fs) {
    let files = [PACKAGE_FILE.to_string(), RELEASE_FILE.into(), declined::DECLINED_FILE.into()];
    for file in files.into_iter().chain(card::part_paths(PACKAGE_FILE)).chain([signature_path(RELEASE_FILE)]) {
        card::discard(fs, &file);
    }
    card::remove_empty(fs, UPDATE_DIR).ok();
}

/// Brings `newest` to the card; none when cancelled or older.
#[optimize(size)]
pub fn bring(
    system: &dyn System,
    state: &Arc<State>,
    fs: &dyn Fs,
    key: &Key,
    running: &str,
    newest: &Newest,
    get: &mut GetFor<'_>,
) -> Result<Option<Ready>, Fault> {
    let version = newest.latest.version.as_str();
    // Nothing newer published: a kept one was withdrawn or installed.
    if !newest.latest.is_newer_than(running) {
        if fs.stat(UPDATE_DIR).is_ok() {
            discard(fs);
        }
        return Ok(None);
    }
    if let Some(ready) = verified(fs, key, running, newest) {
        state.log(Note::update_ready(version, package_size(fs)));
        return Ok(Some(ready));
    }
    let active = state.begin(job(version), 0, Reach::Anywhere);
    match download(system, state, fs, key, newest, &active.transfer, get) {
        Ok(ready) => {
            state.log(Note::update_ready(version, active.transfer.done()));
            active.end(JobEnd::Ready);
            Ok(Some(ready))
        }
        Err(_) if active.transfer.is_cancelled() => {
            state.log(Note::update_download_cancelled(version));
            active.end(JobEnd::Cancelled);
            Ok(None)
        }
        Err(failure) => {
            let fault = failure.fault();
            state.log(Note::update_download_failed(version, fault.clone()));
            active.end(JobEnd::Failed(fault.clone()));
            Err(fault)
        }
    }
}

/// The kept release, when it is `newest` and hashes right.
#[optimize(size)]
fn verified(fs: &dyn Fs, key: &Key, running: &str, newest: &Newest) -> Option<Ready> {
    let ready = kept(fs, key, running).filter(|ready| Ready::of(newest).as_ref() == Some(ready))?;
    let digest = digest_of(fs, PACKAGE_FILE).ok()?;
    ready.release(key).is_some_and(|release| release.is_package(&digest)).then_some(ready)
}

#[optimize(size)]
fn package_size(fs: &dyn Fs) -> u64 {
    fs.stat(PACKAGE_FILE).map_or(0, |entry| entry.size)
}

/// The SHA-256 of the file at `path`.
#[optimize(size)]
pub(crate) fn digest_of(fs: &dyn Fs, path: &str) -> io::Result<Vec<u8>> {
    let mut file = fs.open(path)?;
    let (mut sha, mut buffer, size) = (Sha256::new(), Buffer::default(), file.size());
    let mut offset = 0;
    while offset < size {
        let n = file.read_at(offset, &mut buffer)?;
        if n == 0 {
            return Err(failure::Failure::FileChanged.io(io::ErrorKind::UnexpectedEof));
        }
        sha.update(&buffer[..n]);
        offset += n as u64;
    }
    Ok(sha.finalize().to_vec())
}

#[optimize(size)]
pub(crate) fn not_saved(error: io::Error) -> Failure {
    Failure::NotSaved(error.into())
}

/// Downloads the package `newest` names; kept if it hashes right.
#[optimize(size)]
fn download(
    system: &dyn System,
    state: &State,
    fs: &dyn Fs,
    key: &Key,
    newest: &Newest,
    job: &Arc<Transfer>,
    get: &mut GetFor<'_>,
) -> Result<Ready, Failure> {
    let ready = Ready::of(newest).ok_or(Failure::BadSignature)?;
    let release = ready.release(key).ok_or(Failure::BadSignature)?;
    // A newer release replaces any kept one.
    discard(fs);
    card::ensure_dirs(fs, UPDATE_DIR).map_err(not_saved)?;
    let digest = get(job, &newest.latest.package_url(), &mut |body| receive(system, state, fs, job, body));
    let kept = digest.and_then(|digest| {
        if !release.is_package(&digest) {
            return Err(Failure::Unreadable(failure::Failure::ReleaseMismatch.into()));
        }
        fs.rename(&card::part_path(PACKAGE_FILE), PACKAGE_FILE).map_err(not_saved)?;
        card::write_whole(fs, RELEASE_FILE, &newest.proof.file).map_err(not_saved)?;
        card::write_whole(fs, &signature_path(RELEASE_FILE), &ready.signature).map_err(not_saved)
    });
    match kept {
        Ok(()) => Ok(ready),
        Err(failure) => {
            discard(fs);
            Err(failure)
        }
    }
}

/// A body hashed as it passes, capped at its size.
struct Hashed<'a> {
    body: &'a mut dyn Read,
    sha: Sha256,
    left: u64,
}

impl Read for Hashed<'_> {
    #[optimize(size)]
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let most = buffer.len().min(usize::try_from(self.left.saturating_add(1)).unwrap_or(usize::MAX));
        let n = self.body.read(&mut buffer[..most])?;
        if n as u64 > self.left {
            return Err(failure::Failure::ReplyTooLarge.io(io::ErrorKind::InvalidData));
        }
        self.left -= n as u64;
        self.sha.update(&buffer[..n]);
        Ok(n)
    }
}

impl Source for Hashed<'_> {}

/// Writes the package to its part file; returns its SHA-256.
#[optimize(size)]
fn receive(
    system: &dyn System,
    state: &State,
    fs: &dyn Fs,
    job: &Arc<Transfer>,
    body: &mut dyn Read,
) -> Result<Vec<u8>, Failure> {
    let mut head = [0; HEAD_BYTES];
    body.read_exact(&mut head).map_err(|error| Failure::of_source(&error))?;
    let unreadable = || Failure::Unreadable(failure::Failure::InvalidCiaHeader.into());
    let total = Header::parse(&head).map(|header| header.total()).ok_or_else(unreadable)?;
    let room = Room::free(fs, state, total, RELEASE_ROOM_BYTES).map_err(undo::sd_full).map_err(not_saved)?;
    job.set_total(total);
    let sink = Sink::File(room.whole(fs, &card::part_path(PACKAGE_FILE), total).map_err(not_saved)?);
    let mut prefix = Buffer::default();
    prefix[..HEAD_BYTES].copy_from_slice(&head);
    let mut hashed = Hashed { body, sha: Sha256::new_with_prefix(head), left: total.saturating_sub(HEAD_BYTES as u64) };
    let (result, sink) = pump::upload_prefixed(system, Some(state), job, (prefix, HEAD_BYTES), &mut hashed, sink);
    if job.is_cancelled() {
        return Err(Failure::Unreachable(Fault::cancelled()));
    }
    result.map_err(|error| Failure::of_source(&error))?;
    if hashed.left > 0 {
        return Err(Failure::Unreachable(failure::Failure::ConnectionClosed.into()));
    }
    sink.finish().map_err(not_saved)?;
    Ok(hashed.sha.finalize().to_vec())
}

#[cfg(test)]
mod tests;
