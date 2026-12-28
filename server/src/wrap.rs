//! On-console Way A core template reader and CIA assembler.

pub mod banner;
pub mod cia;
pub mod kct;
pub mod manifest;
pub mod romfs;
pub mod smdh;

use std::collections::HashSet;
use std::hash::BuildHasher;

use sha2::{Digest, Sha256};

use crate::bytes::{c_str, u32_le};
use crate::platform::Media;
use crate::title_id;

/// Lowest Title ID reserved for generated game wrappers.
pub const TITLE_ID_MIN: u64 = 0x0004_0000_0F00_0000;
/// Highest Title ID reserved for generated game wrappers.
pub const TITLE_ID_MAX: u64 = 0x0004_0000_0F7F_FFFF;
const TITLE_ID_SPACE: u32 = 0x0080_0000;
const TITLE_ID_MASK: u32 = 0x007F_FFFF;
const PRODUCT_PREFIX: &[u8; 6] = b"CTR-H-";
const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

/// Whether `id` lies in the safe wrapper range.
pub fn is_safe_title_id(id: u64) -> bool {
    (TITLE_ID_MIN..=TITLE_ID_MAX).contains(&id)
        && id != title_id::OWN
        && title_id::media_for(id) == Media::Sd
        && !title_id::is_system(id)
        && title_id::is_launchable(id)
}

/// Allocates a deterministic unused Title ID using `is_taken`.
pub fn allocate_title_id_with(core: &str, rom_path: &str, is_taken: impl Fn(u64) -> bool) -> Option<u64> {
    let mut sha = Sha256::new();
    sha.update(core.as_bytes());
    sha.update([0]);
    sha.update(rom_path.to_ascii_lowercase().as_bytes());
    let digest = sha.finalize();
    let start = u32_le(&digest, 0).unwrap_or(0) & TITLE_ID_MASK;
    for step in 0..TITLE_ID_SPACE {
        let offset = start.wrapping_add(step) & TITLE_ID_MASK;
        let candidate = TITLE_ID_MIN | u64::from(offset);
        if is_safe_title_id(candidate) && !is_taken(candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Allocates a deterministic Title ID outside `occupied`.
pub fn allocate_title_id<S: BuildHasher>(core: &str, rom_path: &str, occupied: &HashSet<u64, S>) -> Option<u64> {
    allocate_title_id_with(core, rom_path, |id| occupied.contains(&id))
}

/// Two uppercase ASCII characters naming `core`.
fn core_tag(core: &str) -> [u8; 2] {
    let mut chars = core.bytes().filter(u8::is_ascii_alphanumeric).map(|byte| byte.to_ascii_uppercase());
    match (chars.next(), chars.next()) {
        (Some(first), Some(second)) => [first, second],
        (Some(first), None) => [first, b'K'],
        (None, _) => *b"KW",
    }
}

/// Formats an 8-byte ASCII process name for ExHeader.
pub fn process_name(core: &str, title_id: u64) -> [u8; 8] {
    let tag = core_tag(core);
    let unique = (title_id as u32) & TITLE_ID_MASK;
    let mut out = [0u8; 8];
    out[0] = tag[0];
    out[1] = tag[1];
    for i in 0..6 {
        let nibble = ((unique >> (20 - i * 4)) & 0xF) as usize;
        out[2 + i] = HEX_UPPER[nibble];
    }
    out
}

/// Formats a 16-byte NUL-padded `CTR-H-...` NCCH product code.
pub fn product_code(core: &str, title_id: u64) -> [u8; 16] {
    let mut out = [0u8; 16];
    out[..6].copy_from_slice(PRODUCT_PREFIX);
    out[6..14].copy_from_slice(&process_name(core, title_id));
    out
}

/// The ASCII product code without trailing NUL padding.
pub fn product_code_str(code: &[u8; 16]) -> &str {
    std::str::from_utf8(c_str(code)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocates_deterministic_safe_ids_skipping_occupied_and_system_slots() {
        let empty = HashSet::new();
        let first = allocate_title_id("gambatte", "/roms/gb/Starlight Harbor.gb", &empty).unwrap();
        let again = allocate_title_id("gambatte", "/roms/gb/Starlight Harbor.gb", &empty).unwrap();
        let folded = allocate_title_id("gambatte", "/ROMS/GB/starlight harbor.GB", &empty).unwrap();
        assert_eq!(first, again);
        assert_eq!(first, folded);
        assert!(is_safe_title_id(first));
        assert_eq!(title_id::media_for(first), Media::Sd);
        assert!(title_id::is_launchable(first) && !title_id::is_system(first));

        let taken = HashSet::from([first]);
        let next = allocate_title_id("gambatte", "/roms/gb/Starlight Harbor.gb", &taken).unwrap();
        assert_ne!(next, first);
        assert!(is_safe_title_id(next));

        assert!(!is_safe_title_id(title_id::OWN));
        assert!(!is_safe_title_id(TITLE_ID_MIN | 0x02));
        assert!(!is_safe_title_id(TITLE_ID_MIN - 1));
        assert!(!is_safe_title_id(TITLE_ID_MAX + 1));
    }

    #[test]
    fn formats_process_name_and_product_code_from_core_and_id() {
        let id = 0x0004_0000_0F12_3456;
        assert_eq!(&process_name("gambatte", id), b"GA123456");
        assert_eq!(&process_name("x", id), b"XK123456");
        assert_eq!(&process_name("___", id), b"KW123456");
        let code = product_code("gambatte", id);
        assert_eq!(product_code_str(&code), "CTR-H-GA123456");
        assert_eq!(&code[14..], &[0, 0]);
    }
}
