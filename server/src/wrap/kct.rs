//! Fail-closed `KCT1` core template container reader and verifier.

use std::io;

use sha2::{Digest, Sha256};

use crate::bytes::{u16_le, u32_le};
use crate::card::read_exact_at;
use crate::failure::Failure;
use crate::platform::FileRead;

pub const MAGIC: &[u8; 4] = b"KCT1";
pub const FORMAT_VERSION: u16 = 1;
pub const HEADER_BYTES: usize = 96;
pub const META_MIN_BYTES: usize = 1;
pub const META_MAX_BYTES: usize = 4096;
pub const EXHEADER_BYTES: usize = 2048;
pub const EXHEADER_SCI_BYTES: usize = 1024;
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
const EXHDR_JUMP_ID_AT: usize = 0x1C8;
const EXHDR_ACI_PROGRAM_ID_AT: usize = 0x200;
const EXHDR_ACI_SAC_AT: usize = 0x250;
const EXHDR_ACDESC_PROGRAM_ID_AT: usize = 0x600;
const EXHDR_ACDESC_SAC_AT: usize = 0x650;
const SAC_SLOTS: usize = 34;
const SAC_SLOT_BYTES: usize = 8;
const SAC_BYTES: usize = SAC_SLOTS * SAC_SLOT_BYTES;
const REQUIRED_SERVICE: &str = "ps:ps";
const FORBIDDEN_SERVICE: &str = "am:net";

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

fn parse_header(raw: &[u8; HEADER_BYTES]) -> io::Result<Header> {
    if &raw[0..4] != MAGIC {
        return Err(invalid());
    }
    let format_version = u16_le(raw, 0x04).ok_or_else(invalid)?;
    let core_ver = u16_le(raw, 0x06).ok_or_else(invalid)?;
    let flags = u32_le(raw, 0x08).ok_or_else(invalid)?;
    let code_raw_size = u32_le(raw, 0x0C).ok_or_else(invalid)?;
    let code_blz_size = u32_le(raw, 0x10).ok_or_else(invalid)?;
    let exheader_sci_size = u32_le(raw, 0x14).ok_or_else(invalid)?;
    let meta_len = u32_le(raw, 0x18).ok_or_else(invalid)?;
    let reserved = u32_le(raw, 0x1C).ok_or_else(invalid)?;

    let valid_flags = (flags & !KNOWN_FLAGS) == 0 && (flags & REQUIRED_FLAGS) == REQUIRED_FLAGS;
    let valid_sizes = code_raw_size > 0
        && code_blz_size > 0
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

fn parse_sac_list(text: &str) -> io::Result<Vec<String>> {
    if text.is_empty() {
        return Err(invalid());
    }
    let mut out: Vec<String> = Vec::new();
    let mut prev: Option<&str> = None;
    for part in text.split(',') {
        let valid_chars =
            !part.is_empty() && part.len() <= SAC_SLOT_BYTES && part.bytes().all(|byte| (0x21..=0x7E).contains(&byte));
        if !valid_chars || prev.is_some_and(|before| before >= part) {
            return Err(invalid());
        }
        prev = Some(part);
        out.push(part.to_string());
    }
    Ok(out)
}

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
            "core" if is_valid_key(value) => core = Some(value.to_string()),
            "core_rev" if is_valid_rev(value) => core_rev = Some(value.to_string()),
            "core_ver" => {
                let parsed: u16 = value.parse().map_err(|_| invalid())?;
                if parsed != expected_ver || parsed.to_string() != value {
                    return Err(invalid());
                }
                core_ver = Some(parsed);
            }
            "license" if is_valid_license(value) => license = Some(value.to_string()),
            "ra_rev" if is_valid_rev(value) => ra_rev = Some(value.to_string()),
            "sac_services" => sac_services = Some(parse_sac_list(value)?),
            "systems" => systems = Some(parse_systems(value)?),
            "core" | "core_rev" | "license" | "ra_rev" => return Err(invalid()),
            _ => {}
        }
    }

    Ok(Metadata {
        core: core.ok_or_else(invalid)?,
        core_rev: core_rev.ok_or_else(invalid)?,
        core_ver: core_ver.ok_or_else(invalid)?,
        license: license.ok_or_else(invalid)?,
        ra_rev: ra_rev.ok_or_else(invalid)?,
        sac_services: sac_services.ok_or_else(invalid)?,
        systems: systems.ok_or_else(invalid)?,
    })
}

/// Extracts and validates sorted service names from a SAC table.
fn extract_sac_services(table: &[u8]) -> io::Result<Vec<String>> {
    if table.len() != SAC_BYTES {
        return Err(invalid());
    }
    let mut services = Vec::new();
    for slot in table.as_chunks::<SAC_SLOT_BYTES>().0 {
        if slot.iter().all(|byte| *byte == 0) {
            continue;
        }
        let end = slot.iter().position(|byte| *byte == 0).unwrap_or(SAC_SLOT_BYTES);
        if end == 0 || !slot[end..].iter().all(|byte| *byte == 0) {
            return Err(invalid());
        }
        if !slot[..end].iter().all(|byte| (0x21..=0x7E).contains(byte)) {
            return Err(invalid());
        }
        let name = std::str::from_utf8(&slot[..end]).map_err(|_| invalid())?;
        services.push(name.to_string());
    }
    services.sort();
    services.dedup();
    Ok(services)
}

fn verify_sac_table(table: &[u8], expected: &[String]) -> io::Result<()> {
    let services = extract_sac_services(table)?;
    let has_ps = services.iter().any(|name| name == REQUIRED_SERVICE);
    let has_am_net = services.iter().any(|name| name == FORBIDDEN_SERVICE);
    if !has_ps || has_am_net || services != expected {
        return Err(invalid());
    }
    Ok(())
}

fn verify_exheader(exheader: &[u8; EXHEADER_BYTES], header: &Header, meta: &Metadata) -> io::Result<()> {
    if Sha256::digest(exheader).as_slice() != header.exheader_sha256 {
        return Err(Failure::HashMismatch.invalid());
    }
    let sci_compressed = exheader[EXHDR_SCI_FLAGS_AT] & SCI_FLAG_COMPRESSED != 0;
    let hdr_compressed = header.flags & FLAG_BLZ_COMPRESSED != 0;
    if sci_compressed != hdr_compressed {
        return Err(invalid());
    }
    verify_sac_table(&exheader[EXHDR_ACI_SAC_AT..EXHDR_ACI_SAC_AT + SAC_BYTES], &meta.sac_services)?;
    verify_sac_table(&exheader[EXHDR_ACDESC_SAC_AT..EXHDR_ACDESC_SAC_AT + SAC_BYTES], &meta.sac_services)?;
    Ok(())
}

impl Kct {
    /// Reads and verifies header, metadata, length, and ExHeader.
    pub fn read_from(file: &mut dyn FileRead) -> io::Result<Kct> {
        let mut raw_header = [0u8; HEADER_BYTES];
        read_exact_at(file, 0, &mut raw_header)?;
        let header = parse_header(&raw_header)?;

        let total = HEADER_BYTES as u64
            + u64::from(header.meta_len)
            + u64::from(header.exheader_sci_size)
            + u64::from(header.code_blz_size);
        if file.size() != total {
            return Err(invalid());
        }

        let mut raw_meta = vec![0u8; header.meta_len as usize];
        read_exact_at(file, HEADER_BYTES as u64, &mut raw_meta)?;
        let meta = parse_metadata(&raw_meta, header.core_ver)?;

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
