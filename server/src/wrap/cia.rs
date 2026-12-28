//! Streaming two-pass Way A CIA assembler with bounded heap usage.

use std::borrow::Cow;
use std::io::{self, Write};

use sha2::{Digest, Sha256};

use super::kct::{EXHEADER_BYTES, Kct, STREAM_BUFFER_BYTES};
use super::romfs::{self, RomFsImage};
use super::{banner, smdh};
use crate::bytes::{c_str, u32_le, u64_le};
use crate::card::read_exact_at;
use crate::cci::certs::CHAIN_BYTES;
use crate::cia::{
    CHUNK_BYTES, CHUNK_INDEX_AT, CHUNK_SIZE_AT, CONTENT_INDEX_AT, Header, INFO_RECORD_BYTES, INFO_RECORDS,
    TMD_COUNT_AT, TMD_HEADER_BYTES, TMD_VERSION_AT, align64,
};
use crate::failure::Failure;
use crate::platform::{FileRead, InstallSink, Media};
use crate::title_id::{self, Kind};

const MEDIA_UNIT: usize = 0x200;
const ROMFS_ALIGN: usize = 0x1000;
const CIA_HEADER_BYTES: usize = 0x2020;
const TICKET_BYTES: usize = 0x350;
const TMD_BYTES: usize = 0xB34;
const META_HEADER_BYTES: usize = 0x400;
const META_BYTES: usize = META_HEADER_BYTES + smdh::SIZE;
const SIG_RSA2048_SHA256: u32 = 0x0001_0004;
const SIG_RSA4096_SHA256: u32 = 0x0001_0003;
const UNSIGNED_BYTE: u8 = 0xFF;
const SIGNED_AT: usize = 0x140;
const FORMAT_VERSION: u8 = 1;
const TITLE_TYPE_CTR: u32 = 0x40;
const TICKET_ISSUER: &[u8] = b"Root-CA00000003-XS0000000c";
const TMD_ISSUER: &[u8] = b"Root-CA00000003-CP0000000b";
const TICKET_INDEX: [u32; 10] = [0x0001_0014, 0xAC, 0x14, 0x0001_0014, 0, 0x28, 1, 0x84, 0x84, 0x0003_0000];
const EXHDR_HASHED_BYTES: usize = 0x400;
const EXHDR_DEPS_AT: usize = 0x040;
const EXHDR_DEPS_BYTES: usize = 0x180;
const EXHDR_SAVE_AT: usize = 0x1C0;
const EXHDR_CORE_VER_AT: usize = 0x208;
const EXEFS_OFFSET_BYTES: usize = MEDIA_UNIT + EXHEADER_BYTES;
const ZEROS: [u8; 64] = [0u8; 64];

/// Per-game parameters for assembling a Way A CIA.
pub struct Spec<'a> {
    pub title_id: u64,
    pub version: u16,
    pub process_name: [u8; 8],
    pub product_code: [u8; 16],
    pub rom_path: &'a str,
    pub short_title: &'a str,
    pub long_title: &'a str,
    pub publisher: &'a str,
    pub icon: &'a [u16; smdh::LARGE_PIXELS],
    pub banner: Option<&'a [u8]>,
    pub banner_backdrop: [u8; 3],
    pub exefs_logo: Option<&'a [u8]>,
    pub cert_chain: &'a [u8],
}

/// Summary of an assembled CIA stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assembly {
    pub total_bytes: u64,
    pub ncch_bytes: u64,
    pub ncch_sha256: [u8; 32],
    pub title_id: u64,
    pub version: u16,
}

/// Adapter letting `assemble` stream directly into an `InstallSink`.
pub struct SinkWriter<'a>(pub &'a mut dyn InstallSink);

impl Write for SinkWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn put(buf: &mut [u8], at: usize, src: &[u8]) {
    buf[at..at + src.len()].copy_from_slice(src);
}

fn align_up(value: usize, align: usize) -> usize {
    value.div_ceil(align) * align
}

fn pad_len(size: usize, align: usize) -> usize {
    align_up(size, align) - size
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

fn ncch_layout_bytes(code_len: usize, banner_len: usize, romfs_len: usize, logo_len: usize) -> (usize, usize, usize) {
    let mut exefs_body =
        align_up(code_len, MEDIA_UNIT) + align_up(banner_len, MEDIA_UNIT) + align_up(smdh::SIZE, MEDIA_UNIT);
    if logo_len > 0 {
        exefs_body += align_up(logo_len, MEDIA_UNIT);
    }
    let exefs_bytes = MEDIA_UNIT + exefs_body;
    let romfs_offset = align_up(EXEFS_OFFSET_BYTES + exefs_bytes, ROMFS_ALIGN);
    let ncch_bytes = align_up(romfs_offset + romfs_len, MEDIA_UNIT);
    (exefs_bytes, romfs_offset, ncch_bytes)
}

/// Exact output byte length for an assembled Way A CIA.
pub fn total_size(kct: &Kct, banner_len: usize, romfs_len: usize, logo_len: usize) -> u64 {
    let (_, _, ncch_bytes) = ncch_layout_bytes(kct.header.code_blz_size as usize, banner_len, romfs_len, logo_len);
    cia_header(ncch_bytes as u64).total()
}

fn cia_header(ncch_bytes: u64) -> Header {
    Header {
        header: CIA_HEADER_BYTES as u32,
        cert: CHAIN_BYTES as u32,
        ticket: TICKET_BYTES as u32,
        tmd: TMD_BYTES as u32,
        meta: META_BYTES as u32,
        content: ncch_bytes,
    }
}

fn is_padded_ascii(field: &[u8]) -> bool {
    let text = c_str(field);
    !text.is_empty()
        && field[text.len()..].iter().all(|byte| *byte == 0)
        && text.iter().all(|byte| (0x20..=0x7E).contains(byte))
}

fn validate_spec(spec: &Spec<'_>) -> io::Result<()> {
    let valid_id = Kind::of(spec.title_id) == Kind::Game
        && title_id::media_for(spec.title_id) == Media::Sd
        && !title_id::is_system(spec.title_id);
    if !valid_id || !is_padded_ascii(&spec.process_name) || !is_padded_ascii(&spec.product_code) {
        return Err(Failure::InvalidData.invalid());
    }
    if spec.cert_chain.len() != CHAIN_BYTES {
        return Err(Failure::CertificatesMissing.io(io::ErrorKind::InvalidInput));
    }
    if let Some(bnr) = spec.banner
        && (bnr.len() < 0x88 || bnr.len() > banner::MAX_BANNER_BYTES || &bnr[0..4] != b"CBMD")
    {
        return Err(Failure::InvalidData.invalid());
    }
    Ok(())
}

struct Prepared<'a> {
    patched_exheader: Box<[u8; EXHEADER_BYTES]>,
    icon: Vec<u8>,
    banner: Cow<'a, [u8]>,
    romfs: RomFsImage,
    exefs_header: Box<[u8; MEDIA_UNIT]>,
    ncch_header: Box<[u8; MEDIA_UNIT]>,
    ncch_bytes: u64,
    exefs_romfs_pad: usize,
}

fn build_exefs_header(
    kct: &Kct,
    banner_bytes: &[u8],
    icon_bytes: &[u8],
    logo: Option<&[u8]>,
) -> io::Result<Box<[u8; MEDIA_UNIT]>> {
    let mut header = vec![0u8; MEDIA_UNIT];
    let mut entries: Vec<(&[u8], usize, [u8; 32])> = vec![
        (b".code", kct.header.code_blz_size as usize, kct.header.code_sha256),
        (b"banner", banner_bytes.len(), Sha256::digest(banner_bytes).into()),
        (b"icon", icon_bytes.len(), Sha256::digest(icon_bytes).into()),
    ];
    if let Some(logo_bytes) = logo
        && !logo_bytes.is_empty()
    {
        entries.push((b"logo", logo_bytes.len(), Sha256::digest(logo_bytes).into()));
    }
    let mut offset = 0usize;
    for (slot, (name, size, hash)) in entries.into_iter().enumerate() {
        let at = slot * 16;
        put(&mut header, at, name);
        put(&mut header, at + 8, &(offset as u32).to_le_bytes());
        put(&mut header, at + 12, &(size as u32).to_le_bytes());
        let hash_at = 0xC0 + (9 - slot) * 32;
        put(&mut header, hash_at, &hash);
        offset += align_up(size, MEDIA_UNIT);
    }
    header.into_boxed_slice().try_into().map_err(|_| Failure::InvalidData.invalid())
}

fn build_ncch_header(
    spec: &Spec<'_>,
    patched_exheader: &[u8; EXHEADER_BYTES],
    exefs_header: &[u8; MEDIA_UNIT],
    romfs: &RomFsImage,
    exefs_bytes: usize,
    romfs_offset: usize,
    ncch_bytes: usize,
) -> io::Result<Box<[u8; MEDIA_UNIT]>> {
    let mut header = vec![0u8; MEDIA_UNIT];
    header[0..0x100].fill(UNSIGNED_BYTE);
    put(&mut header, 0x100, b"NCCH");
    put(&mut header, 0x104, &((ncch_bytes / MEDIA_UNIT) as u32).to_le_bytes());
    put(&mut header, 0x108, &spec.title_id.to_le_bytes());
    put(&mut header, 0x110, b"00");
    put(&mut header, 0x112, &2u16.to_le_bytes());
    put(&mut header, 0x118, &spec.title_id.to_le_bytes());
    put(&mut header, 0x150, &spec.product_code);
    put(&mut header, 0x160, &Sha256::digest(&patched_exheader[..EXHDR_HASHED_BYTES]));
    put(&mut header, 0x180, &(EXHDR_HASHED_BYTES as u32).to_le_bytes());
    // CTR platform, executable application, 0x200 block, no crypto.
    put(&mut header, 0x188, &[0, 0, 0, 0, 0x01, 0x03, 0x00, 0x05]);
    put(&mut header, 0x1A0, &((EXEFS_OFFSET_BYTES / MEDIA_UNIT) as u32).to_le_bytes());
    put(&mut header, 0x1A4, &((exefs_bytes / MEDIA_UNIT) as u32).to_le_bytes());
    put(&mut header, 0x1A8, &1u32.to_le_bytes());
    put(&mut header, 0x1B0, &((romfs_offset / MEDIA_UNIT) as u32).to_le_bytes());
    put(&mut header, 0x1B4, &((romfs.bytes.len() / MEDIA_UNIT) as u32).to_le_bytes());
    put(&mut header, 0x1B8, &(romfs.hash_region_bytes / MEDIA_UNIT as u32).to_le_bytes());
    put(&mut header, 0x1C0, &Sha256::digest(exefs_header));
    put(&mut header, 0x1E0, &Sha256::digest(&romfs.bytes[..romfs.hash_region_bytes as usize]));
    header.into_boxed_slice().try_into().map_err(|_| Failure::InvalidData.invalid())
}

fn prepare<'a>(kct: &Kct, spec: &Spec<'a>) -> io::Result<Prepared<'a>> {
    validate_spec(spec)?;
    let patched_exheader = kct.patch_exheader(spec.title_id, &spec.process_name);
    let icon = smdh::build(&smdh::Spec {
        short_title: spec.short_title,
        long_title: spec.long_title,
        publisher: spec.publisher,
        new_3ds_only: kct.is_new_3ds_only(),
        icon: spec.icon,
    });
    let banner: Cow<'a, [u8]> = match spec.banner {
        Some(existing) => Cow::Borrowed(existing),
        None => Cow::Owned(banner::from_icon(spec.icon, spec.banner_backdrop)),
    };
    let romfs = romfs::build_for_game(
        spec.rom_path,
        &kct.meta.core,
        kct.header.core_ver,
        &kct.meta.ra_rev,
        &kct.meta.core_rev,
    )?;
    let logo_len = spec.exefs_logo.map_or(0, <[u8]>::len);
    let (exefs_bytes, romfs_offset, ncch_bytes) =
        ncch_layout_bytes(kct.header.code_blz_size as usize, banner.len(), romfs.bytes.len(), logo_len);
    let exefs_header = build_exefs_header(kct, &banner, &icon, spec.exefs_logo)?;
    let ncch_header =
        build_ncch_header(spec, &patched_exheader, &exefs_header, &romfs, exefs_bytes, romfs_offset, ncch_bytes)?;
    let exefs_romfs_pad = romfs_offset - (EXEFS_OFFSET_BYTES + exefs_bytes);
    Ok(Prepared {
        patched_exheader,
        icon,
        banner,
        romfs,
        exefs_header,
        ncch_header,
        ncch_bytes: ncch_bytes as u64,
        exefs_romfs_pad,
    })
}

fn hash_zeros(sha: &mut Sha256, mut remaining: usize) {
    while remaining > 0 {
        let take = remaining.min(ZEROS.len());
        sha.update(&ZEROS[..take]);
        remaining -= take;
    }
}

fn write_zeros(out: &mut dyn Write, mut remaining: usize) -> io::Result<()> {
    while remaining > 0 {
        let take = remaining.min(ZEROS.len());
        out.write_all(&ZEROS[..take])?;
        remaining -= take;
    }
    Ok(())
}

fn hash_ncch(
    kct: &Kct,
    kct_file: &mut dyn FileRead,
    prep: &Prepared<'_>,
    logo: Option<&[u8]>,
    buffer: &mut [u8],
) -> io::Result<[u8; 32]> {
    let mut ncch_sha = Sha256::new();
    let mut code_sha = Sha256::new();
    ncch_sha.update(prep.ncch_header.as_slice());
    ncch_sha.update(prep.patched_exheader.as_slice());
    ncch_sha.update(prep.exefs_header.as_slice());

    let mut offset = kct.code_offset();
    let mut remaining = u64::from(kct.header.code_blz_size);
    while remaining > 0 {
        let want = usize::try_from(remaining).map_or(buffer.len(), |left| left.min(buffer.len()));
        read_exact_at(kct_file, offset, &mut buffer[..want])?;
        code_sha.update(&buffer[..want]);
        ncch_sha.update(&buffer[..want]);
        offset += want as u64;
        remaining -= want as u64;
    }
    if code_sha.finalize().as_slice() != kct.header.code_sha256 {
        return Err(Failure::HashMismatch.invalid());
    }

    hash_zeros(&mut ncch_sha, pad_len(kct.header.code_blz_size as usize, MEDIA_UNIT));
    ncch_sha.update(&prep.banner);
    hash_zeros(&mut ncch_sha, pad_len(prep.banner.len(), MEDIA_UNIT));
    ncch_sha.update(&prep.icon);
    hash_zeros(&mut ncch_sha, pad_len(prep.icon.len(), MEDIA_UNIT));
    if let Some(logo_bytes) = logo
        && !logo_bytes.is_empty()
    {
        ncch_sha.update(logo_bytes);
        hash_zeros(&mut ncch_sha, pad_len(logo_bytes.len(), MEDIA_UNIT));
    }
    hash_zeros(&mut ncch_sha, prep.exefs_romfs_pad);
    ncch_sha.update(&prep.romfs.bytes);
    Ok(ncch_sha.finalize().into())
}

fn build_cia_header_block(header: &Header) -> Vec<u8> {
    let mut block = vec![0u8; align64(CIA_HEADER_BYTES as u64) as usize];
    put(&mut block, 0, &header.fixed_bytes());
    block[CONTENT_INDEX_AT] = 0x80;
    block
}

fn build_ticket_block(title_id: u64, version: u16) -> Vec<u8> {
    let mut block = vec![0u8; align64(TICKET_BYTES as u64) as usize];
    put(&mut block, 0, &SIG_RSA2048_SHA256.to_be_bytes());
    block[4..0x104].fill(UNSIGNED_BYTE);
    let body = &mut block[SIGNED_AT..TICKET_BYTES];
    put(body, 0, TICKET_ISSUER);
    body[0x7C] = FORMAT_VERSION;
    let mut id_sha = Sha256::new();
    id_sha.update(title_id.to_be_bytes());
    id_sha.update(version.to_be_bytes());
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

fn build_tmd_block(title_id: u64, version: u16, save_bytes: u32, ncch_bytes: u64, ncch_sha: &[u8; 32]) -> Vec<u8> {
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

fn stream_ncch(
    kct: &Kct,
    kct_file: &mut dyn FileRead,
    prep: &Prepared<'_>,
    logo: Option<&[u8]>,
    buffer: &mut [u8],
    out: &mut dyn Write,
) -> io::Result<()> {
    out.write_all(&*prep.ncch_header)?;
    out.write_all(&*prep.patched_exheader)?;
    out.write_all(&*prep.exefs_header)?;

    let mut code_sha = Sha256::new();
    let mut offset = kct.code_offset();
    let mut remaining = u64::from(kct.header.code_blz_size);
    while remaining > 0 {
        let want = usize::try_from(remaining).map_or(buffer.len(), |left| left.min(buffer.len()));
        read_exact_at(kct_file, offset, &mut buffer[..want])?;
        code_sha.update(&buffer[..want]);
        out.write_all(&buffer[..want])?;
        offset += want as u64;
        remaining -= want as u64;
    }
    if code_sha.finalize().as_slice() != kct.header.code_sha256 {
        return Err(Failure::HashMismatch.invalid());
    }

    write_zeros(out, pad_len(kct.header.code_blz_size as usize, MEDIA_UNIT))?;
    out.write_all(&prep.banner)?;
    write_zeros(out, pad_len(prep.banner.len(), MEDIA_UNIT))?;
    out.write_all(&prep.icon)?;
    write_zeros(out, pad_len(prep.icon.len(), MEDIA_UNIT))?;
    if let Some(logo_bytes) = logo
        && !logo_bytes.is_empty()
    {
        out.write_all(logo_bytes)?;
        write_zeros(out, pad_len(logo_bytes.len(), MEDIA_UNIT))?;
    }
    write_zeros(out, prep.exefs_romfs_pad)?;
    out.write_all(&prep.romfs.bytes)?;
    Ok(())
}

/// Streams a Way A CIA into `out` in two passes.
pub fn assemble(kct: &Kct, kct_file: &mut dyn FileRead, spec: &Spec<'_>, out: &mut dyn Write) -> io::Result<Assembly> {
    let prep = prepare(kct, spec)?;
    let mut stream_buf = vec![0u8; STREAM_BUFFER_BYTES];
    let ncch_sha256 = hash_ncch(kct, kct_file, &prep, spec.exefs_logo, &mut stream_buf)?;

    let header = cia_header(prep.ncch_bytes);
    let save_bytes = u32_le(&*prep.patched_exheader, EXHDR_SAVE_AT).unwrap_or(0);
    let core_ver = u32_le(&*prep.patched_exheader, EXHDR_CORE_VER_AT).unwrap_or(2);

    out.write_all(&build_cia_header_block(&header))?;
    out.write_all(spec.cert_chain)?;
    out.write_all(&build_ticket_block(spec.title_id, spec.version))?;
    out.write_all(&build_tmd_block(spec.title_id, spec.version, save_bytes, prep.ncch_bytes, &ncch_sha256))?;
    stream_ncch(kct, kct_file, &prep, spec.exefs_logo, &mut stream_buf, out)?;

    // CIA Meta: ExHeader dependencies, core version, and icon.smdh.
    let mut meta_head = vec![0u8; META_HEADER_BYTES];
    put(&mut meta_head, 0, &prep.patched_exheader[EXHDR_DEPS_AT..EXHDR_DEPS_AT + EXHDR_DEPS_BYTES]);
    put(&mut meta_head, 0x300, &core_ver.to_le_bytes());
    out.write_all(&meta_head)?;
    out.write_all(&prep.icon)?;
    out.flush()?;

    Ok(Assembly {
        total_bytes: header.total(),
        ncch_bytes: prep.ncch_bytes,
        ncch_sha256,
        title_id: spec.title_id,
        version: spec.version,
    })
}

#[cfg(test)]
mod tests;
