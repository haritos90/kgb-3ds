//! Verified streaming core manifest and `.kct` template sync.

pub mod jobs;
mod url;
mod web;

use std::io;

use sha2::{Digest, Sha256};

pub use super::cache_fs::{
    CoreCacheFs, DEFAULT_CACHE_ROOT, MANIFEST_BUNDLE_FILE, MANIFEST_FILE, MANIFEST_SIG_BYTES, MANIFEST_SIG_FILE,
    MAX_MANIFEST_BUNDLE_BYTES, MAX_MANIFEST_BYTES, SyncError,
};
use super::cache_fs::{CoreGuard, io_err, io_fail, sha256_bytes};
pub use super::install::StopCheck;
use super::install::StopRef;
use super::kct::Kct;
use super::manifest::{CoreEntry, Manifest};
use super::updates;
use crate::card;
use crate::failure::{Failure, Fault};
use crate::files::FREE_RESERVE_BYTES;
use crate::install::link::shown_host;
use crate::platform::{FileRead, FileWrite, Fs};
use crate::signature;
use crate::state::{State, Transfer};
use crate::undo::{self, Room};
pub use url::{MAX_CORE_URL_BYTES, MAX_REDIRECT_URL_BYTES, is_safe_core_url};
pub use web::{STREAM_CHUNK_BYTES, WebCoreFetcher};

/// Production release base URL serving signed core manifests and templates.
pub const CORES_BASE_URL: &str = "https://github.com/haritos90/kgb-cores/releases/latest/download";

impl SyncError {
    /// Maps this sync error to a Fault with HTTP status.
    #[optimize(size)]
    pub fn fault(self, base_url: Option<&str>) -> Fault {
        match self {
            SyncError::HttpStatus(code) => Fault::answered(base_url.and_then(shown_host).as_deref(), code),
            other => other.failure().into(),
        }
    }
}

/// Streaming HTTPS transport for core manifests and `.kct` templates.
pub trait CoreFetcher {
    /// Downloads a small file into RAM, capped at `max_bytes`.
    fn fetch_small(&self, url: &str, max_bytes: usize, stop: StopRef<'_>) -> Result<Vec<u8>, SyncError>;

    /// Streams a response body into `writer`, capped at `max_bytes`.
    fn stream_to_writer(
        &self,
        url: &str,
        max_bytes: u64,
        writer: &mut dyn io::Write,
        stop: StopRef<'_>,
    ) -> Result<u64, SyncError>;
}

/// Target core selection and hardware flag for template sync.
#[derive(Clone, Copy, Debug)]
pub struct CoreRequest<'a> {
    pub manifest: &'a Manifest,
    pub core_key: &'a str,
    pub is_new_3ds: bool,
}

/// Verified core template manifest and `.kct` cache coordinator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreSync {
    base_url: String,
    pubkey: [u8; 32],
    cache: CoreCacheFs,
}

#[inline(never)]
#[optimize(size)]
fn check_stop(stop: StopRef<'_>) -> Result<(), SyncError> {
    if stop.is_stopped() { Err(SyncError::Cancelled) } else { Ok(()) }
}

/// Streaming writer that enforces cap, stop checks, and SHA-256.
struct HashingPartWriter<'a> {
    file: Box<dyn FileWrite + 'a>,
    sha: Box<Sha256>,
    written: u64,
    max_bytes: u64,
    stop: StopRef<'a>,
}

impl<'a> HashingPartWriter<'a> {
    #[inline(never)]
    #[optimize(size)]
    fn new(file: Box<dyn FileWrite + 'a>, max_bytes: u64, stop: StopRef<'a>) -> HashingPartWriter<'a> {
        HashingPartWriter { file, sha: Box::new(Sha256::new()), written: 0, max_bytes, stop }
    }

    #[inline(never)]
    #[optimize(size)]
    fn finish(self) -> Result<(u64, [u8; 32]), SyncError> {
        let written = self.written;
        let digest: [u8; 32] = self.sha.finalize().into();
        io_fail(self.file.finish().map_err(undo::sd_full))?;
        Ok((written, digest))
    }
}

impl io::Write for HashingPartWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.stop.is_stopped() {
            // Use ErrorKind::Other so write_all never retries Interrupted.
            return Err(Failure::Cancelled.io(io::ErrorKind::Other));
        }
        if buf.is_empty() {
            return Ok(0);
        }
        let next = self.written.checked_add(buf.len() as u64);
        if next.is_none_or(|total| total > self.max_bytes) {
            return Err(Failure::ReplyTooLarge.io(io::ErrorKind::FileTooLarge));
        }
        self.file.write(buf).map_err(undo::sd_full)?;
        self.sha.update(buf);
        self.written += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.stop.is_stopped() { Err(Failure::Cancelled.io(io::ErrorKind::Other)) } else { Ok(()) }
    }
}

#[inline(never)]
#[optimize(size)]
fn cached_manifest_state_unlocked(
    cache: &CoreCacheFs,
    fs: &dyn Fs,
    pubkey: &[u8; 32],
) -> Result<Option<(u64, [u8; 32])>, SyncError> {
    match cache.load_cached_manifest_unlocked(fs, pubkey) {
        Ok(Some((manifest, sha))) => Ok(Some((manifest.signed_at, sha))),
        Ok(None) | Err(SyncError::BadSignature | SyncError::InvalidManifest | SyncError::TooLarge) => Ok(None),
        Err(err) => Err(err),
    }
}

#[inline(never)]
fn fetch_small_checked(
    fetcher: &dyn CoreFetcher,
    url: &str,
    max_bytes: usize,
    stop: StopRef<'_>,
) -> Result<Vec<u8>, SyncError> {
    check_stop(stop)?;
    let bytes = fetcher.fetch_small(url, max_bytes, stop)?;
    if bytes.len() > max_bytes { Err(SyncError::TooLarge) } else { Ok(bytes) }
}

#[inline(never)]
fn fetch_signed_manifest(
    base_url: &str,
    pubkey: &[u8; 32],
    fetcher: &dyn CoreFetcher,
    stop: StopRef<'_>,
) -> Result<(Vec<u8>, Vec<u8>, Manifest), SyncError> {
    check_stop(stop)?;
    let tsv_url = url::join_core_url(base_url, MANIFEST_FILE)?;
    let sig_url = url::join_core_url(base_url, MANIFEST_SIG_FILE)?;
    let raw_tsv = fetch_small_checked(fetcher, &tsv_url, MAX_MANIFEST_BYTES, stop)?;
    let sig_bytes = fetch_small_checked(fetcher, &sig_url, MANIFEST_SIG_BYTES, stop)?;
    if sig_bytes.len() != MANIFEST_SIG_BYTES {
        return Err(SyncError::BadSignature);
    }
    let key = signature::Key(*pubkey);
    let manifest = match Manifest::parse_signed(&key, &raw_tsv, &sig_bytes) {
        Ok(manifest) => manifest,
        Err(err) if Failure::carried(&err) == Some(Failure::PublishedSignatureWrong) => {
            return Err(SyncError::BadSignature);
        }
        Err(_) => return Err(SyncError::InvalidManifest),
    };
    Ok((raw_tsv, sig_bytes, manifest))
}

struct PartEnv<'a> {
    fs: &'a dyn Fs,
    room: &'a Room<'a>,
    fetcher: &'a dyn CoreFetcher,
    stop: StopRef<'a>,
}

#[inline(never)]
#[optimize(size)]
fn stream_to_part(env: &PartEnv<'_>, url: &str, part: &str, expected_bytes: u64) -> Result<[u8; 32], SyncError> {
    check_stop(env.stop)?;
    let file = io_fail(env.room.open(env.fs, part, 0, expected_bytes).map_err(undo::sd_full))?;
    let mut writer = HashingPartWriter::new(file, expected_bytes, env.stop);
    let reported = match env.fetcher.stream_to_writer(url, expected_bytes, &mut writer, env.stop) {
        Ok(reported) => reported,
        Err(err) => {
            drop(writer);
            return Err(if env.stop.is_stopped() { SyncError::Cancelled } else { err });
        }
    };
    let (written, digest) = writer.finish()?;
    check_stop(env.stop)?;
    if written > expected_bytes || reported > expected_bytes {
        return Err(SyncError::TooLarge);
    }
    if written != expected_bytes || reported != written {
        return Err(SyncError::HashMismatch);
    }
    Ok(digest)
}

#[inline(never)]
#[optimize(size)]
fn read_boxed_kct(file: &mut dyn FileRead) -> Result<Box<Kct>, SyncError> {
    match Kct::read_from(file) {
        Ok(kct) => Ok(Box::new(kct)),
        Err(err) => match Failure::of_io(&err) {
            Failure::Cancelled => Err(SyncError::Cancelled),
            Failure::InvalidData | Failure::HashMismatch => Err(SyncError::KctMismatch),
            _ if err.kind() == io::ErrorKind::UnexpectedEof => Err(SyncError::KctMismatch),
            fail => Err(SyncError::Io(fail)),
        },
    }
}

#[optimize(size)]
fn verify_part_code_sha256(kct: &Kct, file: &mut dyn FileRead, stop: StopRef<'_>) -> Result<(), SyncError> {
    check_stop(stop)?;
    if file.size() != kct.total_bytes() {
        return Err(SyncError::KctMismatch);
    }
    let hashed = updates::hash_file_slice(file, kct.code_offset(), u64::from(kct.header.code_blz_size), 0, false, stop);
    match hashed {
        Ok(Some((digest, _))) if digest == kct.header.code_sha256 => Ok(()),
        Ok(_) | Err(Failure::InvalidData) => Err(SyncError::KctMismatch),
        Err(Failure::Cancelled) => Err(SyncError::Cancelled),
        Err(fail) => Err(SyncError::Io(fail)),
    }
}

#[inline(never)]
fn verify_part_kct(
    fs: &dyn Fs,
    part: &str,
    entry: &CoreEntry,
    digest: &[u8; 32],
    is_new_3ds: bool,
    stop: StopRef<'_>,
) -> Result<(), SyncError> {
    check_stop(stop)?;
    let mut file = io_fail(fs.open(part))?;
    let kct = read_boxed_kct(file.as_mut())?;
    if kct.is_new_3ds_only() && !is_new_3ds {
        return Err(SyncError::NeedsNewConsole);
    }
    if entry.verify_kct(&kct, digest).is_err() {
        return Err(SyncError::KctMismatch);
    }
    verify_part_code_sha256(&kct, file.as_mut(), stop)
}

#[inline(never)]
#[optimize(size)]
fn download_and_verify_part(
    env: &PartEnv<'_>,
    url: &str,
    part: &str,
    entry: &CoreEntry,
    is_new_3ds: bool,
) -> Result<(), SyncError> {
    let digest = stream_to_part(env, url, part, entry.packed_bytes)?;
    if digest != entry.kct_sha256 {
        return Err(SyncError::HashMismatch);
    }
    verify_part_kct(env.fs, part, entry, &digest, is_new_3ds, env.stop)
}

impl CoreSync {
    /// Validates `base_url` and creates a core sync coordinator.
    #[optimize(size)]
    pub fn new(base_url: impl Into<String>, pubkey: [u8; 32], cache: CoreCacheFs) -> Result<CoreSync, SyncError> {
        let base_url = url::normalize_base_url(&base_url.into())?;
        Ok(CoreSync { base_url, pubkey, cache })
    }

    /// Validated HTTPS base URL without a trailing slash.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Ed25519 public key verifying `cores.index.tsv`.
    pub fn pubkey(&self) -> &[u8; 32] {
        &self.pubkey
    }

    /// SD card cache root helper.
    pub fn cache(&self) -> &CoreCacheFs {
        &self.cache
    }

    /// Downloads, verifies, rollback-checks, and atomically caches the manifest.
    #[cfg(test)]
    pub fn refresh_manifest(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn CoreFetcher,
        stop: StopCheck<'_>,
    ) -> Result<Manifest, SyncError> {
        self.refresh_manifest_stop(fs, fetcher, StopRef::Fn(stop))
    }

    /// Refreshes the manifest, stopping on job cancellation or shutdown.
    pub fn refresh_manifest_for_job(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn CoreFetcher,
        transfer: &Transfer,
        state: &State,
    ) -> Result<Manifest, SyncError> {
        self.refresh_manifest_stop(fs, fetcher, StopRef::Pair(transfer.cancel_flag(), state.closing_flag()))
    }

    #[inline(never)]
    #[optimize(size)]
    pub(super) fn refresh_manifest_stop(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn CoreFetcher,
        stop: StopRef<'_>,
    ) -> Result<Manifest, SyncError> {
        check_stop(stop)?;
        let (raw_tsv, sig_bytes, manifest) = fetch_signed_manifest(&self.base_url, &self.pubkey, fetcher, stop)?;
        let new_sha = sha256_bytes(&raw_tsv);
        let _manifest_guard = self.cache.lock_manifest();
        let prev = cached_manifest_state_unlocked(&self.cache, fs, &self.pubkey)?;
        if let Some((prev_signed, prev_sha)) = prev {
            if manifest.signed_at < prev_signed {
                return Err(SyncError::Rollback);
            }
            if manifest.signed_at == prev_signed {
                return if new_sha == prev_sha { Ok(manifest) } else { Err(SyncError::Rollback) };
            }
        }
        check_stop(stop)?;
        self.cache.save_manifest_unlocked(fs, &raw_tsv, &sig_bytes)?;
        Ok(manifest)
    }

    /// Resolves a verified manifest for `core_key` with offline fallback.
    #[cfg(test)]
    #[inline(never)]
    #[optimize(size)]
    pub fn resolve_manifest_for_core(
        &self,
        fs: &dyn Fs,
        fetcher: &dyn CoreFetcher,
        core_key: &str,
        allow_network: bool,
        stop: StopCheck<'_>,
    ) -> Result<Manifest, SyncError> {
        let stop = StopRef::Fn(stop);
        check_stop(stop)?;
        let kct_path = self.cache.kct_path(core_key)?;
        let cached = match self.cache.load_cached_manifest(fs, &self.pubkey) {
            Ok(manifest) => manifest,
            Err(SyncError::BadSignature | SyncError::InvalidManifest | SyncError::TooLarge) => None,
            Err(err) => return Err(err),
        };
        let has_verified_kct = match cached.as_ref().and_then(|manifest| manifest.core(core_key)) {
            Some(entry) => match updates::verify_cached_kct_stop(fs, &kct_path, entry, stop) {
                Ok(ok) => ok,
                Err(Failure::Cancelled) => return Err(SyncError::Cancelled),
                Err(fail) => return Err(SyncError::Io(fail)),
            },
            None => false,
        };
        if has_verified_kct && let Some(manifest) = cached {
            return Ok(manifest);
        }
        if !allow_network {
            return Err(SyncError::Network(Failure::NoWifi));
        }
        match self.refresh_manifest_stop(fs, fetcher, stop) {
            Ok(manifest) => Ok(manifest),
            Err(err @ (SyncError::Cancelled | SyncError::BadSignature | SyncError::Rollback)) => Err(err),
            Err(err) => match cached {
                Some(manifest) if manifest.core(core_key).is_some() => Ok(manifest),
                _ => Err(err),
            },
        }
    }

    /// Ensures a verified `.kct` template sits on SD cache.
    #[cfg(test)]
    #[inline(never)]
    #[optimize(size)]
    pub fn ensure_core_kct(
        &self,
        fs: &dyn Fs,
        state: &State,
        fetcher: &dyn CoreFetcher,
        request: &CoreRequest<'_>,
        stop: StopCheck<'_>,
    ) -> Result<String, SyncError> {
        self.ensure_core_kct_guarded(fs, state, fetcher, request, StopRef::Fn(stop)).map(|(path, _)| path)
    }

    #[expect(clippy::too_many_arguments, reason = "downloads and verifies one guarded core template")]
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn download_core_kct_locked(
        &self,
        fs: &dyn Fs,
        state: &State,
        fetcher: &dyn CoreFetcher,
        core_key: &str,
        entry: &CoreEntry,
        kct_path: &str,
        is_new_3ds: bool,
        stop: StopRef<'_>,
    ) -> Result<(), SyncError> {
        let download_url = url::join_core_url(&self.base_url, &entry.path)?;
        self.cache.discard_stale_core_parts(fs, core_key);
        let room = io_fail(Room::plan(fs, state, entry.packed_bytes, FREE_RESERVE_BYTES).map_err(undo::sd_full))?;
        io_fail(card::ensure_dirs(fs, self.cache.root()))?;
        let attempt = self.cache.start_part_attempt(core_key);
        let part = attempt.path();
        card::discard(fs, part);
        let env = PartEnv { fs, room: &room, fetcher, stop };
        if let Err(err) = download_and_verify_part(&env, &download_url, part, entry, is_new_3ds) {
            card::discard(fs, part);
            return Err(err);
        }
        if stop.is_stopped() {
            card::discard(fs, part);
            return Err(SyncError::Cancelled);
        }
        if let Err(err) = card::replace_with(fs, part, kct_path) {
            card::discard(fs, part);
            return Err(io_err(&err));
        }
        card::discard(fs, &card::aside_path(kct_path));
        Ok(())
    }

    /// Ensures a verified `.kct` template and holds its per-core guard.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn ensure_core_kct_guarded(
        &self,
        fs: &dyn Fs,
        state: &State,
        fetcher: &dyn CoreFetcher,
        request: &CoreRequest<'_>,
        stop: StopRef<'_>,
    ) -> Result<(String, CoreGuard), SyncError> {
        check_stop(stop)?;
        let kct_path = self.cache.kct_path(request.core_key)?;
        let entry = request.manifest.core(request.core_key).ok_or(SyncError::CoreMissing)?;
        if !entry.o3ds_ok && !request.is_new_3ds {
            return Err(SyncError::NeedsNewConsole);
        }
        let core_guard = self.cache.acquire_core(request.core_key, stop)?;
        if io_fail(card::metadata(fs, &kct_path))?.is_some_and(|meta| meta.is_folder) {
            return Err(SyncError::Io(Failure::NotAFile));
        }
        match updates::verify_cached_kct_stop(fs, &kct_path, entry, stop) {
            Ok(true) => return Ok((kct_path, core_guard)),
            Ok(false) => {}
            Err(Failure::Cancelled) => return Err(SyncError::Cancelled),
            Err(fail) => return Err(SyncError::Io(fail)),
        }
        self.download_core_kct_locked(
            fs,
            state,
            fetcher,
            request.core_key,
            entry,
            &kct_path,
            request.is_new_3ds,
            stop,
        )?;
        Ok((kct_path, core_guard))
    }
}

#[cfg(test)]
mod tests;
