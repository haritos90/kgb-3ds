//! The content hash: what it covers.

use super::bench::{Bench, bench};
use crate::saves::Hash;
use crate::storage::saves::tests::GAME;

/// The content hash of a backup made now.
fn content(bench: &Bench) -> Hash {
    bench.back_up().unwrap().info.unwrap().content
}

/// The save made again from `files` alone.
fn remake(bench: &Bench, files: &[(&str, &[u8])]) {
    std::fs::remove_dir_all(bench.shelf.save(GAME)).unwrap();
    bench.shelf.fill(GAME, files);
}

#[test]
fn equal_saves_hash_equal_whatever_order_they_were_made_in() {
    let bench = bench("content-order");
    let first = content(&bench);
    remake(&bench, &[("slot/2.sav", b"second"), ("main.sav", b"first")]);
    assert_eq!(content(&bench), first);
    assert_eq!(content(&bench), first);
}

#[test]
fn a_changed_byte_name_size_or_folder_changes_the_hash() {
    let bench = bench("content-changes");
    let base = content(&bench);
    let others: [&[(&str, &[u8])]; 6] = [
        &[("main.sav", b"firsT"), ("slot/2.sav", b"second")],
        &[("main.sav", b"first"), ("slot/2.sav", b"seconds")],
        &[("main.sav", b"first"), ("slot/3.sav", b"second")],
        &[("main.sav", b"first"), ("slot2.sav", b"second")],
        &[("main.sav", b"first")],
        &[("main.sav", b"first"), ("slot/2.sav", b"second"), ("more/x.sav", b"")],
    ];
    let mut seen = vec![base];
    for files in others {
        remake(&bench, files);
        let hash = content(&bench);
        assert!(!seen.contains(&hash), "{files:?}");
        seen.push(hash);
    }
}

#[test]
fn where_a_path_ends_and_its_bytes_begin_is_counted() {
    let bench = bench("content-split");
    remake(&bench, &[("ab", b"c")]);
    let one = content(&bench);
    remake(&bench, &[("a", b"bc")]);
    assert_ne!(content(&bench), one);
}

#[test]
fn an_empty_folder_and_an_empty_file_are_not_the_same_or_nothing() {
    let bench = bench("content-empty");
    remake(&bench, &[("main.sav", b"x")]);
    let plain = content(&bench);
    std::fs::create_dir_all(bench.shelf.save(GAME).join("empty")).unwrap();
    let with_folder = content(&bench);
    std::fs::remove_dir(bench.shelf.save(GAME).join("empty")).unwrap();
    std::fs::write(bench.shelf.save(GAME).join("empty"), b"").unwrap();
    let with_file = content(&bench);
    assert!(plain != with_folder && plain != with_file && with_folder != with_file);
}

#[test]
fn the_stored_hash_is_for_the_save_folder_alone() {
    let bench = bench("content-notes");
    let first = content(&bench);
    std::fs::write(bench.on_disk(&bench.back_up().unwrap().path).join("backup.ini"), b"changed").unwrap();
    assert_eq!(content(&bench), first);
}
