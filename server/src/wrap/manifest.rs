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

#[inline(never)]
#[optimize(size)]
fn unreadable() -> io::Error {
    Failure::PublishedUnreadable.invalid()
}

#[inline(never)]
#[optimize(size)]
fn parse_u64(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

#[inline(never)]
#[optimize(size)]
fn parse_flags(text: &str) -> Option<u32> {
    let parsed = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) if !hex.is_empty() && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
            u32::from_str_radix(hex, 16).ok()?
        }
        Some(_) => return None,
        None => u32::try_from(parse_u64(text)?).ok()?,
    };
    if (parsed & !KNOWN_FLAGS) != 0 || (parsed & REQUIRED_FLAGS) != REQUIRED_FLAGS {
        return None;
    }
    Some(parsed)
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

fn set_once<T>(slot: &mut Option<T>, value: T) -> Option<()> {
    if slot.is_some() {
        return None;
    }
    *slot = Some(value);
    Some(())
}

#[inline(never)]
#[optimize(size)]
fn parse_extra(text: &str) -> Option<Extra> {
    if text.is_empty() {
        return None;
    }
    let mut extra = Extra::default();
    for pair in text.split(';') {
        let (key, value) = pair.split_once('=')?;
        match key {
            "path" if is_safe_kct_name(value) => set_once(&mut extra.path, value.to_string())?,
            "code_blz_bytes" => {
                let bytes = u32::try_from(parse_u64(value)?).ok()?;
                if !(1..=MAX_CODE_BLZ_BYTES).contains(&bytes) {
                    return None;
                }
                set_once(&mut extra.code_blz_bytes, bytes)?;
            }
            "code_sha256" => set_once(&mut extra.code_sha256, parse_hex32(value)?)?,
            "exheader_sha256" => set_once(&mut extra.exheader_sha256, parse_hex32(value)?)?,
            "ra_rev" if is_valid_rev(value) => set_once(&mut extra.ra_rev, value.to_string())?,
            "core_rev" if is_valid_rev(value) => set_once(&mut extra.core_rev, value.to_string())?,
            "license" if is_valid_license(value) => set_once(&mut extra.license, value.to_string())?,
            "o3ds_ok" if matches!(value, "0" | "1") => set_once(&mut extra.o3ds_ok, value == "1")?,
            "systems" => set_once(&mut extra.systems, parse_systems(value)?)?,
            _ => return None,
        }
    }
    Some(extra)
}

#[inline(never)]
#[optimize(size)]
fn parse_core_row(cols: &[&str; COLUMNS]) -> Option<CoreEntry> {
    let key = cols[1];
    if !is_valid_key(key) {
        return None;
    }
    let kct_sha256 = parse_hex32(cols[2])?;
    let raw_bytes = u32::try_from(parse_u64(cols[3])?).ok()?;
    let packed_bytes = parse_u64(cols[4])?;
    let core_ver = u16::try_from(parse_u64(cols[5])?).ok()?;
    let flags = parse_flags(cols[6])?;
    if !(1..=MAX_CODE_RAW_BYTES).contains(&raw_bytes) || core_ver == 0 {
        return None;
    }
    let extra = parse_extra(cols[7])?;
    let code_blz_bytes = extra.code_blz_bytes?;
    let min_packed = (HEADER_BYTES + META_MIN_BYTES + EXHEADER_BYTES) as u64 + u64::from(code_blz_bytes);
    let max_packed = (HEADER_BYTES + META_MAX_BYTES + EXHEADER_BYTES) as u64 + u64::from(code_blz_bytes);
    if !(min_packed..=max_packed).contains(&packed_bytes) {
        return None;
    }
    let o3ds_ok = extra.o3ds_ok?;
    if o3ds_ok == (flags & FLAG_NEW_3DS_ONLY != 0) {
        return None;
    }
    Some(CoreEntry {
        key: key.to_string(),
        kct_sha256,
        raw_bytes,
        packed_bytes,
        core_ver,
        flags,
        path: extra.path?,
        code_blz_bytes,
        code_sha256: extra.code_sha256?,
        exheader_sha256: extra.exheader_sha256?,
        ra_rev: extra.ra_rev?,
        core_rev: extra.core_rev?,
        license: extra.license?,
        o3ds_ok,
        systems: extra.systems?,
    })
}

#[inline(never)]
#[optimize(size)]
fn push_core_row(cores: &mut Vec<CoreEntry>, cols: &[&str; COLUMNS]) -> Option<()> {
    let entry = parse_core_row(cols)?;
    if cores.last().is_some_and(|prev| prev.key >= entry.key) {
        return None;
    }
    cores.push(entry);
    Some(())
}

#[optimize(size)]
fn parse_patches(extra: &str, out: &mut Option<[u8; 32]>) -> Option<()> {
    if extra.is_empty() {
        return Some(());
    }
    for pair in extra.split(';') {
        let (key, value) = pair.split_once('=')?;
        if key != "patches" {
            return None;
        }
        set_once(out, parse_hex32(value)?)?;
    }
    Some(())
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
    #[optimize(size)]
    fn push(&mut self, cols: &[&str; COLUMNS]) -> Option<()> {
        if cols[3] != "0" || cols[4] != "0" || cols[5] != "0" || cols[6] != "0" {
            return None;
        }
        match cols[1] {
            "schema_version" => {
                let version = u32::try_from(parse_u64(cols[2])?).ok()?;
                if version != SCHEMA_VERSION || !cols[7].is_empty() {
                    return None;
                }
                set_once(&mut self.schema_version, version)
            }
            "signed_at" => {
                let stamp = parse_u64(cols[2])?;
                if stamp == 0 || !cols[7].is_empty() {
                    return None;
                }
                set_once(&mut self.signed_at, stamp)
            }
            "ra_rev" => {
                if !is_valid_rev(cols[2]) {
                    return None;
                }
                set_once(&mut self.ra_rev, cols[2].to_string())?;
                parse_patches(cols[7], &mut self.patches_sha256)
            }
            _ => None,
        }
    }
}

#[inline(never)]
#[optimize(size)]
fn parse_manifest_opt(text: &str) -> Option<Manifest> {
    if text.contains('\r') || text.contains('\0') {
        return None;
    }
    let body = text.strip_suffix('\n').unwrap_or(text);
    let mut lines = body.split('\n');
    if lines.next() != Some(HEADER) {
        return None;
    }
    let mut meta = MetaRows::default();
    let mut cores: Vec<CoreEntry> = Vec::new();
    for line in lines {
        let mut cols = [""; COLUMNS];
        let mut split = line.split('\t');
        for slot in &mut cols {
            *slot = split.next()?;
        }
        if split.next().is_some() {
            return None;
        }
        match cols[0] {
            "meta" => meta.push(&cols)?,
            "core" => push_core_row(&mut cores, &cols)?,
            _ => return None,
        }
    }
    Some(Manifest {
        schema_version: meta.schema_version?,
        signed_at: meta.signed_at?,
        ra_rev: meta.ra_rev?,
        patches_sha256: meta.patches_sha256,
        cores,
    })
}

impl Manifest {
    /// Verifies the detached Ed25519 signature, then parses the TSV.
    #[optimize(size)]
    pub fn parse_signed(key: &signature::Key, bytes: &[u8], sig: &[u8]) -> io::Result<Manifest> {
        if !key.has_signed(bytes, sig) {
            return Err(Failure::PublishedSignatureWrong.invalid());
        }
        let text = std::str::from_utf8(bytes).map_err(|_| unreadable())?;
        Manifest::parse(text)
    }

    /// Parses an unsigned or already-verified `cores.index.tsv` string.
    #[optimize(size)]
    pub fn parse(text: &str) -> io::Result<Manifest> {
        parse_manifest_opt(text).ok_or_else(unreadable)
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
    #[optimize(size)]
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
