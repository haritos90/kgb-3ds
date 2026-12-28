//! Fail-closed `KCT1` core template container reader and verifier.

use std::io;

use sha2::{Digest, Sha256};

use crate::card::read_exact_at;
use crate::failure::Failure;
use crate::platform::FileRead;

pub const MAGIC: &[u8; 4] = b"KCT1";
pub const FORMAT_VERSION: u16 = 1;
pub const HEADER_BYTES: usize = 96;
pub const META_MIN_BYTES: usize = 1;
pub const META_MAX_BYTES: usize = 4096;
pub const EXHEADER_BYTES: usize = 2048;
/// Maximum compressed `.code` payload accepted from a template.
pub const MAX_CODE_BLZ_BYTES: u32 = 32 * 1024 * 1024;
/// Maximum uncompressed `.code` size accepted from a template.
pub const MAX_CODE_RAW_BYTES: u32 = 64 * 1024 * 1024;
/// Streaming buffer size kept on the heap.
pub const STREAM_BUFFER_BYTES: usize = 64 * 1024;

pub const FLAG_BLZ_COMPRESSED: u32 = 0x0000_0001;
pub const FLAG_NEW_3DS_ONLY: u32 = 0x0000_0002;
pub const FLAG_USES_SVCHAX: u32 = 0x0000_0004;
pub const FLAG_EXTENDED_MEM_80MB: u32 = 0x0000_0008;
pub const FLAG_HAS_EXHEADER_ACDESC: u32 = 0x0000_0010;
pub const KNOWN_FLAGS: u32 = 0x0000_001F;

const REQUIRED_FLAGS: u32 = FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC;
const EXHDR_NAME_AT: usize = 0x000;
const EXHDR_SCI_FLAGS_AT: usize = 0x00D;
const SCI_FLAG_COMPRESSED: u8 = 0x01;
const SCI_FLAG_SD_APP: u8 = 0x02;
const EXHDR_SAVE_SIZE_AT: usize = 0x1C0;
const EXHDR_JUMP_ID_AT: usize = 0x1C8;
const EXHDR_ACI_PROGRAM_ID_AT: usize = 0x200;
const EXHDR_ACI_FS_ATTR_AT: usize = 0x24F;
const EXHDR_ACI_SAC_AT: usize = 0x250;
const EXHDR_ACDESC_PROGRAM_ID_AT: usize = 0x600;
const EXHDR_ACDESC_FS_ATTR_AT: usize = 0x64F;
const EXHDR_ACDESC_SAC_AT: usize = 0x650;
const FS_ATTR_NOT_USE_ROMFS: u8 = 0x01;
const SAC_SLOTS: usize = 34;
const SAC_SLOT_BYTES: usize = 8;
const SAC_BYTES: usize = SAC_SLOTS * SAC_SLOT_BYTES;
const REQUIRED_SERVICE: &str = "ps:ps";
const FORBIDDEN_SERVICE_PREFIX: &str = "am:";

const ALLOWED_LICENSES: [&str; 7] = ["GPL-2.0", "GPL-3.0", "LGPL-2.1", "MIT", "Zlib", "Non-commercial", "MAME"];

/// Fixed 96-byte `KCT1` container header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub core_ver: u16,
    pub flags: u32,
    pub code_raw_size: u32,
    pub code_blz_size: u32,
    pub exheader_sci_size: u32,
    pub meta_len: u32,
    pub code_sha256: [u8; 32],
    pub exheader_sha256: [u8; 32],
}

/// Validated metadata key-value pairs from a `KCT1` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metadata {
    pub core: String,
    pub core_rev: String,
    pub core_ver: u16,
    pub license: String,
    pub ra_rev: String,
    pub sac_services: Vec<String>,
    pub systems: Vec<String>,
}

/// Verified `KCT1` header, metadata, and boxed 2 KiB ExHeader.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kct {
    pub header: Header,
    pub meta: Metadata,
    exheader: Box<[u8; EXHEADER_BYTES]>,
}

fn invalid() -> io::Error {
    Failure::InvalidData.invalid()
}

/// Whether `text` matches `^[a-z0-9_]+$`.
pub(crate) fn is_valid_key(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// Whether `text` matches `^[0-9a-f]{7,40}$`.
pub(crate) fn is_valid_rev(text: &str) -> bool {
    (7..=40).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}

/// Whether `text` is an allowed core license tag.
pub(crate) fn is_valid_license(text: &str) -> bool {
    ALLOWED_LICENSES.contains(&text)
}

/// Parses comma-separated unique canonical system keys.
#[optimize(size)]
pub(crate) fn parse_systems(text: &str) -> io::Result<Vec<String>> {
    if text.is_empty() {
        return Err(invalid());
    }
    let mut out = Vec::new();
    for part in text.split(',') {
        if !is_valid_key(part) || out.iter().any(|seen: &String| seen == part) {
            return Err(invalid());
        }
        out.push(part.to_string());
    }
    Ok(out)
}

/// Parses a 64-character lowercase hex SHA-256 digest.
#[optimize(size)]
pub(crate) fn parse_hex32(text: &str) -> io::Result<[u8; 32]> {
    if text.len() != 64 {
        return Err(invalid());
    }
    let nibble = |byte: u8| match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(invalid()),
    };
    let mut out = [0u8; 32];
    for (i, pair) in text.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        out[i] = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Ok(out)
}

#[inline(never)]
#[optimize(size)]
fn parse_header(raw: &[u8; HEADER_BYTES]) -> io::Result<Header> {
    let le16 = |at: usize| u16::from_le_bytes([raw[at], raw[at + 1]]);
    let le32 = |at: usize| u32::from_le_bytes([raw[at], raw[at + 1], raw[at + 2], raw[at + 3]]);
    if &raw[0..4] != MAGIC {
        return Err(invalid());
    }
    let format_version = le16(0x04);
    let core_ver = le16(0x06);
    let flags = le32(0x08);
    let code_raw_size = le32(0x0C);
    let code_blz_size = le32(0x10);
    let exheader_sci_size = le32(0x14);
    let meta_len = le32(0x18);
    let reserved = le32(0x1C);

    let valid_flags = (flags & !KNOWN_FLAGS) == 0 && (flags & REQUIRED_FLAGS) == REQUIRED_FLAGS;
    let valid_sizes = (1..=MAX_CODE_RAW_BYTES).contains(&code_raw_size)
        && (1..=MAX_CODE_BLZ_BYTES).contains(&code_blz_size)
        && exheader_sci_size as usize == EXHEADER_BYTES
        && (META_MIN_BYTES..=META_MAX_BYTES).contains(&(meta_len as usize));
    if format_version != FORMAT_VERSION || core_ver == 0 || reserved != 0 || !valid_flags || !valid_sizes {
        return Err(invalid());
    }

    let mut code_sha256 = [0u8; 32];
    let mut exheader_sha256 = [0u8; 32];
    code_sha256.copy_from_slice(&raw[0x20..0x40]);
    exheader_sha256.copy_from_slice(&raw[0x40..0x60]);
    Ok(Header {
        core_ver,
        flags,
        code_raw_size,
        code_blz_size,
        exheader_sci_size,
        meta_len,
        code_sha256,
        exheader_sha256,
    })
}

/// Rejects wildcards and non-service bytes in SAC entries.
fn is_valid_sac_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= SAC_SLOT_BYTES
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'_' | b'-'))
}

fn is_forbidden_service(name: &str) -> bool {
    name.starts_with(FORBIDDEN_SERVICE_PREFIX)
}

#[optimize(size)]
fn parse_sac_list(text: &str) -> io::Result<Vec<String>> {
    if text.is_empty() {
        return Err(invalid());
    }
    let mut out: Vec<String> = Vec::new();
    let mut prev: Option<&str> = None;
    for part in text.split(',') {
        if !is_valid_sac_name(part) || is_forbidden_service(part) || prev.is_some_and(|before| before >= part) {
            return Err(invalid());
        }
        prev = Some(part);
        out.push(part.to_string());
    }
    Ok(out)
}

#[optimize(size)]
fn set_checked(slot: &mut Option<String>, ok: bool, value: &str) -> io::Result<()> {
    if !ok {
        return Err(invalid());
    }
    *slot = Some(value.to_string());
    Ok(())
}

#[inline(never)]
#[optimize(size)]
fn parse_metadata(raw: &[u8], expected_ver: u16) -> io::Result<Metadata> {
    if raw.contains(&0) || raw.contains(&b'\r') {
        return Err(invalid());
    }
    let text = std::str::from_utf8(raw).map_err(|_| invalid())?;
    let body = text.strip_suffix('\n').ok_or_else(invalid)?;

    let (mut core, mut core_rev, mut core_ver) = (None, None, None);
    let (mut license, mut ra_rev, mut sac_services, mut systems) = (None, None, None, None);
    let mut prev_key: Option<&str> = None;

    for line in body.split('\n') {
        let (key, value) = line.split_once('=').ok_or_else(invalid)?;
        if !is_valid_key(key) || value.is_empty() || prev_key.is_some_and(|before| before >= key) {
            return Err(invalid());
        }
        prev_key = Some(key);
        match key {
            "core" => set_checked(&mut core, is_valid_key(value), value)?,
            "core_rev" => set_checked(&mut core_rev, is_valid_rev(value), value)?,
            "core_ver" => {
                let canonical =
                    (value == "0" || !value.starts_with('0')) && value.bytes().all(|byte| byte.is_ascii_digit());
                if !canonical || value.parse::<u16>() != Ok(expected_ver) {
                    return Err(invalid());
                }
                core_ver = Some(expected_ver);
            }
            "license" => set_checked(&mut license, is_valid_license(value), value)?,
            "ra_rev" => set_checked(&mut ra_rev, is_valid_rev(value), value)?,
            "sac_services" => sac_services = Some(parse_sac_list(value)?),
            "systems" => systems = Some(parse_systems(value)?),
            _ => {}
        }
    }

    match (core, core_rev, core_ver, license, ra_rev, sac_services, systems) {
        (
            Some(core),
            Some(core_rev),
            Some(core_ver),
            Some(license),
            Some(ra_rev),
            Some(sac_services),
            Some(systems),
        ) => Ok(Metadata { core, core_rev, core_ver, license, ra_rev, sac_services, systems }),
        _ => Err(invalid()),
    }
}

/// Extracts and validates sorted service names from a SAC table.
#[optimize(size)]
fn extract_sac_services(table: &[u8]) -> io::Result<Vec<String>> {
    if table.len() != SAC_BYTES {
        return Err(invalid());
    }
    let mut services: Vec<String> = Vec::new();
    let mut seen_empty = false;
    for slot in table.as_chunks::<SAC_SLOT_BYTES>().0 {
        if slot.iter().all(|byte| *byte == 0) {
            seen_empty = true;
            continue;
        }
        if seen_empty {
            return Err(invalid());
        }
        let end = slot.iter().position(|byte| *byte == 0).unwrap_or(SAC_SLOT_BYTES);
        if end == 0 || !slot[end..].iter().all(|byte| *byte == 0) {
            return Err(invalid());
        }
        let name = std::str::from_utf8(&slot[..end]).map_err(|_| invalid())?;
        if !is_valid_sac_name(name) {
            return Err(invalid());
        }
        services.push(name.to_string());
    }
    for i in 1..services.len() {
        let mut at = i;
        while at > 0 && services[at - 1] > services[at] {
            services.swap(at - 1, at);
            at -= 1;
        }
    }
    if services.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(invalid());
    }
    Ok(services)
}

#[optimize(size)]
fn verify_sac_table(table: &[u8], expected: &[String]) -> io::Result<()> {
    let services = extract_sac_services(table)?;
    let has_ps = services.iter().any(|name| name == REQUIRED_SERVICE);
    let has_forbidden = services.iter().any(|name| is_forbidden_service(name));
    if !has_ps || has_forbidden || services != expected {
        return Err(invalid());
    }
    Ok(())
}

#[inline(never)]
#[optimize(size)]
fn read_header(file: &mut dyn FileRead) -> io::Result<Header> {
    let mut raw_header = [0u8; HEADER_BYTES];
    read_exact_at(file, 0, &mut raw_header)?;
    parse_header(&raw_header)
}

#[inline(never)]
#[optimize(size)]
fn read_metadata(file: &mut dyn FileRead, header: &Header) -> io::Result<Metadata> {
    let mut raw_meta = vec![0u8; header.meta_len as usize];
    read_exact_at(file, HEADER_BYTES as u64, &mut raw_meta)?;
    parse_metadata(&raw_meta, header.core_ver)
}

#[inline(never)]
#[optimize(size)]
fn verify_exheader(exheader: &[u8; EXHEADER_BYTES], header: &Header, meta: &Metadata) -> io::Result<()> {
    if Sha256::digest(exheader).as_slice() != header.exheader_sha256 {
        return Err(Failure::HashMismatch.invalid());
    }
    let sci_flags = exheader[EXHDR_SCI_FLAGS_AT];
    let sci_compressed = sci_flags & SCI_FLAG_COMPRESSED != 0;
    let hdr_compressed = header.flags & FLAG_BLZ_COMPRESSED != 0;
    let is_sd_app = sci_flags & SCI_FLAG_SD_APP != 0;
    let uses_romfs = exheader[EXHDR_ACI_FS_ATTR_AT] & FS_ATTR_NOT_USE_ROMFS == 0
        && exheader[EXHDR_ACDESC_FS_ATTR_AT] & FS_ATTR_NOT_USE_ROMFS == 0;
    let zero_save = exheader[EXHDR_SAVE_SIZE_AT..EXHDR_SAVE_SIZE_AT + 8] == [0u8; 8];
    if sci_compressed != hdr_compressed || !is_sd_app || !uses_romfs || !zero_save {
        return Err(invalid());
    }
    verify_sac_table(&exheader[EXHDR_ACI_SAC_AT..EXHDR_ACI_SAC_AT + SAC_BYTES], &meta.sac_services)?;
    verify_sac_table(&exheader[EXHDR_ACDESC_SAC_AT..EXHDR_ACDESC_SAC_AT + SAC_BYTES], &meta.sac_services)?;
    Ok(())
}

impl Kct {
    /// Reads and verifies header, metadata, length, and ExHeader.
    #[optimize(size)]
    pub fn read_from(file: &mut dyn FileRead) -> io::Result<Kct> {
        let header = read_header(file)?;

        let total = HEADER_BYTES as u64
            + u64::from(header.meta_len)
            + u64::from(header.exheader_sci_size)
            + u64::from(header.code_blz_size);
        if file.size() != total {
            return Err(invalid());
        }

        let meta = read_metadata(file, &header)?;

        let mut raw_exheader = vec![0u8; EXHEADER_BYTES];
        let exheader_at = HEADER_BYTES as u64 + u64::from(header.meta_len);
        read_exact_at(file, exheader_at, &mut raw_exheader)?;
        let exheader: Box<[u8; EXHEADER_BYTES]> = raw_exheader.into_boxed_slice().try_into().map_err(|_| invalid())?;
        verify_exheader(&exheader, &header, &meta)?;

        Ok(Kct { header, meta, exheader })
    }

    /// Byte offset where the pre-compressed `.code` payload begins.
    pub fn code_offset(&self) -> u64 {
        HEADER_BYTES as u64 + u64::from(self.header.meta_len) + u64::from(self.header.exheader_sci_size)
    }

    /// Exact total file size required by the header.
    pub fn total_bytes(&self) -> u64 {
        self.code_offset() + u64::from(self.header.code_blz_size)
    }

    /// The verified normalized 2,048-byte ExHeader template.
    pub fn exheader(&self) -> &[u8; EXHEADER_BYTES] {
        &self.exheader
    }

    pub fn is_new_3ds_only(&self) -> bool {
        self.header.flags & FLAG_NEW_3DS_ONLY != 0
    }

    pub fn uses_svchax(&self) -> bool {
        self.header.flags & FLAG_USES_SVCHAX != 0
    }

    pub fn uses_extended_mem(&self) -> bool {
        self.header.flags & FLAG_EXTENDED_MEM_80MB != 0
    }

    /// Streams `.code` in 64 KiB chunks to verify SHA-256.
    #[optimize(size)]
    pub fn verify_code_sha256(&self, file: &mut dyn FileRead) -> io::Result<()> {
        let mut buffer = vec![0u8; STREAM_BUFFER_BYTES];
        let mut sha = Sha256::new();
        let mut offset = self.code_offset();
        let mut remaining = u64::from(self.header.code_blz_size);
        while remaining > 0 {
            let want = usize::try_from(remaining).map_or(buffer.len(), |left| left.min(buffer.len()));
            read_exact_at(file, offset, &mut buffer[..want])?;
            sha.update(&buffer[..want]);
            offset += want as u64;
            remaining -= want as u64;
        }
        if sha.finalize().as_slice() != self.header.code_sha256 {
            return Err(Failure::HashMismatch.invalid());
        }
        Ok(())
    }

    /// Returns a boxed ExHeader patched with per-game identity fields.
    #[optimize(size)]
    pub fn patch_exheader(&self, title_id: u64, process_name: &[u8; 8]) -> Box<[u8; EXHEADER_BYTES]> {
        let mut patched = self.exheader.clone();
        let id_bytes = title_id.to_le_bytes();
        patched[EXHDR_NAME_AT..EXHDR_NAME_AT + 8].copy_from_slice(process_name);
        patched[EXHDR_JUMP_ID_AT..EXHDR_JUMP_ID_AT + 8].copy_from_slice(&id_bytes);
        patched[EXHDR_ACI_PROGRAM_ID_AT..EXHDR_ACI_PROGRAM_ID_AT + 8].copy_from_slice(&id_bytes);
        patched[EXHDR_ACDESC_PROGRAM_ID_AT..EXHDR_ACDESC_PROGRAM_ID_AT + 8].copy_from_slice(&id_bytes);
        patched
    }
}

#[cfg(test)]
pub(crate) mod tests;
