//! The power cut at each write of an extraction.

use std::path::Path;

use super::*;
use crate::card::{self, dirs};
use crate::files;
use crate::files::tripwire::{Act, Moment, Op, Snag, power_lost_at_write};
use crate::storage::PARTS_FILE;

const FILES: [(&str, &[u8]); 3] =
    [("docs/read me.txt", b"seven"), ("deep/er/big.bin", b"a large file"), ("docs/mine.txt", b"mine")];

/// Every file under `folder`, by path.
fn walk(folder: &Path, prefix: &str, found: &mut Vec<(String, Vec<u8>)>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.file_type().unwrap().is_dir() {
            walk(&entry.path(), &format!("{name}/"), found);
        } else {
            found.push((name, std::fs::read(entry.path()).unwrap()));
        }
    }
}

/// Files under `/roms`, the archive aside.
fn left(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    walk(&root.join("roms"), "", &mut found);
    found.retain(|(name, _)| name != "pack.7z");
    found
}

/// Checks that each file not hidden is whole.
fn check_named(files: &[(String, Vec<u8>)], said: &str) {
    for (name, bytes) in files.iter().filter(|(name, _)| !name.starts_with('.')) {
        let inner = name.strip_prefix("pack/").unwrap_or(name);
        let whole = FILES.iter().find(|(file, _)| *file == inner);
        assert!(whole.is_some_and(|(_, whole)| whole == bytes), "{said}: {name} holds {bytes:?}");
    }
}

#[test]
fn a_cut_extraction_names_no_part_file_and_the_next_start_clears_it() {
    let zipped = seven_zip(b"a large file", 1 << 20);
    for is_into_folder in [true, false] {
        for at in 0.. {
            let (root, inner, state) = card("cuts", "unused", b"");
            card::ensure_dirs(&inner, dirs::APP).unwrap();
            std::fs::create_dir_all(root.join("roms/docs")).unwrap();
            std::fs::write(root.join("roms/pack.7z"), &zipped).unwrap();
            std::fs::write(root.join("roms/docs/mine.txt"), b"mine").unwrap();
            let fs = Snag { inner, state: state.clone(), at: power_lost_at_write(at) };
            let how = Unpack { is_into_folder, deletes_after: false };
            extract(&fs, &state, "/roms/pack.7z", how, Reach::Anywhere);
            let said = format!("into its folder {is_into_folder}, cut at {at}");
            check_named(&left(&root), &said);

            files::recover(&fs.inner, &fs.inner, &State::new(Settings::default()));

            let files = left(&root);
            check_named(&files, &said);
            assert!(!files.iter().any(|(name, _)| name.starts_with('.')), "{said}: {files:?}");
            assert!(!root.join(&PARTS_FILE[1..]).exists() && root.join("roms/pack.7z").exists(), "{said}");
            if fs.stat("/roms").is_ok() {
                assert!(at > 8 && files.len() == 3, "{said}: {files:?}");
                break;
            }
        }
    }
}

#[test]
fn an_archive_joins_the_folders_that_are_there() {
    let (root, fs, state) = card("joins", "pack.7z", &seven_zip(b"large", 1 << 20));
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/mine.txt"), b"mine").unwrap();
    let beside = Unpack { is_into_folder: false, deletes_after: false };
    extract(&fs, &state, "/pack.7z", beside, Reach::Anywhere);
    assert!(last(&state).ends_with("EXTRACT pack.7z 10B"), "{}", last(&state));
    let mut names = Vec::new();
    walk(&root, "", &mut names);
    names.sort();
    let names: Vec<&str> = names.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["deep/er/big.bin", "docs/mine.txt", "docs/read me.txt", "pack.7z"]);
    assert!(root.join("empty").is_dir());
}

#[test]
fn nothing_is_extracted_over_a_name_that_does_not_read() {
    for (is_into_folder, unread) in [(true, "/pack"), (false, "/docs/read me.txt")] {
        let (root, inner, state) = card("unread", "pack.7z", &seven_zip(b"large", 1 << 20));
        std::fs::create_dir_all(root.join("docs")).unwrap();
        let at: Moment = Box::new(move |op| (op == Op::Stat(unread)).then_some(Act::Fail));
        let fs = Snag { inner, state: state.clone(), at };
        extract(&fs, &state, "/pack.7z", Unpack { is_into_folder, deletes_after: false }, Reach::Anywhere);
        assert!(last(&state).contains("EXTRACT pack.7z: access denied"), "{}", last(&state));
        assert!(!root.join("pack").exists() && !root.join("docs/read me.txt").exists());
    }
}
