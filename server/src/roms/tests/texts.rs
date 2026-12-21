//! Mega Drive `.md` files read as text, not opened again.

use std::fs::File;
use std::time::{Duration, UNIX_EPOCH};

use super::*;

/// Text as long as `vectors()`.
const NOTES: &[u8] = b"# Notes\n";
/// The time the files keep when rewritten.
const WRITTEN: Duration = Duration::from_secs(1_700_000_000);

/// The card's `.md` files, each holding `bytes`, written at `WRITTEN`.
fn write(name: &str, files: &[&str], bytes: &[u8]) {
    write_at(name, files, bytes, WRITTEN);
}

/// The card's `.md` files, each holding `bytes`, written at `written`.
fn write_at(name: &str, files: &[&str], bytes: &[u8], written: Duration) {
    for file in files {
        let path = root(name).join(file);
        std::fs::write(&path, bytes).unwrap();
        File::options().write(true).open(&path).unwrap().set_modified(UNIX_EPOCH + written).unwrap();
    }
}

/// A scan of the card `name`, after `known`.
fn again(name: &str, known: &Scanned) -> Scanned {
    let fs = HostFs::new(root(name)).unwrap();
    let state = State::new(Settings::default());
    let job = state.begin(JobKind::TitleScan.into(), 0, Reach::Anywhere);
    scan(&fs, &Places::read(&fs), known, 1, &job.transfer)
}

#[test]
fn a_text_file_unchanged_is_not_opened_again() {
    assert_eq!(NOTES.len(), vectors().len());
    let names = ["roms/gen/Notes.md", "roms/gen/Racer.md"];
    card("texts-kept", &[(names[0], NOTES.to_vec()), (names[1], vectors())]);
    write("texts-kept", &names[..1], NOTES);
    let first = again("texts-kept", &Scanned::default());
    assert_eq!(first.roms.iter().map(|rom| rom.name()).collect::<Vec<_>>(), ["Racer"]);
    // Same size and time; read, it is now a game.
    write("texts-kept", &names[..1], &vectors());
    assert_eq!(again("texts-kept", &first).roms.len(), 1, "the text is not read again");
    assert_eq!(again("texts-kept", &Scanned::default()).roms.len(), 2, "read afresh, it is a game");
}

#[test]
fn a_remembered_text_file_that_changed_is_read_again() {
    let names = ["roms/gen/Grown.md", "roms/gen/Touched.md"];
    card("texts-changed", &[(names[0], NOTES.to_vec()), (names[1], NOTES.to_vec())]);
    write("texts-changed", &names, NOTES);
    let first = again("texts-changed", &Scanned::default());
    assert_eq!((first.roms.len(), first.texts.0.len()), (0, 2));
    // One grows; one keeps its size but is written later.
    write("texts-changed", &names[..1], &[vectors(), vectors()].concat());
    write_at("texts-changed", &names[1..], &vectors(), WRITTEN + Duration::from_secs(60));
    assert_eq!(again("texts-changed", &first).roms.len(), 2);
}

#[test]
fn past_its_bound_text_files_are_read_again() {
    let names: Vec<String> = (0..=TEXTS_MAX).map(|i| format!("roms/gen/Notes {i:03}.md")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let files: Vec<(&str, Vec<u8>)> = names.iter().map(|name| (*name, NOTES.to_vec())).collect();
    card("texts-bound", &files);
    write("texts-bound", &names, NOTES);
    let first = again("texts-bound", &Scanned::default());
    assert_eq!((first.roms.len(), first.texts.0.len()), (0, TEXTS_MAX));
    write("texts-bound", &names, &vectors());
    assert_eq!(again("texts-bound", &first).roms.len(), 1, "the one not remembered");
}
