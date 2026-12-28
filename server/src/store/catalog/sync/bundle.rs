//! Single-file atomic signed index bundles and retro stamp verification.

use std::io;

use super::super::super::extras::index::{MAX_INDEX_BYTES, StoreIndex};
use super::super::super::extras::{ExtrasError, parse_canon_u64, parse_sha256_hex, sha256_matches};
use super::super::cache_fs::{StoreCacheFs, read_bounded, write_atomic};
use super::transfer::{SignedPair, fetch_bounded, safe_join_url};
use super::{StoreFetcher, SyncError};
use crate::bytes::u16_le;
use crate::platform::Fs;
use crate::signature::{Key, SIGNATURE_BYTES};

const MAX_STAMP_BYTES: usize = 128;
const SIGNED_PREFIX: &str = "signed\t";
const MAX_STORE_BUNDLE_BYTES: usize = SIGNATURE_BYTES + MAX_INDEX_BYTES;
const MAX_RETRO_BUNDLE_BYTES: usize = SIGNATURE_BYTES + 2 + MAX_STAMP_BYTES + MAX_INDEX_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RetroStamp {
    pub(super) sha256: [u8; 32],
    pub(super) signed_at: u64,
}

pub(super) struct VerifiedRetroStamp {
    pub(super) stamp_bytes: Vec<u8>,
    pub(super) sig: Vec<u8>,
    pub(super) stamp: RetroStamp,
}

pub(super) struct CachedRetroBundle {
    pub(super) stamp: RetroStamp,
    pub(super) body: Vec<u8>,
}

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

#[inline(never)]
pub(super) fn parse_store_index_opt(pair: &SignedPair, pubkey: [u8; 32]) -> Option<StoreIndex> {
    StoreIndex::parse_signed(&pair.body, &pair.sig, &Key(pubkey)).ok()
}

#[inline(never)]
fn cached_signed_at(pair: &SignedPair, pubkey: [u8; 32]) -> Option<u64> {
    parse_store_index_opt(pair, pubkey).map(|index| index.signed_at)
}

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

#[inline(never)]
pub(super) fn parse_retro_stamp(bytes: &[u8]) -> Result<RetroStamp, ExtrasError> {
    if bytes.len() > MAX_STAMP_BYTES {
        return Err(ExtrasError::TooLarge);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| ExtrasError::InvalidUtf8)?;
    let mut lines = text.lines();
    let hash_line = lines.next().ok_or(ExtrasError::BadHeader)?.trim_end_matches('\r');
    let hash_token = hash_line.split_whitespace().next().ok_or(ExtrasError::BadHeader)?;
    let sha256 = parse_sha256_hex(hash_token).ok_or(ExtrasError::BadHeader)?;
    let signed_line = lines.next().ok_or(ExtrasError::BadHeader)?.trim_end_matches('\r');
    let ts_col = signed_line.strip_prefix(SIGNED_PREFIX).ok_or(ExtrasError::BadHeader)?;
    let signed_at = parse_canon_u64(ts_col).ok_or(ExtrasError::MalformedRow)?;
    if signed_at == 0 {
        return Err(ExtrasError::OutOfBounds);
    }
    if lines.next().is_some() {
        return Err(ExtrasError::MalformedRow);
    }
    Ok(RetroStamp { sha256, signed_at })
}

#[inline(never)]
pub(super) fn fetch_verified_retro_stamp(
    base_url: &str,
    pubkey: [u8; 32],
    fetcher: &dyn StoreFetcher,
    stop: &dyn Fn() -> bool,
) -> Result<VerifiedRetroStamp, SyncError> {
    let stamp_url = safe_join_url(base_url, "tables/index.sha256")?;
    let sig_url = safe_join_url(base_url, "tables/index.sha256.sig")?;
    let stamp_bytes = fetch_bounded(fetcher, &stamp_url, MAX_STAMP_BYTES, stop)?;
    let sig = fetch_bounded(fetcher, &sig_url, SIGNATURE_BYTES, stop)?;
    if !Key(pubkey).has_signed(&stamp_bytes, &sig) {
        return Err(SyncError::Extras(ExtrasError::BadSignature));
    }
    let stamp = parse_retro_stamp(&stamp_bytes)?;
    Ok(VerifiedRetroStamp { stamp_bytes, sig, stamp })
}

#[inline(never)]
pub(super) fn write_retro_bundle(
    fs: &dyn Fs,
    path: &str,
    verified: &VerifiedRetroStamp,
    body: &[u8],
) -> Result<(), SyncError> {
    if verified.sig.len() != SIGNATURE_BYTES || verified.stamp_bytes.len() > MAX_STAMP_BYTES {
        return Err(SyncError::Extras(ExtrasError::BadSignature));
    }
    if body.len() > MAX_INDEX_BYTES {
        return Err(SyncError::TooLarge);
    }
    let stamp_len = u16::try_from(verified.stamp_bytes.len()).map_err(|_| SyncError::TooLarge)?;
    let mut bundle = Vec::new();
    bundle
        .try_reserve_exact(SIGNATURE_BYTES + 2 + verified.stamp_bytes.len() + body.len())
        .map_err(|_| SyncError::TooLarge)?;
    bundle.extend_from_slice(&verified.sig);
    bundle.extend_from_slice(&stamp_len.to_le_bytes());
    bundle.extend_from_slice(&verified.stamp_bytes);
    bundle.extend_from_slice(body);
    write_atomic(fs, path, &bundle)?;
    Ok(())
}

#[inline(never)]
pub(super) fn read_verified_retro_bundle(
    fs: &dyn Fs,
    path: &str,
    pubkey: [u8; 32],
) -> Result<Option<CachedRetroBundle>, SyncError> {
    let bytes = match read_bounded(fs, path, MAX_RETRO_BUNDLE_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(None),
        Err(err) if err.kind() == io::ErrorKind::FileTooLarge => return Ok(None),
        Err(err) => return Err(SyncError::Io(err)),
    };
    let Some(stamp_len_u16) = u16_le(&bytes, SIGNATURE_BYTES) else {
        return Ok(None);
    };
    let stamp_len = usize::from(stamp_len_u16);
    if stamp_len == 0 || stamp_len > MAX_STAMP_BYTES {
        return Ok(None);
    }
    let body_start = SIGNATURE_BYTES + 2 + stamp_len;
    if bytes.len() <= body_start {
        return Ok(None);
    }
    let sig = &bytes[..SIGNATURE_BYTES];
    let stamp_bytes = &bytes[SIGNATURE_BYTES + 2..body_start];
    let body = &bytes[body_start..];
    if !Key(pubkey).has_signed(stamp_bytes, sig) {
        return Ok(None);
    }
    let Ok(stamp) = parse_retro_stamp(stamp_bytes) else {
        return Ok(None);
    };
    if !sha256_matches(body, &stamp.sha256) {
        return Ok(None);
    }
    Ok(Some(CachedRetroBundle { stamp, body: body.to_vec() }))
}
