//! Files opened from a card into the editor, then saved.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use std::path::PathBuf;

use server::config::Settings;
use server::host::HostFs;
use server::state::{Reach, State};
use server::text::edit::{Draft, Over, Saved, open, save};
use ui::edit::Document;
use ui::model::{CaretMove, KeyAction};
use ui::screens::EDITOR_LAYOUT;

const PATH: &str = "/games/settings.ini";

/// Files as found: marks, line ends, tabs, no last end.
const FOUND: [&[u8]; 6] = [
    b"",
    b"\xEF\xBB\xBF[display]\r\nscale = 2\r\nshow_fps = true\r\n",
    b"[display]\nscale = 2\nshow_fps = true",
    b"mixed = 1\r\nends = 2\nhere = 3\r\n",
    b"\tindented = yes\n\n\nname = Caf\xC3\xA9 cr\xC3\xA8me\n",
    "decomposed = Cafe\u{301}\nfamily = \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}".as_bytes(),
];

/// Every key of the Move page, then back again.
const MOTIONS: [CaretMove; 12] = [
    CaretMove::FileEnd,
    CaretMove::Up,
    CaretMove::WordLeft,
    CaretMove::LineStart,
    CaretMove::PageUp,
    CaretMove::Right,
    CaretMove::Down,
    CaretMove::WordRight,
    CaretMove::LineEnd,
    CaretMove::PageDown,
    CaretMove::Left,
    CaretMove::FileStart,
];

fn card(name: &str, bytes: &[u8]) -> (PathBuf, HostFs) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/edit-files").join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("games")).unwrap();
    std::fs::write(root.join(&PATH[1..]), bytes).unwrap();
    (root.clone(), HostFs::new(&root).unwrap())
}

/// Opens `PATH`, lets `edit` change it, saves; the bytes after.
fn round_trip(name: &str, bytes: &[u8], edit: impl Fn(&mut Document)) -> Vec<u8> {
    let (root, fs) = card(name, bytes);
    let state = State::new(Settings::default());
    let opened = open(&fs, &state, PATH).unwrap();
    let mut document = Document::new(opened.text.clone(), opened.most_text(), &EDITOR_LAYOUT);
    edit(&mut document);
    let (text, has_bom, seen) = (document.text(), opened.has_bom, opened.seen);
    let draft = Draft { path: PATH, text, has_bom, seen, reach: Reach::Anywhere };
    let saved = save(&fs, &state, &draft, Over::Unchanged).unwrap();
    assert!(matches!(saved, Saved::Done { undo: Some(_), .. }), "{saved:?}");
    std::fs::read(root.join(&PATH[1..])).unwrap()
}

#[test]
fn a_file_moved_through_and_saved_untouched_keeps_every_byte() {
    for (i, bytes) in FOUND.into_iter().enumerate() {
        let after = round_trip(&format!("untouched-{i}"), bytes, |document| {
            for motion in MOTIONS.iter().cycle().take(48) {
                document.move_caret(*motion);
            }
            assert!(!document.is_unsaved());
        });
        assert_eq!(after, bytes, "{i}");
    }
}

#[test]
fn typing_undone_by_hand_saves_the_same_bytes() {
    for (i, bytes) in FOUND.into_iter().enumerate() {
        let after = round_trip(&format!("retyped-{i}"), bytes, |document| {
            document.move_caret(CaretMove::Down);
            assert!(document.type_text("key = 1") && document.apply(KeyAction::Enter));
            (0..8).for_each(|_| assert!(document.backspace()));
            assert!(document.is_unsaved());
        });
        assert_eq!(after, bytes, "{i}");
    }
}

#[test]
fn a_swapped_value_changes_only_that_word() {
    let after = round_trip("swapped", FOUND[1], |document| {
        let at = document.text().find("true").unwrap() + 1;
        document.put_caret(at);
        let offered = document.word_strip();
        assert_eq!(offered[0], "false");
        assert!(document.put_word(&offered[0]));
    });
    assert_eq!(after, b"\xEF\xBB\xBF[display]\r\nscale = 2\r\nshow_fps = false\r\n");
}

#[test]
fn a_full_file_holds_its_cap_and_a_bounded_row_table() {
    const CAP: usize = 64 << 10;
    let line = "volume = 80 ; how loud the music plays\r\n";
    let config = Document::new(line.repeat(CAP / line.len()), CAP, &EDITOR_LAYOUT);
    assert!(config.held_bytes() < CAP + (32 << 10), "{}", config.held_bytes());
    let breaks = Document::new("\n".repeat(CAP - 1), CAP, &EDITOR_LAYOUT);
    assert!(breaks.held_bytes() <= CAP + (1 << 20), "{}", breaks.held_bytes());
}
