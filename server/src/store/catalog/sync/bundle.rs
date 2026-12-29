//! Single-file atomic signed index bundles and rollback helpers.

use std::io;

use super::super::super::extras::index::{MAX_INDEX_BYTES, RetroIndex, StoreIndex};
use super::super::super::extras::{ExtrasError, parse_sha256_hex};
use super::super::cache_fs::{StoreCacheFs, read_bounded, write_atomic};
use super::SyncError;
use super::transfer::SignedPair;
use crate::platform::Fs;
use crate::signature::{Key, SIGNATURE_BYTES};

const MAX_STORE_BUNDLE_BYTES: usize = SIGNATURE_BYTES + MAX_INDEX_BYTES;
const RETRO_PIN_META_KEY: &str = "retro_index_sha256";

#[optimize(size)]
#[inline(never)]
pub(super) fn write_signed_bundle_if_changed(fs: &dyn Fs, path: &str, pair: &SignedPair) -> Result<bool, SyncError> {
    if pair.sig.len() != SIGNATURE_BYTES || pair.body.len() > MAX_INDEX_BYTES {
        return Err(SyncError::Extras(ExtrasError::BadSignature));
    }
    if let Ok(Some(existing)) = read_signed_bundle(fs, path)
        && existing.sig == pair.sig
        && existing.body == pair.body
    {
        return Ok(false);
    }
    write_signed_bundle(fs, path, pair)?;
    Ok(true)
}

#[optimize(size)]
#[inline(never)]
pub(super) fn write_signed_bundle(fs: &dyn Fs, path: &str, pair: &SignedPair) -> Result<(), SyncError> {
    if pair.sig.len() != SIGNATURE_BYTES || pair.body.len() > MAX_INDEX_BYTES {
        return Err(SyncError::Extras(ExtrasError::BadSignature));
    }
    let mut bundle = Vec::new();
    bundle.try_reserve_exact(SIGNATURE_BYTES + pair.body.len()).map_err(|_| SyncError::TooLarge)?;
    bundle.extend_from_slice(&pair.sig);
    bundle.extend_from_slice(&pair.body);
    write_atomic(fs, path, &bundle)?;
    Ok(())
}

#[optimize(size)]
#[inline(never)]
pub(super) fn read_signed_bundle(fs: &dyn Fs, path: &str) -> Result<Option<SignedPair>, SyncError> {
    let bytes = match read_bounded(fs, path, MAX_STORE_BUNDLE_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(None),
        Err(err) if err.kind() == io::ErrorKind::FileTooLarge => return Ok(None),
        Err(err) => return Err(SyncError::Io(err)),
    };
    if bytes.len() <= SIGNATURE_BYTES {
        return Ok(None);
    }
    let sig = bytes[..SIGNATURE_BYTES].to_vec();
    let body = bytes[SIGNATURE_BYTES..].to_vec();
    Ok(Some(SignedPair { body, sig }))
}

#[optimize(size)]
#[inline(never)]
pub(super) fn parse_store_index_opt(pair: &SignedPair, pubkey: [u8; 32]) -> Option<StoreIndex> {
    StoreIndex::parse_signed(&pair.body, &pair.sig, &Key(pubkey)).ok()
}

#[optimize(size)]
#[inline(never)]
pub(super) fn parse_retro_index_opt(pair: &SignedPair, pubkey: [u8; 32]) -> Option<RetroIndex> {
    RetroIndex::parse_signed(&pair.body, &pair.sig, &Key(pubkey)).ok()
}

#[optimize(size)]
#[inline(never)]
fn cached_signed_at(pair: &SignedPair, pubkey: [u8; 32]) -> Option<u64> {
    parse_store_index_opt(pair, pubkey).map(|index| index.signed_at)
}

#[optimize(size)]
#[inline(never)]
pub(super) fn check_index_rollback(
    cache: &StoreCacheFs,
    fs: &dyn Fs,
    pubkey: [u8; 32],
    new_ts: u64,
    new_body: &[u8],
) -> Result<(), SyncError> {
    let Some(pair) = read_signed_bundle(fs, &cache.index_path())? else {
        return Ok(());
    };
    let Some(previous_ts) = cached_signed_at(&pair, pubkey) else {
        return Ok(());
    };
    if new_ts < previous_ts || (new_ts == previous_ts && new_body != pair.body.as_slice()) {
        return Err(SyncError::Rollback);
    }
    Ok(())
}

#[optimize(size)]
#[inline(never)]
pub(super) fn cached_retro_index_pin(
    cache: &StoreCacheFs,
    fs: &dyn Fs,
    extras_pubkey: [u8; 32],
) -> Result<Option<[u8; 32]>, SyncError> {
    let Some(pair) = read_signed_bundle(fs, &cache.index_path())? else {
        return Ok(None);
    };
    if cached_signed_at(&pair, extras_pubkey).is_none() {
        return Ok(None);
    }
    Ok(parse_retro_index_pin(&pair.body)?)
}

#[optimize(size)]
#[inline(never)]
pub(super) fn parse_retro_index_pin(store_index_body: &[u8]) -> Result<Option<[u8; 32]>, ExtrasError> {
    let text = std::str::from_utf8(store_index_body).map_err(|_| ExtrasError::InvalidUtf8)?;
    for line in text.lines().skip(1) {
        let mut cols = line.split('\t');
        let (Some("meta"), Some(RETRO_PIN_META_KEY), Some(val)) = (cols.next(), cols.next(), cols.next()) else {
            continue;
        };
        let digest = parse_sha256_hex(val).ok_or(ExtrasError::MalformedRow)?;
        return Ok(Some(digest));
    }
    Ok(None)
}
