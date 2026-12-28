//! Traversal-proof SD card cache for core manifests and templates.

use std::{fmt, io};

use sha2::{Digest, Sha256};

use super::kct::is_valid_key;
use super::manifest::Manifest;
use crate::card;
use crate::failure::Failure;
use crate::paths;
use crate::platform::Fs;
use crate::signature;

/// Default SD card directory storing core manifests and templates.
pub const DEFAULT_CACHE_ROOT: &str = card::app_path!("/cores");
/// File name of the signed core manifest TSV.
pub const MANIFEST_FILE: &str = "cores.index.tsv";
/// File name of the detached Ed25519 manifest signature.
pub const MANIFEST_SIG_FILE: &str = "cores.index.tsv.sig";
/// Single-file atomic SD bundle `[64 B sig || raw_tsv]`.
pub const MANIFEST_BUNDLE_FILE: &str = "cores.index.signed";
/// Maximum accepted byte length of `cores.index.tsv`.
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;
/// Exact byte length of a detached Ed25519 signature.
pub const MANIFEST_SIG_BYTES: usize = signature::SIGNATURE_BYTES;
/// Maximum accepted byte length of `cores.index.signed`.
pub const MAX_MANIFEST_BUNDLE_BYTES: usize = MANIFEST_SIG_BYTES + MAX_MANIFEST_BYTES;

const MAX_ROOT_BYTES: usize = 128;
const MAX_CORE_KEY_BYTES: usize = 64;
const KCT_SUFFIX: &str = ".kct";
const OLD_PART_SUFFIX: &str = ".part";
const KGB_PART_SUFFIX: &str = concat!(".", lang::app_id!(), "-part");

/// Failure returned by core template cache or sync operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncError {
    InvalidPath,
    InvalidUrl,
    Cancelled,
    NeedsNewConsole,
    CoreMissing,
    BadSignature,
    InvalidManifest,
    Rollback,
    TooLarge,
    HashMismatch,
    KctMismatch,
    HttpStatus(u32),
    Network(Failure),
    Io(Failure),
}

impl SyncError {
    /// Maps this sync error to its table-backed `Failure`.
    pub fn failure(self) -> Failure {
        match self {
            SyncError::InvalidPath => Failure::InvalidPath,
            SyncError::InvalidUrl => Failure::LinkInvalid,
            SyncError::Cancelled => Failure::Cancelled,
            SyncError::NeedsNewConsole => Failure::NeedsNewConsole,
            SyncError::CoreMissing => Failure::CoreMissing,
            SyncError::BadSignature => Failure::PublishedSignatureWrong,
            SyncError::InvalidManifest => Failure::PublishedUnreadable,
            SyncError::Rollback => Failure::ListOlder,
            SyncError::TooLarge => Failure::ReplyTooLarge,
            SyncError::HashMismatch => Failure::HashMismatch,
            SyncError::KctMismatch => Failure::InvalidData,
            SyncError::HttpStatus(404 | 410) => Failure::SiteMissing,
            SyncError::HttpStatus(_) => Failure::SiteAnswered,
            SyncError::Network(fail) | SyncError::Io(fail) => fail,
        }
    }
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.failure().key())
    }
}

impl std::error::Error for SyncError {}

pub(super) fn io_err(err: &io::Error) -> SyncError {
    SyncError::Io(Failure::of_io(err))
}

pub(super) fn io_fail<T>(res: io::Result<T>) -> Result<T, SyncError> {
    res.map_err(|err| io_err(&err))
}

#[inline(never)]
pub(super) fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let mut sha = Box::new(Sha256::new());
    sha.update(bytes);
    sha.finalize().into()
}

fn is_control_or_bidi(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{061C}' | '\u{200E}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}'
        )
}

fn is_valid_root(root: &str) -> bool {
    if !root.starts_with('/') || root.len() <= 1 || root.len() > MAX_ROOT_BYTES || root.ends_with('/') {
        return false;
    }
    if root.chars().any(is_control_or_bidi) {
        return false;
    }
    root[1..].split('/').all(|segment| {
        !segment.is_empty()
            && segment != "."
            && segment != ".."
            && !segment.contains("..")
            && paths::is_valid_name(segment)
    })
}

/// Whether `core_key` is a valid bounded core identifier.
pub fn is_valid_core_key(core_key: &str) -> bool {
    core_key.len() <= MAX_CORE_KEY_BYTES && is_valid_key(core_key)
}

fn ends_with_ci(text: &str, suffix: &str) -> bool {
    let Some(cut) = text.len().checked_sub(suffix.len()) else {
        return false;
    };
    text.get(cut..).is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
}

fn strip_kct_suffix(name: &str) -> Option<&str> {
    if !ends_with_ci(name, KCT_SUFFIX) {
        return None;
    }
    name.get(..name.len() - KCT_SUFFIX.len())
}

fn should_prune_name(name: &str, manifest: &Manifest) -> bool {
    if ends_with_ci(name, OLD_PART_SUFFIX) || ends_with_ci(name, KGB_PART_SUFFIX) {
        return true;
    }
    let Some(stem) = strip_kct_suffix(name) else {
        return false;
    };
    !manifest.cores.iter().any(|entry| entry.key.eq_ignore_ascii_case(stem))
}

#[inline(never)]
fn read_bounded_cached_file(fs: &dyn Fs, path: &str, max_bytes: usize) -> Result<Option<Vec<u8>>, SyncError> {
    if io_fail(card::metadata(fs, path))?.is_some_and(|entry| entry.is_folder) {
        return Err(SyncError::InvalidManifest);
    }
    match card::read_kept(fs, path, max_bytes as u64) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) if err.kind() == io::ErrorKind::FileTooLarge => Err(SyncError::TooLarge),
        Err(err) => Err(io_err(&err)),
    }
}

#[inline(never)]
fn write_whole_clean(fs: &dyn Fs, path: &str, bytes: &[u8]) -> Result<(), SyncError> {
    let result = card::write_whole(fs, path, bytes);
    if result.is_err() {
        card::discard(fs, &card::part_path(path));
    }
    io_fail(result)
}

/// Validated SD cache root with traversal-proof path builders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreCacheFs {
    root: String,
}

impl CoreCacheFs {
    /// Validates and wraps an SD root directory path.
    pub fn new(root: impl Into<String>) -> Result<CoreCacheFs, SyncError> {
        let root = root.into();
        if !is_valid_root(&root) {
            return Err(SyncError::InvalidPath);
        }
        Ok(CoreCacheFs { root })
    }

    /// Returns the default core cache root on SD.
    pub fn default_root() -> CoreCacheFs {
        CoreCacheFs { root: DEFAULT_CACHE_ROOT.to_string() }
    }

    /// The validated SD cache root path.
    pub fn root(&self) -> &str {
        &self.root
    }

    /// Path to `cores.index.signed` bundle inside this cache root.
    pub fn manifest_bundle_path(&self) -> String {
        paths::join(&self.root, MANIFEST_BUNDLE_FILE)
    }

    /// Traversal-proof path to `<core_key>.kct` inside this cache root.
    pub fn kct_path(&self, core_key: &str) -> Result<String, SyncError> {
        if !is_valid_core_key(core_key) {
            return Err(SyncError::InvalidPath);
        }
        Ok(format!("{}/{core_key}{KCT_SUFFIX}", self.root))
    }

    /// Loads, verifies, and hashes the cached manifest bundle.
    #[inline(never)]
    pub(super) fn load_cached_manifest_with_sha(
        &self,
        fs: &dyn Fs,
        pubkey: &[u8; 32],
    ) -> Result<Option<(Manifest, [u8; 32])>, SyncError> {
        let Some(bundle) = read_bounded_cached_file(fs, &self.manifest_bundle_path(), MAX_MANIFEST_BUNDLE_BYTES)?
        else {
            return Ok(None);
        };
        if bundle.len() < MANIFEST_SIG_BYTES {
            return Err(SyncError::BadSignature);
        }
        if bundle.len() == MANIFEST_SIG_BYTES {
            return Err(SyncError::InvalidManifest);
        }
        let (sig, raw_tsv) = bundle.split_at(MANIFEST_SIG_BYTES);
        let key = signature::Key(*pubkey);
        match Manifest::parse_signed(&key, raw_tsv, sig) {
            Ok(manifest) => Ok(Some((manifest, sha256_bytes(raw_tsv)))),
            Err(err) if Failure::carried(&err) == Some(Failure::PublishedSignatureWrong) => {
                Err(SyncError::BadSignature)
            }
            Err(_) => Err(SyncError::InvalidManifest),
        }
    }

    /// Loads and verifies the cached signed manifest if present.
    #[inline(never)]
    pub fn load_cached_manifest(&self, fs: &dyn Fs, pubkey: &[u8; 32]) -> Result<Option<Manifest>, SyncError> {
        Ok(self.load_cached_manifest_with_sha(fs, pubkey)?.map(|(manifest, _)| manifest))
    }

    /// Writes `[sig || raw_tsv]` atomically via one `card::write_whole`.
    #[inline(never)]
    pub fn save_manifest(&self, fs: &dyn Fs, raw_tsv: &[u8], sig_bytes: &[u8]) -> Result<(), SyncError> {
        if raw_tsv.is_empty() {
            return Err(SyncError::InvalidManifest);
        }
        if raw_tsv.len() > MAX_MANIFEST_BYTES {
            return Err(SyncError::TooLarge);
        }
        if sig_bytes.len() != MANIFEST_SIG_BYTES {
            return Err(SyncError::BadSignature);
        }
        let bundle_path = self.manifest_bundle_path();
        if io_fail(card::metadata(fs, &bundle_path))?.is_some_and(|entry| entry.is_folder) {
            return Err(SyncError::Io(Failure::NotAFile));
        }
        let mut bundle = Vec::new();
        bundle.try_reserve_exact(sig_bytes.len() + raw_tsv.len()).map_err(|_| SyncError::Io(Failure::Failed))?;
        bundle.extend_from_slice(sig_bytes);
        bundle.extend_from_slice(raw_tsv);
        io_fail(card::ensure_dirs(fs, &self.root))?;
        write_whole_clean(fs, &bundle_path, &bundle)
    }

    /// Removes unknown `.kct` files and stale `.part` leftovers.
    #[inline(never)]
    pub fn prune_unknown_kcts(&self, fs: &dyn Fs, manifest: &Manifest) -> io::Result<usize> {
        let mut stale = Vec::new();
        let mut seen = 0usize;
        match fs.list(&self.root, &mut |entry| {
            seen += 1;
            if !entry.is_folder && should_prune_name(&entry.name, manifest) {
                stale.push(entry.name);
            }
            seen < card::FOLDER_ENTRIES_MAX
        }) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(err) => return Err(err),
        }
        let mut removed = 0usize;
        for name in stale {
            match fs.remove_file(&paths::join(&self.root, &name)) {
                Ok(()) => removed += 1,
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests;
