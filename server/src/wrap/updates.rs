//! Core update planner and cached template hash verifier.

use std::io;

use sha2::{Digest, Sha256};

#[cfg(test)]
use super::install::StopCheck;
use super::install::StopRef;
use super::manifest::{CoreEntry, Manifest};
use crate::card;
use crate::failure::Failure;
use crate::platform::{FileRead, Fs};

/// Chunk size kept on the heap when hashing templates.
pub const CACHE_HASH_CHUNK: usize = 4 * 1024;

/// Metadata for one installed game wrapper on the console.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledWrapper {
    pub title_id: u64,
    pub core: String,
    pub core_ver: u16,
    pub rom_path: String,
    pub short_name: String,
    pub long_name: String,
    pub publisher: String,
    pub icon_rgb8: Option<Vec<u8>>,
}

/// One core template update shared across all matching wrappers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreUpdateBatch {
    pub core: String,
    pub target_ver: u16,
    pub kct_name: String,
    pub kct_sha256: [u8; 32],
    pub packed_bytes: u64,
    pub games: Vec<InstalledWrapper>,
}

/// Deterministic core updates grouped so each template fetches once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoreUpdatePlan {
    pub batches: Vec<CoreUpdateBatch>,
}

#[inline(never)]
#[optimize(size)]
fn push_batch_game(batches: &mut Vec<CoreUpdateBatch>, entry: &CoreEntry, wrapper: &InstalledWrapper) {
    if let Some(batch) = batches.iter_mut().find(|batch| batch.core == entry.key) {
        batch.games.push(wrapper.clone());
        return;
    }
    batches.push(CoreUpdateBatch {
        core: entry.key.clone(),
        target_ver: entry.core_ver,
        kct_name: entry.path.clone(),
        kct_sha256: entry.kct_sha256,
        packed_bytes: entry.packed_bytes,
        games: vec![wrapper.clone()],
    });
}

impl CoreUpdatePlan {
    /// Plans updates for eligible wrappers against a verified manifest.
    #[inline(never)]
    #[optimize(size)]
    pub fn build(installed: &[InstalledWrapper], manifest: &Manifest, is_new_3ds: bool) -> CoreUpdatePlan {
        let mut order: Vec<usize> = (0..installed.len()).collect();
        for i in 1..order.len() {
            let mut at = i;
            while at > 0 {
                let (left, right) = (order[at - 1], order[at]);
                let cmp = installed[left]
                    .title_id
                    .cmp(&installed[right].title_id)
                    .then_with(|| installed[right].core_ver.cmp(&installed[left].core_ver))
                    .then_with(|| left.cmp(&right));
                if !cmp.is_gt() {
                    break;
                }
                order.swap(at - 1, at);
                at -= 1;
            }
        }

        let mut batches: Vec<CoreUpdateBatch> = Vec::new();
        let mut prev_id: Option<u64> = None;
        for idx in order {
            let wrapper = &installed[idx];
            if prev_id == Some(wrapper.title_id) {
                continue;
            }
            prev_id = Some(wrapper.title_id);
            if !super::is_safe_title_id(wrapper.title_id) {
                continue;
            }
            let Some(entry) = manifest.core(&wrapper.core) else {
                continue;
            };
            if entry.core_ver <= wrapper.core_ver || (!entry.o3ds_ok && !is_new_3ds) {
                continue;
            }
            push_batch_game(&mut batches, entry, wrapper);
        }

        for i in 1..batches.len() {
            let mut at = i;
            while at > 0 && batches[at - 1].core > batches[at].core {
                batches.swap(at - 1, at);
                at -= 1;
            }
        }
        CoreUpdatePlan { batches }
    }

    pub fn is_empty(&self) -> bool {
        self.batches.is_empty()
    }

    pub fn game_count(&self) -> usize {
        self.batches.iter().map(|batch| batch.games.len()).sum()
    }

    pub fn total_packed_bytes(&self) -> u64 {
        self.batches.iter().map(|batch| batch.packed_bytes).sum()
    }
}

pub(crate) type HashedSlice = ([u8; 32], Vec<u8>);

/// Streams `len` bytes from `offset` through SHA-256 and optional prefix.
#[inline(never)]
pub(crate) fn hash_file_slice(
    file: &mut dyn FileRead,
    offset: u64,
    len: u64,
    keep_prefix: usize,
    not_found_ok: bool,
    stop: StopRef<'_>,
) -> Result<Option<HashedSlice>, Failure> {
    if stop.is_stopped() {
        return Err(Failure::Cancelled);
    }
    let mut prefix = Vec::with_capacity(keep_prefix);
    let mut buf = vec![0u8; CACHE_HASH_CHUNK];
    let mut sha = Sha256::new();
    let mut done = 0u64;
    while done < len {
        if stop.is_stopped() {
            return Err(Failure::Cancelled);
        }
        let want = usize::try_from(len - done).map_or(buf.len(), |rem| rem.min(buf.len()));
        let count = match file.read_at(offset + done, &mut buf[..want]) {
            Ok(0) => return Ok(None),
            Ok(count) if count > want => return Err(Failure::InvalidData),
            Ok(count) => count,
            Err(err) if not_found_ok && err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(Failure::of_io(&err)),
        };
        sha.update(&buf[..count]);
        if prefix.len() < keep_prefix {
            let take = (keep_prefix - prefix.len()).min(count);
            prefix.extend_from_slice(&buf[..take]);
        }
        done += count as u64;
    }
    if stop.is_stopped() {
        return Err(Failure::Cancelled);
    }
    Ok(Some((sha.finalize().into(), prefix)))
}

/// Verifies exact file length, EOF, and SHA-256.
#[inline(never)]
pub(crate) fn hash_file_exact_prefix(
    file: &mut dyn FileRead,
    expected_bytes: u64,
    expected_sha256: &[u8; 32],
    keep_prefix: usize,
    not_found_ok: bool,
    stop: StopRef<'_>,
) -> Result<Option<Vec<u8>>, Failure> {
    if stop.is_stopped() {
        return Err(Failure::Cancelled);
    }
    if expected_bytes == 0 || file.size() != expected_bytes {
        return Ok(None);
    }
    let mut prefix = Vec::with_capacity(keep_prefix);
    let mut buf = vec![0u8; CACHE_HASH_CHUNK];
    let mut sha = Sha256::new();
    let mut done = 0u64;
    while done < expected_bytes {
        if stop.is_stopped() {
            return Err(Failure::Cancelled);
        }
        let want = usize::try_from(expected_bytes - done).map_or(buf.len(), |rem| rem.min(buf.len()));
        let count = match file.read_at(done, &mut buf[..want]) {
            Ok(0) => return Ok(None),
            Ok(count) if count > want => return Err(Failure::InvalidData),
            Ok(count) => count,
            Err(err) if not_found_ok && err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(Failure::of_io(&err)),
        };
        sha.update(&buf[..count]);
        if prefix.len() < keep_prefix {
            let take = (keep_prefix - prefix.len()).min(count);
            prefix.extend_from_slice(&buf[..take]);
        }
        done += count as u64;
    }
    if stop.is_stopped() {
        return Err(Failure::Cancelled);
    }
    let mut extra = [0u8; 1];
    match file.read_at(expected_bytes, &mut extra) {
        Ok(0) => {}
        Ok(_) => return Ok(None),
        Err(err) if not_found_ok && err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(Failure::of_io(&err)),
    }
    let digest: [u8; 32] = sha.finalize().into();
    Ok((digest == *expected_sha256).then_some(prefix))
}

/// Verifies a cached template file matches exact length and SHA-256.
#[inline(never)]
pub(crate) fn verify_cached_kct_stop(
    fs: &dyn Fs,
    path: &str,
    entry: &CoreEntry,
    stop: StopRef<'_>,
) -> Result<bool, Failure> {
    if stop.is_stopped() {
        return Err(Failure::Cancelled);
    }
    let Some(meta) = card::metadata(fs, path).map_err(|err| Failure::of_io(&err))? else {
        return Ok(false);
    };
    if meta.is_folder || meta.size != entry.packed_bytes || entry.packed_bytes == 0 {
        return Ok(false);
    }
    let mut file = match fs.open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(Failure::of_io(&err)),
    };
    hash_file_exact_prefix(file.as_mut(), entry.packed_bytes, &entry.kct_sha256, 0, true, stop)
        .map(|matched| matched.is_some())
}

/// Verifies a cached template file matches exact length and SHA-256.
#[cfg(test)]
pub fn verify_cached_kct(fs: &dyn Fs, path: &str, entry: &CoreEntry, stop: StopCheck<'_>) -> Result<bool, Failure> {
    verify_cached_kct_stop(fs, path, entry, StopRef::Fn(stop))
}

#[cfg(test)]
mod tests;
