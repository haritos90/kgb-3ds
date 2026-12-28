use std::io;

use sha2::{Digest, Sha256};

use super::*;
use crate::bytes::u64_le;
use crate::failure::Failure;
use crate::platform::FileRead;

/// In-memory `FileRead` for `KCT1` tests.
pub(crate) struct MemFile(pub(crate) Vec<u8>);

impl FileRead for MemFile {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        let rest = self.0.get(start..).unwrap_or_default();
        let take = rest.len().min(buffer.len());
        buffer[..take].copy_from_slice(&rest[..take]);
        Ok(take)
    }
}

fn write_service(exheader: &mut [u8], base: usize, slot: usize, name: &str) {
    let at = base + slot * 8;
    exheader[at..at + 8].fill(0);
    exheader[at..at + name.len()].copy_from_slice(name.as_bytes());
}

/// Builds a valid normalized 2,048-byte ExHeader with `services`.
pub(crate) fn sample_exheader(services: &[&str], sci_flags: u8) -> [u8; EXHEADER_BYTES] {
    let mut exheader = [0u8; EXHEADER_BYTES];
    exheader[0x00D] = sci_flags;
    exheader[0x00E..0x010].copy_from_slice(&2u16.to_le_bytes());
    exheader[0x208..0x20C].copy_from_slice(&2u32.to_le_bytes());
    for (slot, service) in services.iter().enumerate() {
        write_service(&mut exheader, 0x250, slot, service);
        write_service(&mut exheader, 0x650, slot, service);
    }
    exheader
}

/// Builds a valid `KCT1` blob for testing.
pub(crate) fn build_kct_bytes(
    core_ver: u16,
    flags: u32,
    meta: &str,
    exheader: &[u8],
    code: &[u8],
    code_raw_size: u32,
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&core_ver.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&code_raw_size.to_le_bytes());
    out.extend_from_slice(&(code.len() as u32).to_le_bytes());
    out.extend_from_slice(&(exheader.len() as u32).to_le_bytes());
    out.extend_from_slice(&(meta.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&Sha256::digest(code));
    out.extend_from_slice(&Sha256::digest(exheader));
    out.extend_from_slice(meta.as_bytes());
    out.extend_from_slice(exheader);
    out.extend_from_slice(code);
    out
}

pub(crate) fn valid_meta(core_ver: u16, services: &str) -> String {
    format!(
        "core=gambatte\n\
         core_rev=c0d68b5558324305da54bd5d1a31af66c4b0bf5a\n\
         core_ver={core_ver}\n\
         license=GPL-2.0\n\
         ra_rev=25c29457b6d21076e1c79d9b3b07d63945a24301\n\
         sac_services={services}\n\
         systems=gb,gbc\n"
    )
}

fn sample_kct() -> Vec<u8> {
    let services = ["APT:U", "fs:USER", "ps:ps", "soc:U"];
    let exheader = sample_exheader(&services, 0x03);
    let meta = valid_meta(2, "APT:U,fs:USER,ps:ps,soc:U");
    let code: Vec<u8> = (0..(STREAM_BUFFER_BYTES + 137)).map(|i| (i % 251) as u8).collect();
    build_kct_bytes(2, FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC, &meta, &exheader, &code, 200_000)
}

#[test]
fn parses_verifies_streams_and_patches_valid_kct() {
    let bytes = sample_kct();
    let mut file = MemFile(bytes.clone());
    let kct = Kct::read_from(&mut file).unwrap();
    assert_eq!(kct.header.core_ver, 2);
    assert_eq!(kct.meta.core, "gambatte");
    assert_eq!(kct.meta.systems, ["gb", "gbc"]);
    assert_eq!(kct.meta.sac_services, ["APT:U", "fs:USER", "ps:ps", "soc:U"]);
    assert_eq!(kct.total_bytes(), bytes.len() as u64);
    assert!(!kct.is_new_3ds_only() && !kct.uses_svchax() && !kct.uses_extended_mem());
    kct.verify_code_sha256(&mut file).unwrap();

    let id = 0x0004_0000_0F12_3456;
    let patched = kct.patch_exheader(id, b"GA123456");
    assert_eq!(&patched[0x000..0x008], b"GA123456");
    assert_eq!(u64_le(&*patched, 0x1C8), Some(id));
    assert_eq!(u64_le(&*patched, 0x200), Some(id));
    assert_eq!(u64_le(&*patched, 0x600), Some(id));
    assert_eq!(patched[0x00D], 0x03);
    assert!(size_of::<Kct>() < 512, "Kct must box ExHeader off the stack");
}

#[test]
fn rejects_tampered_code_exheader_and_length_mismatch() {
    let mut bad_code = sample_kct();
    *bad_code.last_mut().unwrap() ^= 0xFF;
    let mut file = MemFile(bad_code);
    let kct = Kct::read_from(&mut file).unwrap();
    let err = kct.verify_code_sha256(&mut file).unwrap_err();
    assert_eq!(Failure::carried(&err), Some(Failure::HashMismatch));

    let mut bad_exh = sample_kct();
    bad_exh[0x40] ^= 1;
    assert_eq!(Failure::carried(&Kct::read_from(&mut MemFile(bad_exh)).unwrap_err()), Some(Failure::HashMismatch));

    let mut trailing = sample_kct();
    trailing.push(0);
    assert!(Kct::read_from(&mut MemFile(trailing)).is_err());

    let mut truncated = sample_kct();
    truncated.pop();
    assert!(Kct::read_from(&mut MemFile(truncated)).is_err());
}

#[test]
fn enforces_hardening_ps_present_and_am_net_absent_in_both_tables() {
    let code = b"blz-payload";
    // Missing ps:ps in both tables.
    let no_ps = sample_exheader(&["APT:U", "fs:USER"], 0x03);
    let raw = build_kct_bytes(
        1,
        FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC,
        &valid_meta(1, "APT:U,fs:USER"),
        &no_ps,
        code,
        32,
    );
    assert!(Kct::read_from(&mut MemFile(raw)).is_err());

    // am:net present in both tables.
    let with_am = sample_exheader(&["APT:U", "am:net", "ps:ps"], 0x03);
    let raw = build_kct_bytes(
        1,
        FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC,
        &valid_meta(1, "APT:U,am:net,ps:ps"),
        &with_am,
        code,
        32,
    );
    assert!(Kct::read_from(&mut MemFile(raw)).is_err());

    // am:net sneaked only into AccessDesc (0x650..0x760).
    let mut split_am = sample_exheader(&["APT:U", "ps:ps"], 0x03);
    write_service(&mut split_am, 0x650, 2, "am:net");
    let raw = build_kct_bytes(
        1,
        FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC,
        &valid_meta(1, "APT:U,ps:ps"),
        &split_am,
        code,
        32,
    );
    assert!(Kct::read_from(&mut MemFile(raw)).is_err());

    // ps:ps removed only from AccessDesc.
    let mut split_ps = sample_exheader(&["APT:U", "ps:ps"], 0x03);
    split_ps[0x658..0x660].fill(0);
    let raw = build_kct_bytes(
        1,
        FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC,
        &valid_meta(1, "APT:U,ps:ps"),
        &split_ps,
        code,
        32,
    );
    assert!(Kct::read_from(&mut MemFile(raw)).is_err());
}

#[test]
fn rejects_bad_header_flags_sci_mismatch_and_invalid_metadata() {
    let exheader = sample_exheader(&["ps:ps"], 0x03);
    let meta = valid_meta(2, "ps:ps");
    let code = b"blz";

    // Undefined flag bit set.
    let bad_flags =
        build_kct_bytes(2, FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC | 0x80, &meta, &exheader, code, 8);
    assert!(Kct::read_from(&mut MemFile(bad_flags)).is_err());

    // Missing BLZ flag or HAS_EXHEADER_ACDESC.
    let no_blz = build_kct_bytes(2, FLAG_HAS_EXHEADER_ACDESC, &meta, &exheader, code, 8);
    assert!(Kct::read_from(&mut MemFile(no_blz)).is_err());
    let no_acdesc = build_kct_bytes(2, FLAG_BLZ_COMPRESSED, &meta, &exheader[..1024], code, 8);
    assert!(Kct::read_from(&mut MemFile(no_acdesc)).is_err());

    // ExHeader SCI compressed flag disagrees with BLZ_COMPRESSED.
    let uncomp_exh = sample_exheader(&["ps:ps"], 0x02);
    let mismatch = build_kct_bytes(2, FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC, &meta, &uncomp_exh, code, 8);
    assert!(Kct::read_from(&mut MemFile(mismatch)).is_err());

    // Unsorted metadata keys, CRLF, duplicate key, missing key, core_ver mismatch.
    let unsorted = meta.replacen("core=gambatte\n", "", 1) + "core=gambatte\n";
    let crlf = meta.replace('\n', "\r\n");
    let dup = format!("core=gambatte\n{meta}");
    let missing = meta.replace("systems=gb,gbc\n", "");
    let wrong_ver = valid_meta(3, "ps:ps");
    for bad in [unsorted, crlf, dup, missing, wrong_ver] {
        let raw = build_kct_bytes(2, FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC, &bad, &exheader, code, 8);
        assert!(Kct::read_from(&mut MemFile(raw)).is_err(), "{bad:?}");
    }

    // Optional flags and header field guards.
    let all_flags =
        FLAG_BLZ_COMPRESSED | FLAG_NEW_3DS_ONLY | FLAG_USES_SVCHAX | FLAG_EXTENDED_MEM_80MB | FLAG_HAS_EXHEADER_ACDESC;
    let flagged = build_kct_bytes(2, all_flags, &meta, &exheader, code, 8);
    let parsed = Kct::read_from(&mut MemFile(flagged)).unwrap();
    assert!(parsed.is_new_3ds_only() && parsed.uses_svchax() && parsed.uses_extended_mem());

    let mut bad_magic = sample_kct();
    bad_magic[3] = b'2';
    assert!(Kct::read_from(&mut MemFile(bad_magic)).is_err());

    let mut bad_reserved = sample_kct();
    bad_reserved[0x1C] = 1;
    assert!(Kct::read_from(&mut MemFile(bad_reserved)).is_err());

    let bad_license = meta.replace("license=GPL-2.0", "license=Proprietary");
    let raw = build_kct_bytes(2, FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC, &bad_license, &exheader, code, 8);
    assert!(Kct::read_from(&mut MemFile(raw)).is_err());

    let nul_meta = meta.replace("systems=gb,gbc", "systems=gb\0gbc");
    let raw = build_kct_bytes(2, FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC, &nul_meta, &exheader, code, 8);
    assert!(Kct::read_from(&mut MemFile(raw)).is_err());
}

#[test]
fn rejects_sac_wildcards_am_family_gaps_and_duplicates() {
    let flags = FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC;
    let code = b"blz-payload";

    // Reject 3DS service wildcards and all am: services.
    for bad in ["*", "a*", "am:*", "am:n*", "am:u", "am:sys", "ps:*"] {
        let mut names = vec![bad, "ps:ps"];
        names.sort_unstable();
        let exheader = sample_exheader(&names, 0x03);
        let meta = valid_meta(1, &names.join(","));
        let raw = build_kct_bytes(1, flags, &meta, &exheader, code, 32);
        assert!(Kct::read_from(&mut MemFile(raw)).is_err(), "must reject SAC {bad:?}");
    }

    // Reject non-empty SAC slot after an empty slot.
    let mut gapped = sample_exheader(&[], 0x03);
    write_service(&mut gapped, 0x250, 1, "ps:ps");
    write_service(&mut gapped, 0x650, 1, "ps:ps");
    let raw = build_kct_bytes(1, flags, &valid_meta(1, "ps:ps"), &gapped, code, 32);
    assert!(Kct::read_from(&mut MemFile(raw)).is_err());

    // Reject duplicate SAC entries in ACI or both tables.
    let mut dup_aci = sample_exheader(&["ps:ps"], 0x03);
    write_service(&mut dup_aci, 0x250, 1, "ps:ps");
    let raw = build_kct_bytes(1, flags, &valid_meta(1, "ps:ps"), &dup_aci, code, 32);
    assert!(Kct::read_from(&mut MemFile(raw)).is_err());

    let dup_both = sample_exheader(&["ps:ps", "ps:ps"], 0x03);
    let raw = build_kct_bytes(1, flags, &valid_meta(1, "ps:ps"), &dup_both, code, 32);
    assert!(Kct::read_from(&mut MemFile(raw)).is_err());
}

#[test]
fn rejects_exheader_without_sd_app_with_not_use_romfs_nonzero_save_or_huge_code() {
    let flags = FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC;
    let meta = valid_meta(1, "ps:ps");
    let code = b"blz";

    // Reject missing SDApplication flag bit 0x02.
    let no_sd = sample_exheader(&["ps:ps"], 0x01);
    let raw = build_kct_bytes(1, flags, &meta, &no_sd, code, 8);
    assert!(Kct::read_from(&mut MemFile(raw)).is_err());

    // Reject NOT_USE_ROMFS set in ACI or AccessDesc.
    for offset in [0x24F, 0x64F] {
        let mut no_romfs = sample_exheader(&["ps:ps"], 0x03);
        no_romfs[offset] = 0x01;
        let raw = build_kct_bytes(1, flags, &meta, &no_romfs, code, 8);
        assert!(Kct::read_from(&mut MemFile(raw)).is_err(), "must reject NOT_USE_ROMFS at {offset:#x}");
    }

    // Reject non-zero SaveDataSize at 0x1C0..0x1C8.
    let mut nonzero_save = sample_exheader(&["ps:ps"], 0x03);
    nonzero_save[0x1C0..0x1C8].copy_from_slice(&0x10000u64.to_le_bytes());
    let raw = build_kct_bytes(1, flags, &meta, &nonzero_save, code, 8);
    assert!(Kct::read_from(&mut MemFile(raw)).is_err());

    // Reject oversized compressed code that would overflow 32-bit math.
    struct VirtualHuge {
        prefix: Vec<u8>,
        total: u64,
    }
    impl FileRead for VirtualHuge {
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

    let exheader = sample_exheader(&["ps:ps"], 0x03);
    let mut prefix = build_kct_bytes(1, flags, &meta, &exheader, &[], 64 * 1024 * 1024);
    let huge_blz: u32 = 0xFFFF_F000;
    prefix[0x10..0x14].copy_from_slice(&huge_blz.to_le_bytes());
    let total = prefix.len() as u64 + u64::from(huge_blz);
    assert!(Kct::read_from(&mut VirtualHuge { prefix, total }).is_err());

    // Reject raw code size above the 64 MiB cap.
    let raw = build_kct_bytes(1, flags, &meta, &exheader, code, (64 * 1024 * 1024) + 1);
    assert!(Kct::read_from(&mut MemFile(raw)).is_err());
}
