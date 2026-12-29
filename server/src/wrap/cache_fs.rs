//! Traversal-proof SD card cache for core manifests and templates.

mod error;
mod lock;

use std::sync::{Arc, MutexGuard};
use std::{fmt, io};

use sha2::{Digest, Sha256};

use super::install::StopCheck;
use super::kct::is_valid_key;
use super::manifest::Manifest;
use crate::card;
use crate::failure::Failure;
use crate::paths;
use crate::platform::Fs;
use crate::signature;
pub use error::SyncError;
pub(super) use error::{io_err, io_fail};
pub(super) use lock::{CoreGuard, PartAttemptGuard};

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
const KGB_ASIDE_SUFFIX: &str = concat!(".", lang::app_id!(), "-old");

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
#[optimize(size)]
pub fn is_valid_core_key(core_key: &str) -> bool {
    core_key.len() <= MAX_CORE_KEY_BYTES && is_valid_key(core_key)
}

/// Traversal-proof path to `<core_key>.kct` in the default cache.
#[optimize(size)]
pub fn default_kct_path(core_key: &str) -> Result<String, SyncError> {
    if !is_valid_core_key(core_key) {
        return Err(SyncError::InvalidPath);
    }
    let mut path = String::with_capacity(DEFAULT_CACHE_ROOT.len() + 1 + core_key.len() + KCT_SUFFIX.len());
    path.push_str(DEFAULT_CACHE_ROOT);
    path.push('/');
    path.push_str(core_key);
    path.push_str(KCT_SUFFIX);
    Ok(path)
}

fn is_plain_entry_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0']) && paths::is_valid_name(name)
}

fn strip_suffix_ci<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let cut = text.len().checked_sub(suffix.len())?;
    text.get(cut..).is_some_and(|tail| tail.eq_ignore_ascii_case(suffix)).then(|| &text[..cut])
}

fn strip_kct_stem(name: &str) -> Option<&str> {
    let stem = strip_suffix_ci(name, KCT_SUFFIX)?;
    (!stem.is_empty() && !stem.starts_with('.')).then_some(stem)
}

enum KctArtifact<'a> {
    Live(&'a str),
    Part(&'a str, Option<u64>),
    Aside(&'a str),
}

fn parse_kct_artifact(name: &str) -> Option<KctArtifact<'_>> {
    if let Some(stem) = strip_kct_stem(name) {
        return Some(KctArtifact::Live(stem));
    }
    if let Some(base) = strip_suffix_ci(name, KGB_PART_SUFFIX) {
        if let Some(stem) = strip_kct_stem(base) {
            return Some(KctArtifact::Part(stem, None));
        }
        let (before, seq_text) = base.rsplit_once('.')?;
        if !seq_text.is_empty() && seq_text.bytes().all(|byte| byte.is_ascii_digit()) {
            let seq = seq_text.parse::<u64>().ok()?;
            return strip_kct_stem(before).map(|stem| KctArtifact::Part(stem, Some(seq)));
        }
        return None;
    }
    if let Some(base) = strip_suffix_ci(name, OLD_PART_SUFFIX) {
        return strip_kct_stem(base).map(|stem| KctArtifact::Part(stem, None));
    }
    let without_dot = name.strip_prefix('.')?;
    let base = strip_suffix_ci(without_dot, KGB_ASIDE_SUFFIX)?;
    strip_kct_stem(base).map(KctArtifact::Aside)
}

#[inline(never)]
#[optimize(size)]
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
#[optimize(size)]
fn is_stale_core_part(name: &str, is_folder: bool, core_key: &str) -> bool {
    !is_folder
        && is_plain_entry_name(name)
        && matches!(
            parse_kct_artifact(name),
            Some(KctArtifact::Part(stem, seq))
                if stem.eq_ignore_ascii_case(core_key) && !seq.is_some_and(lock::is_active_part_seq)
        )
}

#[inline(never)]
#[optimize(size)]
fn write_whole_clean(fs: &dyn Fs, path: &str, bytes: &[u8]) -> Result<(), SyncError> {
    let result = card::write_whole(fs, path, bytes);
    if result.is_err() {
        card::discard(fs, &card::part_path(path));
    }
    io_fail(result)
}

struct PruneTarget {
    name: String,
    core_key: String,
    seq: Option<u64>,
}

/// Validated SD cache root with traversal-proof path builders.
#[derive(Clone)]
pub struct CoreCacheFs {
    root: String,
    gate: Arc<lock::CacheGate>,
}

impl fmt::Debug for CoreCacheFs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CoreCacheFs").field("root", &self.root).finish_non_exhaustive()
    }
}

impl PartialEq for CoreCacheFs {
    fn eq(&self, other: &CoreCacheFs) -> bool {
        self.root == other.root
    }
}

impl Eq for CoreCacheFs {}

impl CoreCacheFs {
    /// Validates and wraps an SD root directory path.
    pub fn new(root: impl Into<String>) -> Result<CoreCacheFs, SyncError> {
        let root = root.into();
        if !is_valid_root(&root) {
            return Err(SyncError::InvalidPath);
        }
        Ok(CoreCacheFs { root, gate: Arc::new(lock::CacheGate::default()) })
    }

    /// Returns the default core cache root on SD.
    #[optimize(size)]
    pub fn default_root() -> CoreCacheFs {
        CoreCacheFs { root: DEFAULT_CACHE_ROOT.to_string(), gate: Arc::new(lock::CacheGate::default()) }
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
    #[optimize(size)]
    pub fn kct_path(&self, core_key: &str) -> Result<String, SyncError> {
        if !is_valid_core_key(core_key) {
            return Err(SyncError::InvalidPath);
        }
        Ok(format!("{}/{core_key}{KCT_SUFFIX}", self.root))
    }

    pub(super) fn lock_manifest(&self) -> MutexGuard<'_, ()> {
        self.gate.lock_manifest()
    }

    pub(super) fn acquire_core(&self, core_key: &str, stop: StopCheck<'_>) -> Result<CoreGuard, SyncError> {
        lock::acquire_core(&self.gate, core_key, stop)
    }

    pub(super) fn start_part_attempt(&self, core_key: &str) -> PartAttemptGuard {
        PartAttemptGuard::new(&self.root, core_key)
    }

    /// Discards dead KCT part leftovers belonging to `core_key`.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn discard_stale_core_parts(&self, fs: &dyn Fs, core_key: &str) {
        let mut stale = Vec::new();
        let mut seen = 0usize;
        let listed = fs.list(&self.root, &mut |entry| {
            seen += 1;
            if is_stale_core_part(&entry.name, entry.is_folder, core_key) {
                stale.push(entry.name);
            }
            seen < card::FOLDER_ENTRIES_MAX
        });
        if listed.is_err() {
            return;
        }
        for name in stale {
            card::discard(fs, &paths::join(&self.root, &name));
        }
    }

    /// Loads and verifies bundle under manifest lock.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn load_cached_manifest_unlocked(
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
    #[optimize(size)]
    pub fn load_cached_manifest(&self, fs: &dyn Fs, pubkey: &[u8; 32]) -> Result<Option<Manifest>, SyncError> {
        let _guard = self.lock_manifest();
        Ok(self.load_cached_manifest_unlocked(fs, pubkey)?.map(|(manifest, _)| manifest))
    }

    /// Writes `[sig || raw_tsv]` atomically under manifest lock.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn save_manifest_unlocked(
        &self,
        fs: &dyn Fs,
        raw_tsv: &[u8],
        sig_bytes: &[u8],
    ) -> Result<(), SyncError> {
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

    /// Writes `[sig || raw_tsv]` atomically via one `card::write_whole`.
    #[inline(never)]
    #[optimize(size)]
    pub fn save_manifest(&self, fs: &dyn Fs, raw_tsv: &[u8], sig_bytes: &[u8]) -> Result<(), SyncError> {
        let _guard = self.lock_manifest();
        self.save_manifest_unlocked(fs, raw_tsv, sig_bytes)
    }

    /// Removes unknown `.kct` files and stale managed KCT leftovers.
    #[inline(never)]
    #[optimize(size)]
    pub fn prune_unknown_kcts(&self, fs: &dyn Fs, manifest: &Manifest) -> io::Result<usize> {
        let mut stale = Vec::new();
        let mut seen = 0usize;
        match fs.list(&self.root, &mut |entry| {
            seen += 1;
            if !entry.is_folder && is_plain_entry_name(&entry.name) {
                let target = match parse_kct_artifact(&entry.name) {
                    Some(KctArtifact::Live(stem))
                        if !manifest.cores.iter().any(|row| row.key.eq_ignore_ascii_case(stem)) =>
                    {
                        Some((stem.to_string(), None))
                    }
                    Some(KctArtifact::Part(stem, seq)) => Some((stem.to_string(), seq)),
                    Some(KctArtifact::Aside(stem)) => Some((stem.to_string(), None)),
                    _ => None,
                };
                if let Some((core_key, seq)) = target {
                    stale.push(PruneTarget { name: entry.name, core_key, seq });
                }
            }
            seen < card::FOLDER_ENTRIES_MAX
        }) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(err) => return Err(err),
        }
        let mut removed = 0usize;
        for item in stale {
            if item.seq.is_some_and(lock::is_active_part_seq) {
                continue;
            }
            let Some(_core_guard) = lock::try_acquire_core(&self.gate, &item.core_key) else {
                continue;
            };
            if item.seq.is_some_and(lock::is_active_part_seq) {
                continue;
            }
            match fs.remove_file(&paths::join(&self.root, &item.name)) {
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
