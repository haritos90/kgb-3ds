//! Core update planner and cached template hash verifier.

use std::io;

use sha2::{Digest, Sha256};

use super::manifest::{CoreEntry, Manifest};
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
    pub fn build(installed: &[InstalledWrapper], manifest: &Manifest, is_new_3ds: bool) -> CoreUpdatePlan {
        let mut order: Vec<usize> = (0..installed.len()).collect();
        order.sort_unstable_by(|left, right| {
            installed[*left]
                .title_id
                .cmp(&installed[*right].title_id)
                .then_with(|| installed[*right].core_ver.cmp(&installed[*left].core_ver))
                .then_with(|| left.cmp(right))
        });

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

        batches.sort_unstable_by(|left, right| left.core.cmp(&right.core));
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

/// Streams an open file to verify exact length and SHA-256.
#[inline(never)]
pub(crate) fn hash_file_exact(
    file: &mut dyn FileRead,
    expected_bytes: u64,
    expected_sha256: &[u8; 32],
    stop: &dyn Fn() -> bool,
) -> Result<bool, Failure> {
    if stop() {
        return Err(Failure::Cancelled);
    }
    if expected_bytes == 0 || file.size() != expected_bytes {
        return Ok(false);
    }
    let mut buf = vec![0u8; CACHE_HASH_CHUNK];
    let mut sha = Sha256::new();
    let mut offset = 0u64;
    while offset < expected_bytes {
        if stop() {
            return Err(Failure::Cancelled);
        }
        let left = expected_bytes - offset;
        let want = usize::try_from(left).map_or(buf.len(), |rem| rem.min(buf.len()));
        let count = match file.read_at(offset, &mut buf[..want]) {
            Ok(0) => return Ok(false),
            Ok(count) if count > want => return Err(Failure::InvalidData),
            Ok(count) => count,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(err) => return Err(Failure::of_io(&err)),
        };
        sha.update(&buf[..count]);
        offset += count as u64;
    }
    if stop() {
        return Err(Failure::Cancelled);
    }
    let mut extra = [0u8; 1];
    match file.read_at(expected_bytes, &mut extra) {
        Ok(0) => {}
        Ok(_) => return Ok(false),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(Failure::of_io(&err)),
    }
    Ok(sha.finalize().as_slice() == expected_sha256)
}

/// Verifies a cached template file matches exact length and SHA-256.
pub fn verify_cached_kct(fs: &dyn Fs, path: &str, entry: &CoreEntry, stop: &dyn Fn() -> bool) -> Result<bool, Failure> {
    if stop() {
        return Err(Failure::Cancelled);
    }
    let meta = match fs.stat(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(Failure::of_io(&err)),
    };
    if meta.is_folder || meta.size != entry.packed_bytes || entry.packed_bytes == 0 {
        return Ok(false);
    }
    let mut file = match fs.open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(Failure::of_io(&err)),
    };
    hash_file_exact(file.as_mut(), entry.packed_bytes, &entry.kct_sha256, stop)
}

#[cfg(test)]
mod tests;
