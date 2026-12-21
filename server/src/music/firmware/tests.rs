//! Made-up firmware in made-up code; no real firmware is used.

use std::collections::HashMap;
use std::sync::Mutex;

use sha2::{Digest, Sha256};

use super::*;
use crate::lock::LockExt;
use crate::music::tests::{card, put};
use crate::platform::{FileRead, Title};

/// A firmware-shaped blob with valid per-segment SHA-256 hashes.
fn firmware(total: usize, segments: u8) -> Vec<u8> {
    let mut bytes: Vec<u8> = (0..total).map(|i| (i * 7 % 251) as u8).collect();
    bytes[0x100..0x104].copy_from_slice(MAGIC);
    bytes[TOTAL_SIZE_AT..TOTAL_SIZE_AT + 4].copy_from_slice(&(total as u32).to_le_bytes());
    bytes[SURROUND_MEMORY_AT] = 1;
    bytes[SEGMENT_COUNT_AT] = segments;
    bytes[ZEROS_AT..ZEROS_AT + 8].fill(0);
    let data = SEGMENTS_AT + 10 * SEGMENT_BYTES;
    for slot in 0..usize::from(segments) {
        let head = SEGMENTS_AT + slot * SEGMENT_BYTES;
        let offset = data + slot * 0x100;
        let size = 0x100usize;
        bytes[head..head + 4].copy_from_slice(&(offset as u32).to_le_bytes());
        bytes[head + 8..head + 12].copy_from_slice(&(size as u32).to_le_bytes());
        bytes[head + SEGMENT_MEMORY_AT] = (slot % 3) as u8;
        let digest = Sha256::digest(&bytes[offset..offset + size]);
        bytes[head + SEGMENT_HASH_AT..head + SEGMENT_HASH_AT + SEGMENT_HASH_BYTES].copy_from_slice(&digest);
    }
    bytes
}

/// Zeros, the firmware at `at`, then noise.
fn code_with(firmware: &[u8], at: usize, after: usize) -> Vec<u8> {
    let mut code = vec![0; at];
    code.extend(firmware);
    code.extend((0..after).map(|i| (i * 13 % 256) as u8 ^ 0x5A));
    code
}

/// Packs `data` backwards as the HOME Menu's code is packed.
fn pack(data: &[u8]) -> Vec<u8> {
    let mut tokens: Vec<Result<u8, u16>> = Vec::new();
    let mut left = data.len();
    while left > 0 {
        let mut best = (0, 0);
        for ahead in 3..=4098usize {
            if left - 1 + ahead >= data.len() {
                break;
            }
            let length =
                (0..18.min(left)).take_while(|back| data[left - 1 - back] == data[left - 1 - back + ahead]).count();
            if length > best.0 {
                best = (length, ahead);
            }
        }
        if best.0 >= 3 {
            tokens.push(Err((((best.0 - 3) << 12) | (best.1 - 3)) as u16));
            left -= best.0;
        } else {
            tokens.push(Ok(data[left - 1]));
            left -= 1;
        }
    }
    let mut backwards = Vec::new();
    for group in tokens.chunks(8) {
        let control =
            group.iter().enumerate().fold(0u8, |bits, (i, token)| bits | (u8::from(token.is_err()) << (7 - i)));
        backwards.push(control);
        for token in group {
            match token {
                Ok(byte) => backwards.push(*byte),
                Err(pair) => backwards.extend(pair.to_be_bytes()),
            }
        }
    }
    let mut packed: Vec<u8> = backwards.into_iter().rev().collect();
    let length = packed.len() + FOOTER_BYTES;
    packed.extend(((FOOTER_BYTES as u32) << 24 | length as u32).to_le_bytes());
    packed.extend(((data.len() - length) as u32).to_le_bytes());
    packed
}

#[test]
fn plain_code_gives_the_firmware_from_its_signature() {
    let blob = firmware(0x4000, 3);
    let code = code_with(&blob, 0x2000, 0x3000);
    assert_eq!(find(&code), Some(blob.as_slice()));
}

#[test]
fn packed_code_unpacks_in_place_and_holds_it() {
    let blob = firmware(0x3000, 10);
    let mut plain = code_with(&blob, 0x8000, 0x200);
    plain[..0x40].copy_from_slice(&[0xC3; 0x40]);
    let packed = pack(&plain);
    assert!(packed.len() < plain.len());
    assert!(find(&packed).is_none(), "packed, the header is not whole");
    let unpacked = unpack(packed).unwrap();
    assert_eq!(unpacked, plain);
    assert_eq!(find(&unpacked), Some(blob.as_slice()));
}

#[test]
fn missing_or_insane_firmware_is_not_found() {
    assert_eq!(find(&code_with(b"", 0x1000, 0x1000)), None);
    let mut bad = firmware(0x2000, 2);
    bad[SEGMENT_COUNT_AT] = 11;
    assert_eq!(find(&code_with(&bad, 0x400, 0x100)), None);
    let mut bad = firmware(0x2000, 2);
    bad[ZEROS_AT + 3] = 9;
    assert_eq!(find(&code_with(&bad, 0x400, 0x100)), None);
    let mut bad = firmware(0x2000, 2);
    bad[SEGMENTS_AT + 8..SEGMENTS_AT + 12].copy_from_slice(&0x10000u32.to_le_bytes());
    assert_eq!(find(&code_with(&bad, 0x400, 0x100)), None);
    // Off the word grid, as no real build places it.
    assert_eq!(find(&code_with(&firmware(0x2000, 2), 0x401, 0x100)), None);
    // The magic too early for a signature before it.
    let mut early = vec![0; 0x2000];
    early[0x10..0x14].copy_from_slice(MAGIC);
    assert_eq!(find(&early), None);
}

#[test]
fn cut_short_code_finds_nothing_and_never_panics() {
    let blob = firmware(0x4000, 4);
    let plain = code_with(&blob, 0x1000, 0x100);
    assert_eq!(find(&plain[..0x1000 + 0x3000]), None);
    let packed = pack(&code_with(&blob, 0x6000, 0x100));
    for cut in [0, 3, 8, packed.len() / 2, packed.len() - 1] {
        let unpacked = unpack(packed[..cut].to_vec());
        assert!(unpacked.as_deref().and_then(find).is_none(), "cut at {cut}");
    }
    let mut lying = packed.clone();
    let at = lying.len() - 4;
    lying[at..].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(unpack(lying).is_none());
}

/// HOME Menus by title, recording probe order.
struct Menus {
    code: HashMap<u64, Vec<u8>>,
    probed: Mutex<Vec<u64>>,
}

impl Menus {
    fn from(entries: impl Into<HashMap<u64, Vec<u8>>>) -> Menus {
        Menus { code: entries.into(), probed: Mutex::default() }
    }

    fn probed(&self) -> Vec<u64> {
        self.probed.locked().clone()
    }
}

struct Bytes(Vec<u8>);

impl FileRead for Bytes {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let start = (offset as usize).min(self.0.len());
        let count = buffer.len().min(self.0.len() - start);
        buffer[..count].copy_from_slice(&self.0[start..start + count]);
        Ok(count)
    }
}

impl Titles for Menus {
    fn own_title(&self) -> Option<(u64, Media)> {
        None
    }
    fn titles(&self, _names: bool) -> io::Result<Vec<Title>> {
        Ok(Vec::new())
    }
    fn delete_title(&self, _id: u64, _media: Media) -> io::Result<()> {
        Ok(())
    }
    fn open_exefs(&self, title: u64, media: Media, part: ExefsPart) -> io::Result<Box<dyn FileRead>> {
        assert_eq!((media, part), (Media::Nand, ExefsPart::Code));
        self.probed.locked().push(title);
        let code = self.code.get(&title).ok_or(io::ErrorKind::NotFound)?;
        Ok(Box::new(Bytes(code.clone())))
    }
}

#[test]
fn the_file_is_written_once_from_whichever_region_is_there() {
    let blob = firmware(0x2800, 2);
    let europe = pack(&code_with(&blob, 0x5000, 0x80));
    let menus = Menus::from([(HOME_MENUS[2], europe)]);
    let fs = card("firmware-make");
    assert_eq!(make(&menus, &fs, None).unwrap(), Made::Written);
    assert_eq!(read_capped(&fs, PATH, 0x20000).unwrap(), blob);
    assert_eq!(make(&menus, &fs, None).unwrap(), Made::Present);
}

#[test]
fn no_firmware_anywhere_says_so() {
    let fs = card("firmware-missing");
    let empty = Menus::from([(HOME_MENUS[0], vec![0; 0x3000])]);
    let error = make(&empty, &fs, None).unwrap_err();
    assert_eq!(Failure::carried(&error), Some(Failure::SoundFirmwareMissing));
    assert!(make(&Menus::from([]), &fs, None).is_err());
    put(&fs, PATH, b"");
    assert!(make(&empty, &fs, None).is_err(), "an empty file is not the firmware");
}

#[test]
fn single_bit_segment_corruption_fails_sha256_check() {
    let blob = firmware(0x2800, 3);
    assert_eq!(checked(&blob), Some(blob.as_slice()));
    let mut flipped = blob.clone();
    let data = SEGMENTS_AT + 10 * SEGMENT_BYTES;
    flipped[data + 0x100 + 7] ^= 0x01;
    assert_eq!(checked(&flipped), None);
    assert_eq!(find(&code_with(&flipped, 0x400, 0x80)), None);
    let mut bad_magic = blob;
    bad_magic[0x100] = b'X';
    assert_eq!(checked(&bad_magic), None);
}

#[test]
fn corrupt_existing_firmware_is_automatically_redumped() {
    let good = firmware(0x2800, 2);
    let europe = code_with(&good, 0x1000, 0x80);
    let menus = Menus::from([(HOME_MENUS[2], europe)]);
    let fs = card("firmware-redump");
    // Corrupt bytes on disk trigger an automatic redump.
    put(&fs, PATH, b"corrupt-firmware");
    assert_eq!(make(&menus, &fs, None).unwrap(), Made::Written);
    assert_eq!(read_capped(&fs, PATH, FIRMWARE_MAX_BYTES as u64).unwrap(), good);
    assert_eq!(make(&menus, &fs, None).unwrap(), Made::Present);
    // Single-bit segment corruption also triggers a redump.
    let mut flipped = good.clone();
    flipped[SEGMENTS_AT + 10 * SEGMENT_BYTES + 3] ^= 0x80;
    put(&fs, PATH, &flipped);
    assert_eq!(make(&menus, &fs, None).unwrap(), Made::Written);
    assert_eq!(read_capped(&fs, PATH, FIRMWARE_MAX_BYTES as u64).unwrap(), good);
    // Truncated and oversized files also trigger a redump.
    put(&fs, PATH, &good[..good.len() - 16]);
    assert_eq!(make(&menus, &fs, None).unwrap(), Made::Written);
    put(&fs, PATH, &vec![0u8; FIRMWARE_MAX_BYTES + 16]);
    assert_eq!(make(&menus, &fs, None).unwrap(), Made::Written);
    assert_eq!(read_capped(&fs, PATH, FIRMWARE_MAX_BYTES as u64).unwrap(), good);
    // Valid prefix with trailing garbage also triggers a redump.
    let mut with_tail = good.clone();
    with_tail.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
    assert!(with_tail.len() <= FIRMWARE_MAX_BYTES);
    put(&fs, PATH, &with_tail);
    assert_eq!(make(&menus, &fs, None).unwrap(), Made::Written);
    assert_eq!(read_capped(&fs, PATH, FIRMWARE_MAX_BYTES as u64).unwrap(), good);
}

#[test]
fn open_dsp_sized_firmware_up_to_512_kib_passes_and_larger_fails() {
    let medium = firmware(0x20000, 3);
    assert_eq!(checked(&medium), Some(medium.as_slice()));
    let max_size = firmware(FIRMWARE_MAX_BYTES, 2);
    assert_eq!(checked(&max_size), Some(max_size.as_slice()));
    let fs = card("firmware-large");
    put(&fs, PATH, &max_size);
    assert_eq!(make(&Menus::from([]), &fs, None).unwrap(), Made::Present);
    let too_big = firmware(FIRMWARE_MAX_BYTES + 4, 1);
    assert_eq!(checked(&too_big), None);
}

#[test]
fn preferred_console_region_is_probed_first_then_fallback() {
    let blob = firmware(0x2800, 2);
    // EUR and AUS both probe EUR first.
    for region in [2u8, 3] {
        let fs = card(&format!("firmware-region-{region}"));
        let menus = Menus::from([(HOME_MENUS[2], code_with(&blob, 0x400, 0x40))]);
        assert_eq!(make(&menus, &fs, Some(region)).unwrap(), Made::Written);
        assert_eq!(menus.probed(), [HOME_MENUS[2]]);
    }
    // Missing preferred region falls back across remaining menus.
    let fs = card("firmware-region-fallback");
    let menus = Menus::from([]);
    assert!(make(&menus, &fs, Some(0)).is_err());
    assert_eq!(
        menus.probed(),
        [HOME_MENUS[1], HOME_MENUS[0], HOME_MENUS[2], HOME_MENUS[3], HOME_MENUS[4], HOME_MENUS[5]]
    );
    // Other region codes map to their HOME Menu.
    for (region, expected) in [(1u8, HOME_MENUS[0]), (4, HOME_MENUS[3]), (5, HOME_MENUS[4]), (6, HOME_MENUS[5])] {
        let fs = card(&format!("firmware-region-map-{region}"));
        let menus = Menus::from([(expected, code_with(&blob, 0x400, 0x40))]);
        assert_eq!(make(&menus, &fs, Some(region)).unwrap(), Made::Written);
        assert_eq!(menus.probed(), [expected]);
    }
}
