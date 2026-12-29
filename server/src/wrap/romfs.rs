//! Deterministic IVFC Level 0-3 RomFS builder for game wrappers.

use std::io;

use sha2::{Digest, Sha256};

use super::kct::{is_valid_key, is_valid_rev};
use crate::bytes::u32_le;
use crate::failure::Failure;
use crate::paths;

pub const BLOCK_SIZE: usize = 0x1000;
/// Maximum rewritten `sdmc:/...` path length in RetroArch.
pub const MAX_REWRITTEN_PATH_BYTES: usize = 511;
const SD_PREFIX: &str = "sd:";
const SDMC_PREFIX: &str = "sdmc:";
/// Maximum canonical `/...` SD path length allowed in `path.txt`.
pub const MAX_SD_PATH_BYTES: usize = MAX_REWRITTEN_PATH_BYTES - SDMC_PREFIX.len();

const BLOCK_LOG2: u32 = 12;
const MEDIA_UNIT: usize = 0x200;
const IVFC_MAGIC: &[u8; 4] = b"IVFC";
const IVFC_ID: u32 = 0x0001_0000;
const IVFC_HEADER_BYTES: usize = 0x5C;
const MASTER_HASH_AT: usize = 0x60;
const SHA256_BYTES: usize = 32;
const ROMFS_HEADER_BYTES: usize = 0x28;
const DIR_ENTRY_BYTES: usize = 0x18;
const FILE_ENTRY_BYTES: usize = 0x20;
const UNUSED_ENTRY: u32 = u32::MAX;
const HASH_SEED: u32 = 123_456_789;
const SHORT_REV_LEN: usize = 7;

/// Built IVFC RomFS partition ready for an NCCH image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RomFsImage {
    pub bytes: Vec<u8>,
    pub hash_region_bytes: u32,
    pub data_offset: usize,
}

#[inline(never)]
#[optimize(size)]
fn invalid() -> io::Error {
    Failure::InvalidData.invalid()
}

fn align_up(value: usize, align: usize) -> Option<usize> {
    value.checked_next_multiple_of(align)
}

fn to_u32(value: usize) -> Option<u32> {
    u32::try_from(value).ok()
}

/// Validates an SD path and formats `/path.txt` (`sd:/...\n`).
#[optimize(size)]
pub fn format_path_txt(rom_path: &str) -> io::Result<String> {
    if !rom_path.starts_with('/') || rom_path == "/" || rom_path.contains(['\0', '\r', '\n']) {
        return Err(Failure::InvalidPath.invalid());
    }
    let normalized = paths::normalize(rom_path).ok_or_else(|| Failure::InvalidPath.invalid())?;
    if normalized != rom_path {
        return Err(Failure::InvalidPath.invalid());
    }
    if SDMC_PREFIX.len() + rom_path.len() > MAX_REWRITTEN_PATH_BYTES {
        return Err(Failure::PathTooLong.invalid());
    }
    let mut out = String::with_capacity(SD_PREFIX.len() + rom_path.len() + 1);
    out.push_str(SD_PREFIX);
    out.push_str(rom_path);
    out.push('\n');
    Ok(out)
}

/// Formats `/kgb-core.txt` metadata for core wrapper updates.
#[optimize(size)]
pub fn format_kgb_core_txt(core: &str, core_ver: u16, ra_rev: &str, core_rev: &str) -> io::Result<String> {
    if !is_valid_key(core) || core_ver == 0 || !is_valid_rev(ra_rev) || !is_valid_rev(core_rev) {
        return Err(Failure::InvalidData.invalid());
    }
    let ra_short = &ra_rev[..SHORT_REV_LEN];
    let core_short = &core_rev[..SHORT_REV_LEN];
    Ok(format!("schema=1\ncore={core}\ncore_ver={core_ver}\nra={ra_short}\ncore_rev={core_short}\nmode=own\n"))
}

/// Hash bucket count matching Nintendo 3DS `makerom`.
fn hash_bucket_count(entries: usize) -> usize {
    if entries < 3 {
        return 3;
    }
    if entries < 19 {
        return entries | 1;
    }
    let mut count = entries;
    while [2, 3, 5, 7, 11, 13, 17].iter().any(|prime| count.is_multiple_of(*prime)) {
        count += 1;
    }
    count
}

/// RomFS UTF-16 path hash matching Nintendo 3DS `fs:USER`.
#[optimize(size)]
fn path_hash_str(parent: u32, name: &str) -> u32 {
    let mut hash = parent ^ HASH_SEED;
    for unit in name.encode_utf16() {
        hash = hash.rotate_right(5) ^ u32::from(unit);
    }
    hash
}

fn put_u32(buf: &mut [u8], at: usize, value: u32) {
    buf[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(buf: &mut [u8], at: usize, value: u64) {
    buf[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

/// Builds Level 3 RomFS payload containing root-level sorted `files`.
#[inline(never)]
#[optimize(size)]
fn build_level3(files: &[(&str, &[u8])]) -> io::Result<Vec<u8>> {
    let mut sorted: Vec<(&str, &[u8])> = files.to_vec();
    for i in 1..sorted.len() {
        let mut at = i;
        while at > 0 && sorted[at - 1].0 > sorted[at].0 {
            sorted.swap(at - 1, at);
            at -= 1;
        }
    }
    for (i, (name, _)) in sorted.iter().enumerate() {
        if !paths::is_valid_name(name) || sorted.get(i + 1).is_some_and(|(next, _)| next == name) {
            return Err(Failure::InvalidPath.invalid());
        }
    }
    pack_level3(&sorted).ok_or_else(invalid)
}

#[inline(never)]
#[optimize(size)]
fn pack_level3(sorted: &[(&str, &[u8])]) -> Option<Vec<u8>> {
    let dir_buckets = hash_bucket_count(1);
    let file_buckets = hash_bucket_count(sorted.len());
    let dir_hash_bytes = dir_buckets.checked_mul(4)?;
    let file_hash_bytes = file_buckets.checked_mul(4)?;
    let mut file_table_bytes = 0usize;
    for (name, _) in sorted {
        let name_bytes = name.encode_utf16().count().checked_mul(2)?;
        let entry_len = FILE_ENTRY_BYTES.checked_add(align_up(name_bytes, 4)?)?;
        file_table_bytes = file_table_bytes.checked_add(entry_len)?;
    }

    let dir_hash_at = ROMFS_HEADER_BYTES;
    let dir_table_at = dir_hash_at.checked_add(dir_hash_bytes)?;
    let file_hash_at = dir_table_at.checked_add(DIR_ENTRY_BYTES)?;
    let file_table_at = file_hash_at.checked_add(file_hash_bytes)?;
    let data_at = align_up(file_table_at.checked_add(file_table_bytes)?, 16)?;

    let mut data_len = 0usize;
    for (_, payload) in sorted {
        if !payload.is_empty() {
            data_len = align_up(data_len, 16)?.checked_add(payload.len())?;
        }
    }

    let total_len = data_at.checked_add(data_len)?;
    let mut out = vec![0u8; total_len];
    let header_words = [
        ROMFS_HEADER_BYTES,
        dir_hash_at,
        dir_hash_bytes,
        dir_table_at,
        DIR_ENTRY_BYTES,
        file_hash_at,
        file_hash_bytes,
        file_table_at,
        file_table_bytes,
        data_at,
    ];
    for (idx, word) in header_words.into_iter().enumerate() {
        put_u32(&mut out, idx * 4, to_u32(word)?);
    }

    // Initialize hash buckets to UNUSED_ENTRY.
    for i in 0..dir_buckets {
        put_u32(&mut out, dir_hash_at + i * 4, UNUSED_ENTRY);
    }
    for i in 0..file_buckets {
        put_u32(&mut out, file_hash_at + i * 4, UNUSED_ENTRY);
    }

    // Root directory entry at offset 0 of the directory table.
    let first_file = if sorted.is_empty() { UNUSED_ENTRY } else { 0 };
    for (idx, word) in [0, UNUSED_ENTRY, UNUSED_ENTRY, first_file, UNUSED_ENTRY, 0].into_iter().enumerate() {
        put_u32(&mut out, dir_table_at + idx * 4, word);
    }
    let root_bucket = (path_hash_str(0, "") as usize) % dir_buckets;
    put_u32(&mut out, dir_hash_at + root_bucket * 4, 0);

    // Populate file entries, hash chains, and file payloads.
    let mut entry_off = 0usize;
    let mut data_off = 0usize;
    for (i, &(name, payload)) in sorted.iter().enumerate() {
        let name_bytes = name.encode_utf16().count().checked_mul(2)?;
        let entry_len = FILE_ENTRY_BYTES.checked_add(align_up(name_bytes, 4)?)?;
        let sibling = if i + 1 < sorted.len() { to_u32(entry_off.checked_add(entry_len)?)? } else { UNUSED_ENTRY };
        let bucket = (path_hash_str(0, name) as usize) % file_buckets;
        let bucket_at = file_hash_at + bucket * 4;
        let prev_head = u32_le(&out, bucket_at).unwrap_or(UNUSED_ENTRY);
        put_u32(&mut out, bucket_at, to_u32(entry_off)?);

        let payload_off = if payload.is_empty() {
            0
        } else {
            data_off = align_up(data_off, 16)?;
            let start = data_off;
            out[data_at + start..data_at + start + payload.len()].copy_from_slice(payload);
            data_off += payload.len();
            start
        };

        let at = file_table_at + entry_off;
        put_u32(&mut out, at, 0);
        put_u32(&mut out, at + 4, sibling);
        put_u64(&mut out, at + 8, payload_off as u64);
        put_u64(&mut out, at + 16, payload.len() as u64);
        put_u32(&mut out, at + 24, prev_head);
        put_u32(&mut out, at + 28, to_u32(name_bytes)?);
        for (unit_idx, unit) in name.encode_utf16().enumerate() {
            let dst = at + FILE_ENTRY_BYTES + unit_idx * 2;
            out[dst..dst + 2].copy_from_slice(&unit.to_le_bytes());
        }
        entry_off += entry_len;
    }

    Some(out)
}

/// Hashes each 4 KiB block into consecutive digests.
#[inline(never)]
#[optimize(size)]
fn hash_blocks(src: &[u8], dst: &mut [u8]) {
    for (i, block) in src.as_chunks::<BLOCK_SIZE>().0.iter().enumerate() {
        let digest = Sha256::digest(block);
        dst[i * SHA256_BYTES..(i + 1) * SHA256_BYTES].copy_from_slice(&digest);
    }
}

#[inline(never)]
#[optimize(size)]
fn pack_ivfc(level3: &[u8]) -> Option<RomFsImage> {
    let l3_size = level3.len();
    let l3_aligned = align_up(l3_size.max(1), BLOCK_SIZE)?;
    let l2_size = (l3_aligned / BLOCK_SIZE).checked_mul(SHA256_BYTES)?;
    let l2_aligned = align_up(l2_size, BLOCK_SIZE)?;
    let l1_size = (l2_aligned / BLOCK_SIZE).checked_mul(SHA256_BYTES)?;
    let l1_aligned = align_up(l1_size, BLOCK_SIZE)?;
    let master_hash_size = (l1_aligned / BLOCK_SIZE).checked_mul(SHA256_BYTES)?;
    let l0_size = MASTER_HASH_AT.checked_add(master_hash_size)?;
    let l0_aligned = align_up(l0_size, BLOCK_SIZE)?;
    let hash_region_bytes = to_u32(align_up(l0_size, MEDIA_UNIT)?)?;

    // Physical order matches makerom: L0, L3 (data), L1, L2.
    let phys_l3 = l0_aligned;
    let phys_l1 = phys_l3.checked_add(l3_aligned)?;
    let phys_l2 = phys_l1.checked_add(l1_aligned)?;
    let total = phys_l2.checked_add(l2_aligned)?;

    let mut out = vec![0u8; total];
    out[phys_l3..phys_l3 + l3_size].copy_from_slice(level3);

    // Populate IVFC header.
    out[0..4].copy_from_slice(IVFC_MAGIC);
    put_u32(&mut out, 0x04, IVFC_ID);
    put_u32(&mut out, 0x08, to_u32(master_hash_size)?);
    put_u64(&mut out, 0x0C, 0);
    put_u64(&mut out, 0x14, l1_size as u64);
    put_u32(&mut out, 0x1C, BLOCK_LOG2);
    put_u64(&mut out, 0x24, l1_aligned as u64);
    put_u64(&mut out, 0x2C, l2_size as u64);
    put_u32(&mut out, 0x34, BLOCK_LOG2);
    put_u64(&mut out, 0x3C, l1_aligned.checked_add(l2_aligned)? as u64);
    put_u64(&mut out, 0x44, l3_size as u64);
    put_u32(&mut out, 0x4C, BLOCK_LOG2);
    put_u32(&mut out, 0x54, to_u32(IVFC_HEADER_BYTES)?);

    // Compute bottom-up IVFC SHA-256 hash levels.
    let (before_l2, l2_slice) = out.split_at_mut(phys_l2);
    hash_blocks(&before_l2[phys_l3..phys_l3 + l3_aligned], l2_slice);
    let (_, after_l1) = out.split_at_mut(phys_l1);
    let (l1_slice, l2_slice) = after_l1.split_at_mut(l1_aligned);
    hash_blocks(&l2_slice[..l2_aligned], l1_slice);
    let mut master = vec![0u8; master_hash_size];
    hash_blocks(&out[phys_l1..phys_l1 + l1_aligned], &mut master);
    out[MASTER_HASH_AT..MASTER_HASH_AT + master_hash_size].copy_from_slice(&master);

    Some(RomFsImage { bytes: out, hash_region_bytes, data_offset: phys_l3 })
}

/// Builds an IVFC Level 0-3 RomFS image with root-level `files`.
#[inline(never)]
#[optimize(size)]
pub fn build(files: &[(&str, &[u8])]) -> io::Result<RomFsImage> {
    let level3 = build_level3(files)?;
    pack_ivfc(&level3).ok_or_else(invalid)
}

/// Builds core wrapper RomFS with path and core files.
#[inline(never)]
#[optimize(size)]
pub fn build_for_game(
    rom_path: &str,
    core: &str,
    core_ver: u16,
    ra_rev: &str,
    core_rev: &str,
) -> io::Result<RomFsImage> {
    let path_txt = format_path_txt(rom_path)?;
    let core_txt = format_kgb_core_txt(core, core_ver, ra_rev, core_rev)?;
    build(&[("kgb-core.txt", core_txt.as_bytes()), ("path.txt", path_txt.as_bytes())])
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::bytes::{u32_le, u64_le};
    use crate::card::read_exact_at;
    use crate::platform::Fs;
    use crate::storage::RomFs;
    use crate::titles::forwarder;
    use crate::wrap::kct::tests::MemFile;

    #[test]
    fn validates_path_txt_limits_and_rejects_injections() {
        let ok = format_path_txt("/roms/gb/Starlight Harbor.gb").unwrap();
        assert_eq!(ok, "sd:/roms/gb/Starlight Harbor.gb\n");

        // Exact 506-byte SD path -> 511-byte rewritten `sdmc:` path.
        let dir = "/".to_string() + &"a".repeat(250) + "/" + &"b".repeat(249) + "/c.gb";
        assert_eq!(dir.len(), MAX_SD_PATH_BYTES);
        assert_eq!(format_path_txt(&dir).unwrap().len(), 510);

        let too_long = format!("{dir}x");
        assert_eq!(too_long.len(), MAX_SD_PATH_BYTES + 1);
        let err = format_path_txt(&too_long).unwrap_err();
        assert_eq!(Failure::carried(&err), Some(Failure::PathTooLong));

        for bad in [
            "",
            "/",
            "roms/game.gb",
            "/roms/../game.gb",
            "/roms/game.gb\n--evil",
            "/roms/game.gb\r",
            "/roms/game\0.gb",
            "/roms//game.gb",
            "/roms/game.gb/",
        ] {
            assert!(format_path_txt(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn round_trips_ivfc_romfs_through_kgb_romfs_and_forwarder_readers() {
        let image = build_for_game(
            "/roms/gb/Starlight Harbor.gb",
            "gambatte",
            2,
            "25c29457b6d21076e1c79d9b3b07d63945a24301",
            "c0d68b5558324305da54bd5d1a31af66c4b0bf5a",
        )
        .unwrap();
        assert_eq!(image.bytes.len(), 0x4000);
        assert_eq!(image.hash_region_bytes, 0x200);
        assert_eq!(image.data_offset, 0x1000);

        // Verify IVFC header and all three hash levels.
        assert_eq!(&image.bytes[0..4], b"IVFC");
        assert_eq!(u32_le(&image.bytes, 4), Some(0x0001_0000));
        assert_eq!(u32_le(&image.bytes, 8), Some(0x20));
        assert_eq!(u32_le(&image.bytes, 0x54), Some(0x5C));
        assert_eq!(u64_le(&image.bytes, 0x0C), Some(0x0000));
        assert_eq!(u64_le(&image.bytes, 0x24), Some(0x1000));
        assert_eq!(u64_le(&image.bytes, 0x3C), Some(0x2000));

        let l3_hash = Sha256::digest(&image.bytes[0x1000..0x2000]);
        assert_eq!(&image.bytes[0x3000..0x3020], l3_hash.as_slice());
        let l2_hash = Sha256::digest(&image.bytes[0x3000..0x4000]);
        assert_eq!(&image.bytes[0x2000..0x2020], l2_hash.as_slice());
        let master = Sha256::digest(&image.bytes[0x2000..0x3000]);
        assert_eq!(&image.bytes[0x60..0x80], master.as_slice());

        // Round-trip Level 3 through RomFs and forwarder readers.
        let level3 = image.bytes[image.data_offset..].to_vec();
        let probed = forwarder::from_romfs(Box::new(MemFile(level3.clone()))).unwrap().unwrap();
        assert_eq!(probed.path, "/roms/gb/Starlight Harbor.gb");
        assert_eq!(
            probed.runner,
            crate::platform::Runner::Core(crate::platform::CoreInfo {
                key: "gambatte".into(),
                version: Some(2),
                mode: crate::platform::CoreMode::Own,
            })
        );
        let fs = RomFs::new(Box::new(MemFile(level3)));
        let mut core_file = fs.open("/kgb-core.txt").unwrap();
        let mut buf = vec![0u8; core_file.size() as usize];
        read_exact_at(core_file.as_mut(), 0, &mut buf).unwrap();
        assert_eq!(
            std::str::from_utf8(&buf).unwrap(),
            "schema=1\ncore=gambatte\ncore_ver=2\nra=25c2945\ncore_rev=c0d68b5\nmode=own\n"
        );

        // Checked alignment fails closed on overflow.
        assert!(align_up(usize::MAX, BLOCK_SIZE).is_none());
        let first = build(&[("path.txt", b"a"), ("kgb-core.txt", b"b")]).unwrap();
        let second = build(&[("kgb-core.txt", b"b"), ("path.txt", b"a")]).unwrap();
        assert_eq!(first, second);
    }
}
