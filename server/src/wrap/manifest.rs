//! Signed `cores.index.tsv` manifest parser and verifier.

use std::io;

use super::kct::{
    EXHEADER_BYTES, FLAG_BLZ_COMPRESSED, FLAG_HAS_EXHEADER_ACDESC, FLAG_NEW_3DS_ONLY, HEADER_BYTES, KNOWN_FLAGS, Kct,
    MAX_CODE_BLZ_BYTES, MAX_CODE_RAW_BYTES, META_MAX_BYTES, META_MIN_BYTES, is_valid_key, is_valid_license,
    is_valid_rev, parse_hex32, parse_systems,
};
use crate::failure::Failure;
use crate::signature;

pub const SCHEMA_VERSION: u32 = 1;
pub const HEADER: &str = "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcore_ver\tflags\textra";
const COLUMNS: usize = 8;
const REQUIRED_FLAGS: u32 = FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC;

/// Parsed `cores.index.tsv` manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub schema_version: u32,
    pub signed_at: u64,
    pub ra_rev: String,
    pub patches_sha256: Option<[u8; 32]>,
    pub cores: Vec<CoreEntry>,
}

/// One `core` row from `cores.index.tsv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreEntry {
    pub key: String,
    pub kct_sha256: [u8; 32],
    pub raw_bytes: u32,
    pub packed_bytes: u64,
    pub core_ver: u16,
    pub flags: u32,
    pub path: String,
    pub code_blz_bytes: u32,
    pub code_sha256: [u8; 32],
    pub exheader_sha256: [u8; 32],
    pub ra_rev: String,
    pub core_rev: String,
    pub license: String,
    pub o3ds_ok: bool,
    pub systems: Vec<String>,
}

fn unreadable() -> io::Error {
    Failure::PublishedUnreadable.invalid()
}

fn parse_decimal<T: std::str::FromStr>(text: &str) -> io::Result<T> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(unreadable());
    }
    text.parse().map_err(|_| unreadable())
}

fn parse_flags(text: &str) -> io::Result<u32> {
    let parsed = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) if !hex.is_empty() && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
            u32::from_str_radix(hex, 16).map_err(|_| unreadable())?
        }
        Some(_) => return Err(unreadable()),
        None => parse_decimal(text)?,
    };
    if (parsed & !KNOWN_FLAGS) != 0 || (parsed & REQUIRED_FLAGS) != REQUIRED_FLAGS {
        return Err(unreadable());
    }
    Ok(parsed)
}

fn is_safe_kct_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".kct") else {
        return false;
    };
    !stem.is_empty()
        && !stem.starts_with('.')
        && !name.contains("..")
        && stem.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
}

#[derive(Default)]
struct Extra {
    path: Option<String>,
    code_blz_bytes: Option<u32>,
    code_sha256: Option<[u8; 32]>,
    exheader_sha256: Option<[u8; 32]>,
    ra_rev: Option<String>,
    core_rev: Option<String>,
    license: Option<String>,
    o3ds_ok: Option<bool>,
    systems: Option<Vec<String>>,
}

fn set_once<T>(slot: &mut Option<T>, value: T) -> io::Result<()> {
    if slot.is_some() {
        return Err(unreadable());
    }
    *slot = Some(value);
    Ok(())
}

#[inline(never)]
fn parse_extra(text: &str) -> io::Result<Extra> {
    if text.is_empty() {
        return Err(unreadable());
    }
    let mut extra = Extra::default();
    for pair in text.split(';') {
        let (key, value) = pair.split_once('=').ok_or_else(unreadable)?;
        match key {
            "path" if is_safe_kct_name(value) => set_once(&mut extra.path, value.to_string())?,
            "code_blz_bytes" => {
                let bytes: u32 = parse_decimal(value)?;
                if !(1..=MAX_CODE_BLZ_BYTES).contains(&bytes) {
                    return Err(unreadable());
                }
                set_once(&mut extra.code_blz_bytes, bytes)?;
            }
            "code_sha256" => set_once(&mut extra.code_sha256, parse_hex32(value).map_err(|_| unreadable())?)?,
            "exheader_sha256" => {
                set_once(&mut extra.exheader_sha256, parse_hex32(value).map_err(|_| unreadable())?)?;
            }
            "ra_rev" if is_valid_rev(value) => set_once(&mut extra.ra_rev, value.to_string())?,
            "core_rev" if is_valid_rev(value) => set_once(&mut extra.core_rev, value.to_string())?,
            "license" if is_valid_license(value) => set_once(&mut extra.license, value.to_string())?,
            "o3ds_ok" if matches!(value, "0" | "1") => set_once(&mut extra.o3ds_ok, value == "1")?,
            "systems" => set_once(&mut extra.systems, parse_systems(value).map_err(|_| unreadable())?)?,
            _ => return Err(unreadable()),
        }
    }
    Ok(extra)
}

#[inline(never)]
fn parse_core_row(cols: &[&str; COLUMNS]) -> io::Result<CoreEntry> {
    let key = cols[1];
    if !is_valid_key(key) {
        return Err(unreadable());
    }
    let kct_sha256 = parse_hex32(cols[2]).map_err(|_| unreadable())?;
    let raw_bytes: u32 = parse_decimal(cols[3])?;
    let packed_bytes: u64 = parse_decimal(cols[4])?;
    let core_ver: u16 = parse_decimal(cols[5])?;
    let flags = parse_flags(cols[6])?;
    if !(1..=MAX_CODE_RAW_BYTES).contains(&raw_bytes) || core_ver == 0 {
        return Err(unreadable());
    }
    let extra = parse_extra(cols[7])?;
    let code_blz_bytes = extra.code_blz_bytes.ok_or_else(unreadable)?;
    let min_packed = (HEADER_BYTES + META_MIN_BYTES + EXHEADER_BYTES) as u64 + u64::from(code_blz_bytes);
    let max_packed = (HEADER_BYTES + META_MAX_BYTES + EXHEADER_BYTES) as u64 + u64::from(code_blz_bytes);
    if !(min_packed..=max_packed).contains(&packed_bytes) {
        return Err(unreadable());
    }
    let o3ds_ok = extra.o3ds_ok.ok_or_else(unreadable)?;
    let new_3ds_only = flags & FLAG_NEW_3DS_ONLY != 0;
    if o3ds_ok == new_3ds_only {
        return Err(unreadable());
    }
    Ok(CoreEntry {
        key: key.to_string(),
        kct_sha256,
        raw_bytes,
        packed_bytes,
        core_ver,
        flags,
        path: extra.path.ok_or_else(unreadable)?,
        code_blz_bytes,
        code_sha256: extra.code_sha256.ok_or_else(unreadable)?,
        exheader_sha256: extra.exheader_sha256.ok_or_else(unreadable)?,
        ra_rev: extra.ra_rev.ok_or_else(unreadable)?,
        core_rev: extra.core_rev.ok_or_else(unreadable)?,
        license: extra.license.ok_or_else(unreadable)?,
        o3ds_ok,
        systems: extra.systems.ok_or_else(unreadable)?,
    })
}

#[inline(never)]
fn push_core_row(cores: &mut Vec<CoreEntry>, cols: &[&str; COLUMNS]) -> io::Result<()> {
    let entry = parse_core_row(cols)?;
    if cores.last().is_some_and(|prev| prev.key >= entry.key) {
        return Err(unreadable());
    }
    cores.push(entry);
    Ok(())
}

fn parse_patches(extra: &str) -> io::Result<Option<[u8; 32]>> {
    if extra.is_empty() {
        return Ok(None);
    }
    let mut patches = None;
    for pair in extra.split(';') {
        let (key, value) = pair.split_once('=').ok_or_else(unreadable)?;
        if key != "patches" {
            return Err(unreadable());
        }
        set_once(&mut patches, parse_hex32(value).map_err(|_| unreadable())?)?;
    }
    Ok(patches)
}

#[derive(Default)]
struct MetaRows {
    schema_version: Option<u32>,
    signed_at: Option<u64>,
    ra_rev: Option<String>,
    patches_sha256: Option<[u8; 32]>,
}

impl MetaRows {
    #[inline(never)]
    fn push(&mut self, cols: &[&str; COLUMNS]) -> io::Result<()> {
        if cols[3] != "0" || cols[4] != "0" || cols[5] != "0" || cols[6] != "0" {
            return Err(unreadable());
        }
        match cols[1] {
            "schema_version" => {
                let version: u32 = parse_decimal(cols[2])?;
                if version != SCHEMA_VERSION || !cols[7].is_empty() {
                    return Err(unreadable());
                }
                set_once(&mut self.schema_version, version)
            }
            "signed_at" => {
                let stamp: u64 = parse_decimal(cols[2])?;
                if stamp == 0 || !cols[7].is_empty() {
                    return Err(unreadable());
                }
                set_once(&mut self.signed_at, stamp)
            }
            "ra_rev" => {
                if !is_valid_rev(cols[2]) {
                    return Err(unreadable());
                }
                set_once(&mut self.ra_rev, cols[2].to_string())?;
                if let Some(hash) = parse_patches(cols[7])? {
                    set_once(&mut self.patches_sha256, hash)?;
                }
                Ok(())
            }
            _ => Err(unreadable()),
        }
    }
}

impl Manifest {
    /// Verifies the detached Ed25519 signature, then parses the TSV.
    pub fn parse_signed(key: &signature::Key, bytes: &[u8], sig: &[u8]) -> io::Result<Manifest> {
        if !key.has_signed(bytes, sig) {
            return Err(Failure::PublishedSignatureWrong.invalid());
        }
        let text = std::str::from_utf8(bytes).map_err(|_| unreadable())?;
        Manifest::parse(text)
    }

    /// Parses an unsigned or already-verified `cores.index.tsv` string.
    pub fn parse(text: &str) -> io::Result<Manifest> {
        if text.contains('\r') || text.contains('\0') {
            return Err(unreadable());
        }
        let body = text.strip_suffix('\n').unwrap_or(text);
        let mut lines = body.split('\n');
        if lines.next() != Some(HEADER) {
            return Err(unreadable());
        }
        let mut meta = MetaRows::default();
        let mut cores: Vec<CoreEntry> = Vec::new();
        for line in lines {
            let parts: Vec<&str> = line.split('\t').collect();
            let cols: [&str; COLUMNS] = parts.try_into().map_err(|_| unreadable())?;
            match cols[0] {
                "meta" => meta.push(&cols)?,
                "core" => push_core_row(&mut cores, &cols)?,
                _ => return Err(unreadable()),
            }
        }
        Ok(Manifest {
            schema_version: meta.schema_version.ok_or_else(unreadable)?,
            signed_at: meta.signed_at.ok_or_else(unreadable)?,
            ra_rev: meta.ra_rev.ok_or_else(unreadable)?,
            patches_sha256: meta.patches_sha256,
            cores,
        })
    }

    pub fn core(&self, key: &str) -> Option<&CoreEntry> {
        self.cores.iter().find(|entry| entry.key == key)
    }

    pub fn cores_for_system(&self, system: &str) -> Vec<&CoreEntry> {
        self.cores.iter().filter(|entry| entry.systems.iter().any(|item| item == system)).collect()
    }
}

impl CoreEntry {
    /// Verifies that a parsed `Kct` matches this signed row.
    pub fn verify_kct(&self, kct: &Kct, kct_sha256: &[u8; 32]) -> io::Result<()> {
        let same_hashes = self.kct_sha256 == *kct_sha256
            && self.code_sha256 == kct.header.code_sha256
            && self.exheader_sha256 == kct.header.exheader_sha256;
        let same_fields = self.key == kct.meta.core
            && self.raw_bytes == kct.header.code_raw_size
            && self.packed_bytes == kct.total_bytes()
            && self.core_ver == kct.header.core_ver
            && self.flags == kct.header.flags
            && self.code_blz_bytes == kct.header.code_blz_size
            && self.ra_rev == kct.meta.ra_rev
            && self.core_rev == kct.meta.core_rev
            && self.license == kct.meta.license
            && self.systems == kct.meta.systems;
        if !same_hashes || !same_fields {
            return Err(Failure::HashMismatch.invalid());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
