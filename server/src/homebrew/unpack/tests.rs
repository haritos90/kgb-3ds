use super::*;

/// A gzip file as `tools/homebrew.py` writes it.
pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut file = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 2, 255];
    file.extend(miniz_oxide::deflate::compress_to_vec(bytes, 9));
    file.extend(crc32fast::hash(bytes).to_le_bytes());
    file.extend((bytes.len() as u32).to_le_bytes());
    file
}

#[test]
fn a_file_unpacks_to_what_was_packed() {
    let text = b"checked\t5\nname\tversion\n".repeat(50);
    assert_eq!(gunzip(&gzip(&text), text.len()), Ok(text.clone()));
    assert_eq!(gunzip(&gzip(b""), 0), Ok(Vec::new()));
}

#[test]
fn a_named_file_unpacks_too() {
    let mut file = vec![0x1f, 0x8b, 8, HAS_NAME | HAS_COMMENT | HAS_EXTRA, 1, 2, 3, 4, 0, 3, 1, 0, b'x'];
    file.extend(b"t.tsv\0note\0");
    let plain = gzip(b"hello");
    file.extend(&plain[HEADER_BYTES..]);
    assert_eq!(gunzip(&file, 9), Ok(b"hello".to_vec()));
}

#[test]
fn more_than_the_limit_is_a_bomb() {
    let bomb = gzip(&vec![b'a'; 1 << 20]);
    assert!(bomb.len() < 2_000);
    assert_eq!(gunzip(&bomb, 1000), Err(Damage::TooLarge));
}

#[test]
fn damage_is_named() {
    let good = gzip(b"hello world, hello world");
    assert_eq!(gunzip(b"plain text, not gzip", 99), Err(Damage::NotGzip));
    assert_eq!(gunzip(&good[..12], 99), Err(Damage::NotGzip));
    assert_eq!(gunzip(&[], 99), Err(Damage::NotGzip));
    let mut flipped = good.clone();
    flipped[HEADER_BYTES + 2] ^= 0xff;
    assert!(matches!(gunzip(&flipped, 99), Err(Damage::Corrupt | Damage::Mismatch)));
    let mut crc = good.clone();
    let at = crc.len() - TRAILER_BYTES;
    crc[at] ^= 1;
    assert_eq!(gunzip(&crc, 99), Err(Damage::Mismatch));
    let mut length = good.clone();
    *length.last_mut().unwrap() ^= 1;
    assert_eq!(gunzip(&length, 99), Err(Damage::Mismatch));
    let mut reserved = good;
    reserved[FLAGS_AT] = 0x20;
    assert_eq!(gunzip(&reserved, 99), Err(Damage::NotGzip));
}
