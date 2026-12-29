//! Binary header and section block builders for CIA assembly.

use std::io;

use sha2::{Digest, Sha256};

use super::Spec;
use crate::bytes::u64_le;
use crate::cci::certs::CHAIN_BYTES;
use crate::cia::{
    CHUNK_BYTES, CHUNK_INDEX_AT, CHUNK_SIZE_AT, CONTENT_INDEX_AT, Header, INFO_RECORD_BYTES, INFO_RECORDS,
    TMD_COUNT_AT, TMD_HEADER_BYTES, TMD_VERSION_AT, align64,
};
use crate::failure::Failure;
use crate::wrap::kct::{EXHEADER_BYTES, Kct};
use crate::wrap::romfs::RomFsImage;
use crate::wrap::smdh;

pub(super) const MEDIA_UNIT: usize = 0x200;
const MEDIA_UNIT_U64: u64 = MEDIA_UNIT as u64;
const ROMFS_ALIGN_U64: u64 = 0x1000;
const CIA_HEADER_BYTES: usize = 0x2020;
const TICKET_BYTES: usize = 0x350;
const TMD_BYTES: usize = 0xB34;
pub(super) const META_HEADER_BYTES: usize = 0x400;
const META_BYTES: usize = META_HEADER_BYTES + smdh::SIZE;
const SIG_RSA2048_SHA256: u32 = 0x0001_0004;
const SIG_RSA4096_SHA256: u32 = 0x0001_0003;
const UNSIGNED_BYTE: u8 = 0xFF;
const SIGNED_AT: usize = 0x140;
const FORMAT_VERSION: u8 = 1;
const TITLE_TYPE_CTR: u32 = 0x40;
const TICKET_ISSUER: &[u8] = b"Root-CA00000003-XS0000000c";
const TMD_ISSUER: &[u8] = b"Root-CA00000003-CP0000000b";
const TICKET_DOMAIN: &[u8] = b"kgb-wrap-tik";
const TICKET_INDEX: [u32; 10] = [0x0001_0014, 0xAC, 0x14, 0x0001_0014, 0, 0x28, 1, 0x84, 0x84, 0x0003_0000];
const EXHDR_HASHED_BYTES: usize = 0x400;
const EXEFS_OFFSET_U64: u64 = (MEDIA_UNIT + EXHEADER_BYTES) as u64;

/// Checked NCCH layout offsets, media units, and sizes.
pub(super) struct Layout {
    pub exefs_units: u32,
    pub romfs_offset_units: u32,
    pub romfs_units: u32,
    pub ncch_units: u32,
    pub ncch_bytes: u64,
    pub exefs_romfs_pad: usize,
}

#[inline(never)]
#[optimize(size)]
fn invalid() -> io::Error {
    Failure::InvalidData.invalid()
}

pub(super) fn put(buf: &mut [u8], at: usize, src: &[u8]) {
    buf[at..at + src.len()].copy_from_slice(src);
}

pub(super) fn pad_len(size: usize, align: usize) -> usize {
    (align - (size % align)) % align
}

#[optimize(size)]
fn ncch_layout_opt(code_len: u64, banner_len: u64, romfs_len: u64, logo_len: u64) -> Option<Layout> {
    let mut exefs_body = code_len
        .checked_next_multiple_of(MEDIA_UNIT_U64)?
        .checked_add(banner_len.checked_next_multiple_of(MEDIA_UNIT_U64)?)?;
    exefs_body = exefs_body.checked_add((smdh::SIZE as u64).checked_next_multiple_of(MEDIA_UNIT_U64)?)?;
    if logo_len > 0 {
        exefs_body = exefs_body.checked_add(logo_len.checked_next_multiple_of(MEDIA_UNIT_U64)?)?;
    }
    // Every ExeFS section offset must fit in 32 bits.
    if exefs_body > u64::from(u32::MAX) {
        return None;
    }
    let exefs_bytes = MEDIA_UNIT_U64.checked_add(exefs_body)?;
    let exefs_end = EXEFS_OFFSET_U64.checked_add(exefs_bytes)?;
    let romfs_offset = exefs_end.checked_next_multiple_of(ROMFS_ALIGN_U64)?;
    let ncch_bytes = romfs_offset.checked_add(romfs_len)?.checked_next_multiple_of(MEDIA_UNIT_U64)?;
    let exefs_units = u32::try_from(exefs_bytes / MEDIA_UNIT_U64).ok()?;
    let romfs_offset_units = u32::try_from(romfs_offset / MEDIA_UNIT_U64).ok()?;
    let romfs_units = u32::try_from(romfs_len / MEDIA_UNIT_U64).ok()?;
    let ncch_units = u32::try_from(ncch_bytes / MEDIA_UNIT_U64).ok()?;
    let exefs_romfs_pad = usize::try_from(romfs_offset - exefs_end).ok()?;
    Some(Layout { exefs_units, romfs_offset_units, romfs_units, ncch_units, ncch_bytes, exefs_romfs_pad })
}

#[optimize(size)]
pub(super) fn ncch_layout(code_len: u64, banner_len: u64, romfs_len: u64, logo_len: u64) -> io::Result<Layout> {
    ncch_layout_opt(code_len, banner_len, romfs_len, logo_len).ok_or_else(invalid)
}

pub(super) fn cia_header(ncch_bytes: u64) -> Header {
    Header {
        header: CIA_HEADER_BYTES as u32,
        cert: CHAIN_BYTES as u32,
        ticket: TICKET_BYTES as u32,
        tmd: TMD_BYTES as u32,
        meta: META_BYTES as u32,
        content: ncch_bytes,
    }
}

fn make_cert(sig_type: u32, sig_block: usize, issuer: &[u8], subject: &[u8]) -> Vec<u8> {
    let mut cert = vec![0u8; sig_block + 0x1C0];
    put(&mut cert, 0, &sig_type.to_be_bytes());
    let sig_len = sig_block - 0x40;
    cert[4..4 + sig_len].fill(UNSIGNED_BYTE);
    let body = &mut cert[sig_block..];
    put(body, 0x00, issuer);
    put(body, 0x40, &1u32.to_be_bytes());
    put(body, 0x44, subject);
    // Non-zero odd RSA-2048 modulus and standard 65537 exponent.
    body[0x88] = 0x80;
    body[0x187] = 0x01;
    put(body, 0x188, &0x0001_0001u32.to_be_bytes());
    cert
}

/// Minimal 0xA00-byte unsigned CFW certificate chain for host use.
pub fn unsigned_cert_chain() -> Vec<u8> {
    let mut chain = Vec::with_capacity(CHAIN_BYTES);
    chain.extend_from_slice(&make_cert(SIG_RSA4096_SHA256, 0x240, &TICKET_ISSUER[..4], &TICKET_ISSUER[5..15]));
    chain.extend_from_slice(&make_cert(SIG_RSA2048_SHA256, 0x140, &TICKET_ISSUER[..15], &TICKET_ISSUER[16..]));
    chain.extend_from_slice(&make_cert(SIG_RSA2048_SHA256, 0x140, &TMD_ISSUER[..15], &TMD_ISSUER[16..]));
    chain
}

#[inline(never)]
#[optimize(size)]
pub(super) fn build_exefs_header(
    kct: &Kct,
    banner_bytes: &[u8],
    icon_bytes: &[u8],
    logo: Option<&[u8]>,
) -> io::Result<Box<[u8; MEDIA_UNIT]>> {
    let mut header = vec![0u8; MEDIA_UNIT];
    let mut entries: Vec<(&[u8], u64, [u8; 32])> = vec![
        (b".code", u64::from(kct.header.code_blz_size), kct.header.code_sha256),
        (b"banner", banner_bytes.len() as u64, Sha256::digest(banner_bytes).into()),
        (b"icon", icon_bytes.len() as u64, Sha256::digest(icon_bytes).into()),
    ];
    if let Some(logo_bytes) = logo
        && !logo_bytes.is_empty()
    {
        entries.push((b"logo", logo_bytes.len() as u64, Sha256::digest(logo_bytes).into()));
    }
    let mut offset = 0u64;
    for (slot, (name, size, hash)) in entries.into_iter().enumerate() {
        let at = slot * 16;
        let off_u32 = u32::try_from(offset).map_err(|_| invalid())?;
        let size_u32 = u32::try_from(size).map_err(|_| invalid())?;
        put(&mut header, at, name);
        put(&mut header, at + 8, &off_u32.to_le_bytes());
        put(&mut header, at + 12, &size_u32.to_le_bytes());
        let hash_at = 0xC0 + (9 - slot) * 32;
        put(&mut header, hash_at, &hash);
        offset = size
            .checked_next_multiple_of(MEDIA_UNIT_U64)
            .and_then(|aligned| offset.checked_add(aligned))
            .ok_or_else(invalid)?;
    }
    header.into_boxed_slice().try_into().map_err(|_| invalid())
}

#[inline(never)]
#[optimize(size)]
pub(super) fn build_ncch_header(
    spec: &Spec<'_>,
    patched_exheader: &[u8; EXHEADER_BYTES],
    exefs_header: &[u8; MEDIA_UNIT],
    romfs: &RomFsImage,
    layout: &Layout,
) -> io::Result<Box<[u8; MEDIA_UNIT]>> {
    let mut header = vec![0u8; MEDIA_UNIT];
    header[0..0x100].fill(UNSIGNED_BYTE);
    put(&mut header, 0x100, b"NCCH");
    put(&mut header, 0x104, &layout.ncch_units.to_le_bytes());
    put(&mut header, 0x108, &spec.title_id.to_le_bytes());
    put(&mut header, 0x110, b"00");
    put(&mut header, 0x112, &2u16.to_le_bytes());
    put(&mut header, 0x118, &spec.title_id.to_le_bytes());
    put(&mut header, 0x150, &spec.product_code);
    put(&mut header, 0x160, &Sha256::digest(&patched_exheader[..EXHDR_HASHED_BYTES]));
    put(&mut header, 0x180, &(EXHDR_HASHED_BYTES as u32).to_le_bytes());
    // CTR platform, executable application, 0x200 block, no crypto.
    put(&mut header, 0x188, &[0, 0, 0, 0, 0x01, 0x03, 0x00, 0x05]);
    put(&mut header, 0x1A0, &((EXEFS_OFFSET_U64 / MEDIA_UNIT_U64) as u32).to_le_bytes());
    put(&mut header, 0x1A4, &layout.exefs_units.to_le_bytes());
    put(&mut header, 0x1A8, &1u32.to_le_bytes());
    put(&mut header, 0x1B0, &layout.romfs_offset_units.to_le_bytes());
    put(&mut header, 0x1B4, &layout.romfs_units.to_le_bytes());
    put(&mut header, 0x1B8, &(romfs.hash_region_bytes / MEDIA_UNIT as u32).to_le_bytes());
    put(&mut header, 0x1C0, &Sha256::digest(exefs_header));
    put(&mut header, 0x1E0, &Sha256::digest(&romfs.bytes[..romfs.hash_region_bytes as usize]));
    header.into_boxed_slice().try_into().map_err(|_| invalid())
}

#[optimize(size)]
pub(super) fn build_cia_header_block(header: &Header) -> Vec<u8> {
    let mut block = vec![0u8; align64(CIA_HEADER_BYTES as u64) as usize];
    put(&mut block, 0, &header.fixed_bytes());
    block[CONTENT_INDEX_AT] = 0x80;
    block
}

#[inline(never)]
#[optimize(size)]
pub(super) fn build_ticket_block(title_id: u64, version: u16) -> Vec<u8> {
    let mut block = vec![0u8; align64(TICKET_BYTES as u64) as usize];
    put(&mut block, 0, &SIG_RSA2048_SHA256.to_be_bytes());
    block[4..0x104].fill(UNSIGNED_BYTE);
    let body = &mut block[SIGNED_AT..TICKET_BYTES];
    put(body, 0, TICKET_ISSUER);
    body[0x7C] = FORMAT_VERSION;
    // Derive ticket ID from title_id so updates reuse it.
    let mut id_sha = Sha256::new();
    id_sha.update(TICKET_DOMAIN);
    id_sha.update(title_id.to_be_bytes());
    let digest = id_sha.finalize();
    let ticket_id = 0x0004_0000_0000_0000 | (u64_le(&digest, 0).unwrap_or(0) & 0x0000_FFFF_FFFF_FFFF);
    put(body, 0x90, &ticket_id.to_be_bytes());
    put(body, 0x9C, &title_id.to_be_bytes());
    put(body, 0xA6, &version.to_be_bytes());
    for (i, word) in TICKET_INDEX.iter().enumerate() {
        put(body, 0x164 + i * 4, &word.to_be_bytes());
    }
    body[0x190] = 0x01;
    block
}

#[inline(never)]
#[optimize(size)]
pub(super) fn build_tmd_block(
    title_id: u64,
    version: u16,
    save_bytes: u32,
    ncch_bytes: u64,
    ncch_sha: &[u8; 32],
) -> Vec<u8> {
    let mut chunk = [0u8; CHUNK_BYTES];
    put(&mut chunk, CHUNK_INDEX_AT, &0u16.to_be_bytes());
    put(&mut chunk, CHUNK_SIZE_AT, &ncch_bytes.to_be_bytes());
    put(&mut chunk, 0x10, ncch_sha);

    let mut infos = vec![0u8; INFO_RECORDS * INFO_RECORD_BYTES];
    put(&mut infos, 2, &1u16.to_be_bytes());
    put(&mut infos, 4, &Sha256::digest(chunk));

    let mut block = vec![0u8; align64(TMD_BYTES as u64) as usize];
    put(&mut block, 0, &SIG_RSA2048_SHA256.to_be_bytes());
    block[4..0x104].fill(UNSIGNED_BYTE);
    let body = &mut block[SIGNED_AT..TMD_BYTES];
    put(body, 0, TMD_ISSUER);
    body[0x40] = FORMAT_VERSION;
    put(body, 0x4C, &title_id.to_be_bytes());
    put(body, 0x54, &TITLE_TYPE_CTR.to_be_bytes());
    put(body, 0x5A, &save_bytes.to_le_bytes());
    put(body, TMD_VERSION_AT, &version.to_be_bytes());
    put(body, TMD_COUNT_AT, &1u16.to_be_bytes());
    put(body, 0xA4, &Sha256::digest(&infos));
    put(body, TMD_HEADER_BYTES, &infos);
    put(body, TMD_HEADER_BYTES + INFO_RECORDS * INFO_RECORD_BYTES, &chunk);
    block
}
