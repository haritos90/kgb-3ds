//! Pre-AM certificate chain, code hash, and batch KCT verification.

use std::io;

use super::{WrapHooks, ensure, io_fail};
use crate::bytes::{c_str, u32_be};
use crate::cci::certs::CHAIN_BYTES;
use crate::cia::sig_size;
use crate::failure::Failure;
use crate::platform::{FileRead, Fs};
use crate::wrap::kct::{EXHEADER_BYTES, HEADER_BYTES, Kct, META_MAX_BYTES, META_MIN_BYTES};
use crate::wrap::manifest::CoreEntry;
use crate::wrap::updates::{CoreUpdateBatch, hash_file_exact_prefix, hash_file_slice};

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
#[optimize(size)]
pub(super) fn verify_code_stoppable<H: WrapHooks>(
    kct: &Kct,
    file: &mut dyn FileRead,
    hooks: &H,
) -> Result<(), Failure> {
    let stop = hooks.stop_ref();
    ensure(!stop.is_stopped(), Failure::Cancelled)?;
    ensure(file.size() == kct.total_bytes(), Failure::InvalidData)?;
    let (digest, _) = hash_file_slice(file, kct.code_offset(), u64::from(kct.header.code_blz_size), 0, false, stop)?
        .ok_or(Failure::InvalidData)?;
    ensure(digest == kct.header.code_sha256, Failure::HashMismatch)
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
#[optimize(size)]
fn hash_and_capture_prefix<H: WrapHooks>(
    file: &mut dyn FileRead,
    expected_bytes: u64,
    expected_sha256: &[u8; 32],
    hooks: &H,
) -> Result<Vec<u8>, Failure> {
    let stop = hooks.stop_ref();
    ensure(!stop.is_stopped(), Failure::Cancelled)?;
    ensure(expected_bytes >= MIN_KCT_BYTES, Failure::HashMismatch)?;
    let keep = usize::try_from(expected_bytes).map_or(MAX_PREFIX_BYTES, |len| len.min(MAX_PREFIX_BYTES));
    hash_file_exact_prefix(file, expected_bytes, expected_sha256, keep, false, stop)?.ok_or(Failure::HashMismatch)
}

#[inline(never)]
#[optimize(size)]
fn parse_prefix_kct(prefix: Vec<u8>, total: u64) -> Result<Box<Kct>, Failure> {
    let mut reader = PrefixFile { prefix, total };
    Kct::read_from(&mut reader).map(Box::new).map_err(|err| Failure::of_io(&err))
}

struct ExpectedKct<'a> {
    core: &'a str,
    core_ver: u16,
    packed_bytes: u64,
    kct_sha256: &'a [u8; 32],
}

#[inline(never)]
#[optimize(size)]
fn open_expected_kct<H: WrapHooks>(
    fs: &dyn Fs,
    kct_path: &str,
    expected: &ExpectedKct<'_>,
    is_new_3ds: bool,
    hooks: &H,
) -> Result<(Box<Kct>, Box<dyn FileRead>), Failure> {
    ensure(!hooks.is_stopped(), Failure::Cancelled)?;
    ensure(!io_fail(fs.stat(kct_path))?.is_folder, Failure::NotAFile)?;
    let mut file = io_fail(fs.open(kct_path))?;
    let prefix = hash_and_capture_prefix(file.as_mut(), expected.packed_bytes, expected.kct_sha256, hooks)?;
    let kct = parse_prefix_kct(prefix, expected.packed_bytes)?;
    ensure(kct.meta.core == expected.core && kct.header.core_ver == expected.core_ver, Failure::InvalidData)?;
    ensure(!kct.is_new_3ds_only() || is_new_3ds, Failure::NeedsNewConsole)?;
    Ok((kct, file))
}

/// Opens and verifies one template against its manifest entry.
#[optimize(size)]
pub(crate) fn open_manifest_kct<H: WrapHooks>(
    fs: &dyn Fs,
    kct_path: &str,
    entry: &CoreEntry,
    is_new_3ds: bool,
    hooks: &H,
) -> Result<(Box<Kct>, Box<dyn FileRead>), Failure> {
    let expected = ExpectedKct {
        core: &entry.key,
        core_ver: entry.core_ver,
        packed_bytes: entry.packed_bytes,
        kct_sha256: &entry.kct_sha256,
    };
    let (kct, file) = open_expected_kct(fs, kct_path, &expected, is_new_3ds, hooks)?;
    entry.verify_kct(&kct, &entry.kct_sha256).map_err(|err| Failure::of_io(&err))?;
    Ok((kct, file))
}

/// Opens one template, verifies its SHA-256 first, then parses Kct.
#[optimize(size)]
pub(super) fn open_batch_kct<H: WrapHooks>(
    fs: &dyn Fs,
    kct_path: &str,
    batch: &CoreUpdateBatch,
    cert_chain: &[u8],
    is_new_3ds: bool,
    hooks: &H,
) -> Result<(Box<Kct>, Box<dyn FileRead>), Failure> {
    ensure(!hooks.is_stopped(), Failure::Cancelled)?;
    validate_cert_chain(cert_chain)?;
    let expected = ExpectedKct {
        core: &batch.core,
        core_ver: batch.target_ver,
        packed_bytes: batch.packed_bytes,
        kct_sha256: &batch.kct_sha256,
    };
    open_expected_kct(fs, kct_path, &expected, is_new_3ds, hooks)
}
