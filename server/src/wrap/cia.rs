//! Streaming two-pass game wrapper CIA assembler with bounded heap.

mod blocks;

use std::borrow::Cow;
use std::io::{self, Write};

use blocks::{
    MEDIA_UNIT, META_HEADER_BYTES, build_cia_header_block, build_exefs_header, build_ncch_header, build_ticket_block,
    build_tmd_block, cia_header, ncch_layout, pad_len, put,
};
use sha2::{Digest, Sha256};

pub use blocks::unsigned_cert_chain;

use super::kct::{EXHEADER_BYTES, Kct, STREAM_BUFFER_BYTES};
use super::romfs::{self, RomFsImage};
use super::{PRODUCT_PREFIX, banner, is_safe_title_id, smdh};
use crate::bytes::{c_str, u32_le};
use crate::card::read_exact_at;
use crate::cci::certs::CHAIN_BYTES;
use crate::failure::Failure;
use crate::platform::{FileRead, InstallSink};

/// Maximum optional ExeFS logo section length in bytes.
pub const MAX_LOGO_BYTES: usize = 64 * 1024;
const EXHDR_DEPS_AT: usize = 0x040;
const EXHDR_DEPS_BYTES: usize = 0x180;
const EXHDR_SAVE_AT: usize = 0x1C0;
const EXHDR_CORE_VER_AT: usize = 0x208;
const ZEROS: [u8; 64] = [0u8; 64];

/// Per-game parameters for assembling a self-contained wrapper CIA.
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

/// Exact output byte length for an assembled wrapper CIA.
#[optimize(size)]
pub fn total_size(kct: &Kct, banner_len: usize, romfs_len: usize, logo_len: usize) -> io::Result<u64> {
    let layout =
        ncch_layout(u64::from(kct.header.code_blz_size), banner_len as u64, romfs_len as u64, logo_len as u64)?;
    Ok(cia_header(layout.ncch_bytes).total())
}

fn is_padded_ascii(field: &[u8]) -> bool {
    let text = c_str(field);
    !text.is_empty()
        && field[text.len()..].iter().all(|byte| *byte == 0)
        && text.iter().all(|byte| (0x21..=0x7E).contains(byte))
}

#[optimize(size)]
fn validate_spec(kct: &Kct, spec: &Spec<'_>) -> io::Result<()> {
    let code = c_str(&spec.product_code);
    let valid_product =
        is_padded_ascii(&spec.product_code) && code.starts_with(PRODUCT_PREFIX) && code.len() > PRODUCT_PREFIX.len();
    if !is_safe_title_id(spec.title_id)
        || spec.version != kct.header.core_ver
        || !is_padded_ascii(&spec.process_name)
        || !valid_product
    {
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
    if let Some(logo) = spec.exefs_logo
        && logo.len() > MAX_LOGO_BYTES
    {
        return Err(Failure::InvalidData.invalid());
    }
    Ok(())
}

pub(super) struct Prepared<'a> {
    patched_exheader: Box<[u8; EXHEADER_BYTES]>,
    icon: Vec<u8>,
    banner: Cow<'a, [u8]>,
    romfs: RomFsImage,
    exefs_header: Box<[u8; MEDIA_UNIT]>,
    ncch_header: Box<[u8; MEDIA_UNIT]>,
    pub(super) ncch_bytes: u64,
    exefs_romfs_pad: usize,
}

#[optimize(size)]
pub(super) fn header_total(ncch_bytes: u64) -> u64 {
    cia_header(ncch_bytes).total()
}

#[inline(never)]
#[optimize(size)]
pub(super) fn prepare<'a>(kct: &Kct, spec: &Spec<'a>) -> io::Result<Prepared<'a>> {
    validate_spec(kct, spec)?;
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
    let layout = ncch_layout(
        u64::from(kct.header.code_blz_size),
        banner.len() as u64,
        romfs.bytes.len() as u64,
        logo_len as u64,
    )?;
    let exefs_header = build_exefs_header(kct, &banner, &icon, spec.exefs_logo)?;
    let ncch_header = build_ncch_header(spec, &patched_exheader, &exefs_header, &romfs, &layout)?;
    Ok(Prepared {
        patched_exheader,
        icon,
        banner,
        romfs,
        exefs_header,
        ncch_header,
        ncch_bytes: layout.ncch_bytes,
        exefs_romfs_pad: layout.exefs_romfs_pad,
    })
}

#[optimize(size)]
fn feed_zeros(out: &mut dyn FnMut(&[u8]) -> io::Result<()>, mut remaining: usize) -> io::Result<()> {
    while remaining > 0 {
        let take = remaining.min(ZEROS.len());
        out(&ZEROS[..take])?;
        remaining -= take;
    }
    Ok(())
}

#[inline(never)]
#[optimize(size)]
fn feed_ncch(
    kct: &Kct,
    kct_file: &mut dyn FileRead,
    prep: &Prepared<'_>,
    logo: Option<&[u8]>,
    buffer: &mut [u8],
    out: &mut dyn FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    out(&*prep.ncch_header)?;
    out(&*prep.patched_exheader)?;
    out(&*prep.exefs_header)?;

    let mut code_sha = Sha256::new();
    let mut offset = kct.code_offset();
    let mut remaining = u64::from(kct.header.code_blz_size);
    while remaining > 0 {
        let want = usize::try_from(remaining).map_or(buffer.len(), |left| left.min(buffer.len()));
        read_exact_at(kct_file, offset, &mut buffer[..want])?;
        code_sha.update(&buffer[..want]);
        out(&buffer[..want])?;
        offset += want as u64;
        remaining -= want as u64;
    }
    if code_sha.finalize().as_slice() != kct.header.code_sha256 {
        return Err(Failure::HashMismatch.invalid());
    }

    feed_zeros(out, pad_len(kct.header.code_blz_size as usize, MEDIA_UNIT))?;
    out(&prep.banner)?;
    feed_zeros(out, pad_len(prep.banner.len(), MEDIA_UNIT))?;
    out(&prep.icon)?;
    feed_zeros(out, pad_len(prep.icon.len(), MEDIA_UNIT))?;
    if let Some(logo_bytes) = logo
        && !logo_bytes.is_empty()
    {
        out(logo_bytes)?;
        feed_zeros(out, pad_len(logo_bytes.len(), MEDIA_UNIT))?;
    }
    feed_zeros(out, prep.exefs_romfs_pad)?;
    out(&prep.romfs.bytes)
}

#[inline(never)]
#[optimize(size)]
pub(super) fn stream_prepared(
    kct: &Kct,
    kct_file: &mut dyn FileRead,
    spec: &Spec<'_>,
    prep: &Prepared<'_>,
    out: &mut dyn FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<Assembly> {
    let mut stream_buf = vec![0u8; STREAM_BUFFER_BYTES];
    let mut ncch_sha = Sha256::new();
    feed_ncch(kct, kct_file, prep, spec.exefs_logo, &mut stream_buf, &mut |chunk| {
        ncch_sha.update(chunk);
        Ok(())
    })?;
    let ncch_sha256: [u8; 32] = ncch_sha.finalize().into();

    let header = cia_header(prep.ncch_bytes);
    let save_bytes = u32_le(&*prep.patched_exheader, EXHDR_SAVE_AT).unwrap_or(0);
    let core_ver = u32_le(&*prep.patched_exheader, EXHDR_CORE_VER_AT).unwrap_or(2);

    out(&build_cia_header_block(&header))?;
    out(spec.cert_chain)?;
    out(&build_ticket_block(spec.title_id, spec.version))?;
    out(&build_tmd_block(spec.title_id, spec.version, save_bytes, prep.ncch_bytes, &ncch_sha256))?;
    feed_ncch(kct, kct_file, prep, spec.exefs_logo, &mut stream_buf, out)?;

    // CIA Meta: ExHeader dependencies, core version, and icon.smdh.
    let mut meta_head = vec![0u8; META_HEADER_BYTES];
    put(&mut meta_head, 0, &prep.patched_exheader[EXHDR_DEPS_AT..EXHDR_DEPS_AT + EXHDR_DEPS_BYTES]);
    put(&mut meta_head, 0x300, &core_ver.to_le_bytes());
    out(&meta_head)?;
    out(&prep.icon)?;

    Ok(Assembly {
        total_bytes: header.total(),
        ncch_bytes: prep.ncch_bytes,
        ncch_sha256,
        title_id: spec.title_id,
        version: spec.version,
    })
}

/// Streams a self-contained game wrapper CIA into `out`.
#[optimize(size)]
pub fn assemble(kct: &Kct, kct_file: &mut dyn FileRead, spec: &Spec<'_>, out: &mut dyn Write) -> io::Result<Assembly> {
    let prep = prepare(kct, spec)?;
    let res = stream_prepared(kct, kct_file, spec, &prep, &mut |chunk| out.write_all(chunk))?;
    out.flush()?;
    Ok(res)
}

#[cfg(test)]
mod tests;
