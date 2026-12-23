use super::*;
use crate::archive::tests::{card, last};
use crate::archive::{extract, inspect};
use crate::state::Reach;
use crate::storage::Unpack;

/// A folder, or a file and its bytes.
type Member<'a> = (&'a str, Option<&'a [u8]>);

/// The archive, and the length `length` gave for it.
fn archive(members: &[Member]) -> (Vec<u8>, Option<u64>) {
    let mut zip = Zip::new(crate::time::dos_stamp(1_000_000_000));
    let mut bytes = Vec::new();
    for (name, data) in members {
        match data {
            None => bytes.extend(zip.folder(name)),
            Some(data) => {
                bytes.extend(zip.begin(name));
                bytes.extend(*data);
                bytes.extend(zip.end(crc32fast::hash(data), data.len() as u64));
            }
        }
    }
    bytes.extend(zip.finish());
    (bytes, length(members.iter().map(|(name, data)| (name.len(), data.map(|data| data.len() as u64)))))
}

#[test]
fn what_it_writes_is_as_long_as_it_said_and_reads_back() {
    let large: Vec<u8> = (0..300_000u32).map(|n| (n % 251) as u8 ^ (n / 4096) as u8).collect();
    let members: [Member; 6] = [
        ("save/", None),
        ("save/slot 1.bin", Some(b"first slot")),
        ("save/deep/", None),
        ("save/deep/er/big.bin", Some(&large)),
        ("save/empty.txt", Some(b"")),
        ("save/Pokémon 日本.sav", Some(b"unicode")),
    ];
    let (bytes, said) = archive(&members);
    assert_eq!(said, Some(bytes.len() as u64));
    let (root, fs, state) = card("pack-read-back", "made.zip", &bytes);
    let found = inspect(&fs, "/made.zip").unwrap().contents.unwrap();
    assert_eq!((found.files, found.bytes), (4, 10 + 300_000 + 7));
    extract(&fs, &fs, &state, "/made.zip", Unpack::default(), Reach::Anywhere);
    assert!(last(&state).contains("EXTRACT made"), "{}", last(&state));
    assert_eq!(std::fs::read(root.join("made/save/slot 1.bin")).unwrap(), b"first slot");
    assert_eq!(std::fs::read(root.join("made/save/deep/er/big.bin")).unwrap(), large);
    assert_eq!(std::fs::read(root.join("made/save/empty.txt")).unwrap(), b"");
    assert_eq!(std::fs::read(root.join("made/save/Pokémon 日本.sav")).unwrap(), b"unicode");
    assert!(root.join("made/save/deep").is_dir());
}

#[test]
fn an_archive_of_nothing_is_the_end_record_alone() {
    let (bytes, said) = archive(&[]);
    assert_eq!((bytes.len(), said), (END_RECORD_BYTES, Some(END_RECORD_BYTES as u64)));
    assert_eq!(&bytes[..4], &END_RECORD.to_le_bytes());
}

#[test]
fn the_directory_holds_each_checksum_size_and_start() {
    let (bytes, _) = archive(&[("a.txt", Some(b"abc")), ("b/", None)]);
    let end = bytes.len() - END_RECORD_BYTES;
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let directory = word(end + 16) as usize;
    assert_eq!(word(directory), DIRECTORY_ENTRY);
    assert_eq!((word(directory + 16), word(directory + 20), word(directory + 24)), (crc32fast::hash(b"abc"), 3, 3));
    assert_eq!(word(directory + 42), 0);
    let second = directory + DIRECTORY_ENTRY_BYTES + "a.txt".len();
    assert_eq!(word(second + 38), FOLDER_ATTRIBUTE);
    assert_eq!(word(second + 42) as usize, LOCAL_HEADER_BYTES + "a.txt".len() + 3 + DESCRIPTOR_BYTES as usize);
}

#[test]
fn a_zip_cannot_hold_too_many_entries_or_bytes() {
    let names = std::iter::repeat_n((1, None), usize::from(u16::MAX));
    assert!(length(names.clone()).is_some() && length(names.chain([(1, None)])).is_none());
    assert!(length([(1, Some(u64::from(u32::MAX)))]).is_none());
    assert!(length([(70_000, None)]).is_none());
    assert_eq!(length([(5, Some(3))]), Some(22 + 30 + 5 + 3 + 16 + 46 + 5));
}
