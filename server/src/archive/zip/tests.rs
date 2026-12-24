use super::*;
use crate::archive::inspect;
use crate::archive::tests::{card, extract, last};
use crate::files::tripwire::Tripwire;
use crate::platform::Fs;
use crate::state::Reach;
use crate::storage::Unpack;

struct Member<'a> {
    name: &'a str,
    data: &'a [u8],
    is_deflated: bool,
}

/// A ZIP file holding `members`.
fn archive(members: &[Member]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut directory = Vec::new();
    for member in members {
        let packed = if member.is_deflated {
            miniz_oxide::deflate::compress_to_vec(member.data, 6)
        } else {
            member.data.to_vec()
        };
        let method = if member.is_deflated { DEFLATED } else { STORED };
        let mut fields = Vec::new();
        fields.extend(0u16.to_le_bytes());
        fields.extend(method.to_le_bytes());
        fields.extend([0; 4]);
        fields.extend(crc32fast::hash(member.data).to_le_bytes());
        fields.extend((packed.len() as u32).to_le_bytes());
        fields.extend((member.data.len() as u32).to_le_bytes());
        fields.extend((member.name.len() as u16).to_le_bytes());
        fields.extend(0u16.to_le_bytes());
        let header_at = bytes.len() as u32;
        bytes.extend(LOCAL_HEADER.to_le_bytes());
        bytes.extend(20u16.to_le_bytes());
        bytes.extend(&fields);
        bytes.extend(member.name.as_bytes());
        bytes.extend(&packed);
        directory.extend(DIRECTORY_ENTRY.to_le_bytes());
        directory.extend([20, 0, 20, 0]);
        directory.extend(&fields);
        directory.extend([0; 10]);
        directory.extend(header_at.to_le_bytes());
        directory.extend(member.name.as_bytes());
    }
    let directory_at = bytes.len() as u32;
    bytes.extend(&directory);
    bytes.extend(END_RECORD.to_le_bytes());
    bytes.extend([0; 4]);
    bytes.extend((members.len() as u16).to_le_bytes());
    bytes.extend((members.len() as u16).to_le_bytes());
    bytes.extend((directory.len() as u32).to_le_bytes());
    bytes.extend(directory_at.to_le_bytes());
    bytes.extend(0u16.to_le_bytes());
    bytes
}

#[test]
fn extracts_stored_and_deflated_entries_into_a_folder() {
    let large: Vec<u8> = (0..700_000u32).map(|n| (n % 251) as u8 ^ (n / 4096) as u8).collect();
    let zip = archive(&[
        Member { name: "docs/", data: b"", is_deflated: false },
        Member { name: "docs/read me.txt", data: b"stored text", is_deflated: false },
        Member { name: "deep/er/big.bin", data: &large, is_deflated: true },
        Member { name: "empty.txt", data: b"", is_deflated: true },
    ]);
    let (root, fs, state) = card("zip-extract", "pack.zip", &zip);
    extract(&fs, &state, "/pack.zip", Unpack::default(), Reach::Anywhere);
    assert!(last(&state).ends_with("EXTRACT pack.zip 683.6K"), "{}", last(&state));
    assert_eq!(std::fs::read(root.join("pack/docs/read me.txt")).unwrap(), b"stored text");
    assert_eq!(std::fs::read(root.join("pack/deep/er/big.bin")).unwrap(), large);
    assert_eq!(std::fs::read(root.join("pack/empty.txt")).unwrap(), b"");
    assert!(state.transfers().is_empty());
    // A second run finds the folder taken.
    extract(&fs, &state, "/pack.zip", Unpack::default(), Reach::Anywhere);
    assert!(last(&state).ends_with("EXTRACT pack.zip: exists already"), "{}", last(&state));
}

#[test]
fn an_entry_larger_than_declared_is_refused() {
    let data = vec![9u8; 4096];
    let mut zip = archive(&[Member { name: "big.bin", data: &data, is_deflated: true }]);
    // The directory claims 10 bytes; the stream holds 4096.
    let directory_at = zip.len() - 22 - 46 - "big.bin".len();
    zip[directory_at + 24..directory_at + 28].copy_from_slice(&10u32.to_le_bytes());
    let (root, fs, state) = card("zip-understated", "pack.zip", &zip);
    extract(&fs, &state, "/pack.zip", Unpack::default(), Reach::Anywhere);
    assert!(last(&state).contains("damaged archive"), "{}", last(&state));
    assert!(std::fs::metadata(root.join("pack/big.bin")).map_or(true, |metadata| metadata.len() <= 10));
}

#[test]
fn extracts_beside_the_archive_and_replaces_no_file() {
    let zip = archive(&[
        Member { name: "notes.txt", data: b"new notes", is_deflated: true },
        Member { name: "docs/read me.txt", data: b"stored text", is_deflated: false },
    ]);
    let (root, fs, state) = card("zip-beside", "pack.zip", &zip);
    let beside = Unpack { is_into_folder: false, deletes_after: false };
    extract(&fs, &state, "/pack.zip", beside, Reach::Anywhere);
    assert!(last(&state).ends_with("EXTRACT pack.zip 20B"), "{}", last(&state));
    assert_eq!(
        (std::fs::read(root.join("notes.txt")).unwrap(), std::fs::read(root.join("docs/read me.txt")).unwrap()),
        (b"new notes".to_vec(), b"stored text".to_vec())
    );
    assert!(!root.join("pack").exists() && root.join("pack.zip").exists());
    // A taken name stays as it was, the folder too.
    std::fs::write(root.join("notes.txt"), b"mine").unwrap();
    extract(&fs, &state, "/pack.zip", beside, Reach::Anywhere);
    assert!(last(&state).ends_with("EXTRACT pack.zip: exists already"), "{}", last(&state));
    assert_eq!(std::fs::read(root.join("notes.txt")).unwrap(), b"mine");
    assert!(root.join("pack.zip").exists() && root.join("docs/read me.txt").exists());
}

#[test]
fn deletes_the_archive_only_after_a_whole_extraction() {
    let zip = archive(&[Member { name: "a.txt", data: b"contents", is_deflated: false }]);
    let (root, fs, state) = card("zip-delete", "pack.zip", &zip);
    let delete = Unpack { is_into_folder: true, deletes_after: true };
    std::fs::create_dir(root.join("pack")).unwrap();
    extract(&fs, &state, "/pack.zip", delete, Reach::Anywhere);
    assert!(last(&state).ends_with("EXTRACT pack.zip: exists already"), "{}", last(&state));
    assert!(root.join("pack.zip").exists());
    std::fs::remove_dir(root.join("pack")).unwrap();
    extract(&fs, &state, "/pack.zip", delete, Reach::Anywhere);
    assert!(last(&state).ends_with("DELETE pack.zip"), "{}", last(&state));
    assert!(std::fs::read(root.join("pack/a.txt")).unwrap() == b"contents" && !root.join("pack.zip").exists());
    // The archive can come back from the job list.
    let Some(crate::state::Finished::Job(done)) = state.finished().pop() else { panic!("a finished job") };
    crate::undo::restore(&fs, &state, done.undo.unwrap()).unwrap();
    assert_eq!(std::fs::read(root.join("pack.zip")).unwrap(), zip);
}

#[test]
fn a_stop_keeps_whole_files_the_archive_and_no_half_file() {
    let large = vec![7u8; 1 << 20];
    let zip = archive(&[
        Member { name: "docs/a.txt", data: b"whole", is_deflated: true },
        Member { name: "big.bin", data: &large, is_deflated: false },
    ]);
    let (root, fs, state) = card("zip-cancel", "pack.zip", &zip);
    let fs = Tripwire { inner: fs, state: state.clone(), at: "big.bin" };
    extract(&fs, &state, "/pack.zip", Unpack { is_into_folder: true, deletes_after: true }, Reach::Anywhere);
    assert!(last(&state).ends_with("EXTRACT pack.zip: cancelled, 1 file kept"), "{}", last(&state));
    assert_eq!(std::fs::read(root.join("pack/docs/a.txt")).unwrap(), b"whole");
    assert!(root.join("pack.zip").exists() && !root.join("pack/big.bin").exists());
    // Stopped before any file was whole: the new folder goes.
    std::fs::remove_dir_all(root.join("pack")).unwrap();
    let fs = Tripwire { at: "a.txt", ..fs };
    extract(&fs, &state, "/pack.zip", Unpack::default(), Reach::Anywhere);
    assert!(last(&state).ends_with("EXTRACT pack.zip: cancelled, 0 files kept"), "{}", last(&state));
    assert!(!root.join("pack").exists() && state.transfers().is_empty());
}

#[test]
fn an_entry_bound_for_the_undo_space_is_refused() {
    let zip = archive(&[Member { name: "3ds/kgb/undo/4/info", data: b"forged", is_deflated: false }]);
    let (root, fs, state) = card("zip-undo", "pack.zip", &zip);
    extract(&fs, &state, "/pack.zip", Unpack { is_into_folder: false, deletes_after: false }, Reach::Anywhere);
    assert!(last(&state).ends_with("EXTRACT pack.zip: kept for undo only"), "{}", last(&state));
    assert!(!root.join("3ds/kgb/undo").exists());
}

#[test]
fn refuses_escaping_names_damage_and_other_files() {
    let escape = archive(&[Member { name: "../out.txt", data: b"x", is_deflated: false }]);
    let (root, fs, state) = card("zip-escape", "pack.zip", &escape);
    extract(&fs, &state, "/pack.zip", Unpack::default(), Reach::Anywhere);
    assert!(last(&state).ends_with(": name in the archive not allowed"), "{}", last(&state));
    assert!(!root.join("out.txt").exists() && !root.parent().unwrap().join("out.txt").exists());

    let mut damaged = archive(&[Member { name: "a.txt", data: b"contents", is_deflated: false }]);
    damaged[LOCAL_HEADER_BYTES + "a.txt".len()] ^= 0xFF;
    let (root, fs, state) = card("zip-damaged", "pack.zip", &damaged);
    extract(&fs, &state, "/pack.zip", Unpack::default(), Reach::Anywhere);
    assert!(last(&state).ends_with(": archive checksum mismatch"), "{}", last(&state));
    assert!(!root.join("pack/a.txt").exists());

    let (_, fs, state) = card("zip-other", "pack.zip", b"not an archive, only some text long enough");
    extract(&fs, &state, "/pack.zip", Unpack::default(), Reach::Anywhere);
    assert!(last(&state).ends_with(": not an archive"), "{}", last(&state));
}

#[test]
fn lists_what_an_archive_holds() {
    let zip = archive(&[
        Member { name: "a/", data: b"", is_deflated: false },
        Member { name: "a\\b.txt", data: b"12345", is_deflated: true },
    ]);
    let (_, fs, _) = card("zip-list", "pack.zip", &zip);
    let found = entries(fs.open("/pack.zip").unwrap().as_mut()).unwrap();
    let seen: Vec<(&str, bool, u64)> =
        found.iter().map(|entry| (entry.name.as_str(), entry.is_dir, entry.size)).collect();
    assert_eq!(seen, [("a/", true, 0), ("a/b.txt", false, 5)]);
    let contents = Some(Contents { files: 1, bytes: 5 });
    assert_eq!(inspect(&fs, "/pack.zip").unwrap(), Inspection { contents, refusal: None });
    let (_, fs, _) = card("zip-other-inspect", "pack.zip", b"not an archive, only some text long enough");
    assert_eq!(Failure::of_io(&inspect(&fs, "/pack.zip").unwrap_err()), Failure::NotAnArchive);
}

#[test]
fn names_each_refused_entry_by_its_row() {
    let zip = archive(&[Member { name: "a.txt", data: b"x", is_deflated: false }]);
    let directory_at = zip.len() - END_RECORD_BYTES - DIRECTORY_ENTRY_BYTES - "a.txt".len();
    let refused = |test: &str, at: usize, value: u16| {
        let mut changed = zip.clone();
        changed[at..at + 2].copy_from_slice(&value.to_le_bytes());
        let (_, fs, state) = card(test, "pack.zip", &changed);
        extract(&fs, &state, "/pack.zip", Unpack::default(), Reach::Anywhere);
        let ending = last(&state);
        [Failure::ArchiveEncrypted, Failure::ArchiveUnsupported, Failure::ArchiveTooLarge]
            .into_iter()
            .find(|failure| ending.ends_with(failure.message(lang::Language::DEFAULT)))
    };
    assert_eq!(refused("zip-locked", directory_at + 8, ENCRYPTED_FLAG), Some(Failure::ArchiveEncrypted));
    assert_eq!(refused("zip-bzip2", directory_at + 10, 12), Some(Failure::ArchiveUnsupported));
    let count_at = zip.len() - END_RECORD_BYTES + 10;
    assert_eq!(refused("zip64", count_at, u16::MAX), Some(Failure::ArchiveTooLarge));
}
