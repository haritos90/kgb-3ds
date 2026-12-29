//! Pre-AM certificate chain, code hash, and batch KCT verification.

use std::io;

use sha2::{Digest, Sha256};

use super::{StopCheck, WrapHooks, ensure, io_fail};
use crate::bytes::{c_str, u32_be};
use crate::cci::certs::CHAIN_BYTES;
use crate::cia::sig_size;
use crate::failure::Failure;
use crate::platform::{FileRead, Fs};
use crate::wrap::kct::{EXHEADER_BYTES, HEADER_BYTES, Kct, META_MAX_BYTES, META_MIN_BYTES};
use crate::wrap::manifest::CoreEntry;
use crate::wrap::updates::{CACHE_HASH_CHUNK, CoreUpdateBatch};

const SIG_RSA4096_SHA256: u32 = 0x0001_0003;
const SIG_RSA2048_SHA256: u32 = 0x0001_0004;
const CERT_BODY_RSA2048: usize = 0x1C0;
const CERT_KEY_TYPE_RSA2048: u32 = 1;
const CERT_SIG_PAD: usize = 0x40;
const CERT_NAME_BYTES: usize = 0x40;
const CERT_KEY_TYPE_AT: usize = 0x40;
const CERT_SUBJECT_AT: usize = 0x44;
const CERT_MODULUS_AT: usize = 0x88;
const CERT_MODULUS_BYTES: usize = 0x100;
const CERT_EXPONENT_AT: usize = 0x188;
const MIN_KCT_BYTES: u64 = (HEADER_BYTES + META_MIN_BYTES + EXHEADER_BYTES) as u64;
const MAX_PREFIX_BYTES: usize = HEADER_BYTES + META_MAX_BYTES + EXHEADER_BYTES;

struct ExpectedCert {
    offset: usize,
    sig_type: u32,
    sig_block: usize,
    issuer: &'static [u8],
    subject: &'static [u8],
}

const EXPECTED_CERTS: [ExpectedCert; 3] = [
    ExpectedCert {
        offset: 0x000,
        sig_type: SIG_RSA4096_SHA256,
        sig_block: 0x240,
        issuer: b"Root-CA00000003".split_at(4).0,
        subject: b"CA00000003",
    },
    ExpectedCert {
        offset: 0x400,
        sig_type: SIG_RSA2048_SHA256,
        sig_block: 0x140,
        issuer: b"Root-CA00000003",
        subject: b"XS0000000c",
    },
    ExpectedCert {
        offset: 0x700,
        sig_type: SIG_RSA2048_SHA256,
        sig_block: 0x140,
        issuer: b"Root-CA00000003",
        subject: b"CP0000000b",
    },
];

/// Validates the 3-cert 0xA00-byte CIA chain structure and keys.
#[inline(never)]
#[optimize(size)]
pub(super) fn validate_cert_chain(chain: &[u8]) -> Result<(), Failure> {
    ensure(chain.len() == CHAIN_BYTES, Failure::CertificatesMissing)?;
    for spec in &EXPECTED_CERTS {
        let total = spec.sig_block + CERT_BODY_RSA2048;
        let cert = chain.get(spec.offset..spec.offset + total).ok_or(Failure::CertificatesMissing)?;
        let valid_sig = u32_be(cert, 0) == Some(spec.sig_type) && sig_size(cert) == Some(spec.sig_block);
        let sig_bytes = &cert[4..spec.sig_block - CERT_SIG_PAD];
        ensure(valid_sig && sig_bytes.iter().any(|byte| *byte != 0), Failure::CertificatesMissing)?;
        let body = &cert[spec.sig_block..];
        let same_issuer = c_str(&body[..CERT_NAME_BYTES]) == spec.issuer;
        let same_key_type = u32_be(body, CERT_KEY_TYPE_AT) == Some(CERT_KEY_TYPE_RSA2048);
        let same_subject = c_str(&body[CERT_SUBJECT_AT..CERT_SUBJECT_AT + CERT_NAME_BYTES]) == spec.subject;
        let modulus = &body[CERT_MODULUS_AT..CERT_MODULUS_AT + CERT_MODULUS_BYTES];
        let valid_mod = modulus.iter().any(|byte| *byte != 0) && (modulus[CERT_MODULUS_BYTES - 1] & 1 == 1);
        let valid_exp = u32_be(body, CERT_EXPONENT_AT).is_some_and(|exp| exp >= 3 && (exp & 1 == 1));
        ensure(same_issuer && same_key_type && same_subject && valid_mod && valid_exp, Failure::CertificatesMissing)?;
    }
    Ok(())
}

/// Verifies file length and `.code` SHA-256 before opening AM.
#[inline(never)]
#[optimize(size)]
pub(super) fn verify_code_stoppable<H: WrapHooks>(
    kct: &Kct,
    file: &mut dyn FileRead,
    hooks: &H,
) -> Result<(), Failure> {
    ensure(!hooks.is_stopped(), Failure::Cancelled)?;
    ensure(file.size() == kct.total_bytes(), Failure::InvalidData)?;
    let mut buf = vec![0u8; CACHE_HASH_CHUNK];
    let mut sha = Sha256::new();
    let mut offset = kct.code_offset();
    let mut remaining = u64::from(kct.header.code_blz_size);
    while remaining > 0 {
        ensure(!hooks.is_stopped(), Failure::Cancelled)?;
        let want = usize::try_from(remaining).map_or(buf.len(), |left| left.min(buf.len()));
        let count = match io_fail(file.read_at(offset, &mut buf[..want]))? {
            0 => return Err(Failure::InvalidData),
            count if count > want => return Err(Failure::InvalidData),
            count => count,
        };
        sha.update(&buf[..count]);
        offset += count as u64;
        remaining -= count as u64;
    }
    ensure(!hooks.is_stopped(), Failure::Cancelled)?;
    ensure(sha.finalize().as_slice() == kct.header.code_sha256, Failure::HashMismatch)
}

struct PrefixFile {
    prefix: Vec<u8>,
    total: u64,
}

impl FileRead for PrefixFile {
    fn size(&self) -> u64 {
        self.total
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        let rest = self.prefix.get(start..).unwrap_or_default();
        let take = rest.len().min(buffer.len());
        buffer[..take].copy_from_slice(&rest[..take]);
        Ok(take)
    }
}

/// Hashes the open template once and captures its verified prefix.
#[inline(never)]
#[optimize(size)]
fn hash_and_capture_prefix<H: WrapHooks>(
    file: &mut dyn FileRead,
    expected_bytes: u64,
    expected_sha256: &[u8; 32],
    hooks: &H,
) -> Result<Vec<u8>, Failure> {
    ensure(!hooks.is_stopped(), Failure::Cancelled)?;
    ensure(expected_bytes >= MIN_KCT_BYTES && file.size() == expected_bytes, Failure::HashMismatch)?;
    let keep = usize::try_from(expected_bytes).map_or(MAX_PREFIX_BYTES, |len| len.min(MAX_PREFIX_BYTES));
    let mut prefix = Vec::with_capacity(keep);
    let mut buf = vec![0u8; CACHE_HASH_CHUNK];
    let mut sha = Sha256::new();
    let mut offset = 0u64;
    while offset < expected_bytes {
        ensure(!hooks.is_stopped(), Failure::Cancelled)?;
        let want = usize::try_from(expected_bytes - offset).map_or(buf.len(), |left| left.min(buf.len()));
        let count = match io_fail(file.read_at(offset, &mut buf[..want]))? {
            0 => return Err(Failure::HashMismatch),
            count if count > want => return Err(Failure::InvalidData),
            count => count,
        };
        sha.update(&buf[..count]);
        if prefix.len() < keep {
            let take = (keep - prefix.len()).min(count);
            prefix.extend_from_slice(&buf[..take]);
        }
        offset += count as u64;
    }
    ensure(!hooks.is_stopped(), Failure::Cancelled)?;
    let mut extra = [0u8; 1];
    ensure(io_fail(file.read_at(expected_bytes, &mut extra))? == 0, Failure::HashMismatch)?;
    ensure(sha.finalize().as_slice() == expected_sha256, Failure::HashMismatch)?;
    Ok(prefix)
}

#[inline(never)]
#[optimize(size)]
fn parse_prefix_kct(prefix: Vec<u8>, total: u64) -> Result<Box<Kct>, Failure> {
    let mut reader = PrefixFile { prefix, total };
    Kct::read_from(&mut reader).map(Box::new).map_err(|err| Failure::of_io(&err))
}

/// Opens and verifies one template against its manifest entry.
#[inline(never)]
#[optimize(size)]
pub(crate) fn open_manifest_kct<H: WrapHooks>(
    fs: &dyn Fs,
    kct_path: &str,
    entry: &CoreEntry,
    is_new_3ds: bool,
    hooks: &H,
) -> Result<(Box<Kct>, Box<dyn FileRead>), Failure> {
    ensure(!hooks.is_stopped(), Failure::Cancelled)?;
    ensure(!io_fail(fs.stat(kct_path))?.is_folder, Failure::NotAFile)?;
    let mut file = io_fail(fs.open(kct_path))?;
    let prefix = hash_and_capture_prefix(file.as_mut(), entry.packed_bytes, &entry.kct_sha256, hooks)?;
    let kct = parse_prefix_kct(prefix, entry.packed_bytes)?;
    ensure(kct.meta.core == entry.key && kct.header.core_ver == entry.core_ver, Failure::InvalidData)?;
    ensure(!kct.is_new_3ds_only() || is_new_3ds, Failure::NeedsNewConsole)?;
    Ok((kct, file))
}

/// Opens one template, verifies its SHA-256 first, then parses Kct.
#[inline(never)]
#[optimize(size)]
pub(super) fn open_batch_kct(
    fs: &dyn Fs,
    kct_path: &str,
    batch: &CoreUpdateBatch,
    cert_chain: &[u8],
    is_new_3ds: bool,
    stop: StopCheck<'_>,
) -> Result<(Box<Kct>, Box<dyn FileRead>), Failure> {
    let hooks = super::DynHooks { stop, progress: None };
    ensure(!hooks.is_stopped(), Failure::Cancelled)?;
    validate_cert_chain(cert_chain)?;
    ensure(!io_fail(fs.stat(kct_path))?.is_folder, Failure::NotAFile)?;
    let mut file = io_fail(fs.open(kct_path))?;
    let prefix = hash_and_capture_prefix(file.as_mut(), batch.packed_bytes, &batch.kct_sha256, &hooks)?;
    let kct = parse_prefix_kct(prefix, batch.packed_bytes)?;
    ensure(kct.meta.core == batch.core && kct.header.core_ver == batch.target_ver, Failure::InvalidData)?;
    ensure(!kct.is_new_3ds_only() || is_new_3ds, Failure::NeedsNewConsole)?;
    Ok((kct, file))
}
