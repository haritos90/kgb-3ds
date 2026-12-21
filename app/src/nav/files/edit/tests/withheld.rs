//! What a watching page sees of the editor.

use server::card::dirs;
use server::config::EditorKeys;
use server::mirror::Withheld;
use server::storage::SETTINGS_FILE;

use super::warning::{NOTE, in_nand};
use super::*;
use crate::nav::files::looks::Item;
use crate::nav::tests::confirm;

const BOTH: Withheld = Withheld { top: true, bottom: true };

/// What a page may see of the screens now.
fn judged(bench: &mut Bench) -> Withheld {
    let (top, bottom) = bench.screens();
    bench.nav.withheld(&top, &bottom)
}

/// The editor on `game.ini` of the card, with `keys` chosen.
fn card_editor(name: &str, keys: EditorKeys) -> Bench {
    let mut bench = listed(name);
    bench.app.update_settings(|settings| settings.editor_keys = keys);
    open(&mut bench, NAME);
    assert!(bench.nav.files.is_editing(), "the editor is open");
    bench
}

/// NAND's `NOTE` open in the editor, `keys` chosen.
fn nand_editor(name: &str, keys: EditorKeys) -> Bench {
    let mut bench = in_nand(name);
    bench.app.update_settings(|settings| settings.editor_keys = keys);
    open(&mut bench, NOTE);
    confirm(&mut bench);
    pump(&mut bench);
    assert!(bench.nav.files.is_editing(), "the editor is open");
    bench
}

/// `path` opens while the list shows the root.
fn begin(bench: &mut Bench, path: &str) {
    let item = Item { path: path.into(), size: 4, is_folder: false };
    assert!(bench.nav.files.begin_edit(&bench.app, item).is_none());
}

#[test]
fn a_card_files_editor_is_sent_with_its_words() {
    let mut bench = card_editor("sent-card", EditorKeys::Standard);
    assert_eq!(judged(&mut bench), Withheld::default());
    tap_letter(&mut bench, 'q');
    let (top, bottom) = bench.screens();
    assert!(matches!((&top.body, &bottom.body), (Top::Editor(_), Bottom::Keyboard(_))));
    assert_eq!(bench.nav.withheld(&top, &bottom), Withheld::default());
}

#[test]
fn a_file_of_the_internal_memory_is_withheld_on_both_screens() {
    let mut bench = nand_editor("withheld-nand", EditorKeys::Standard);
    let (top, bottom) = bench.screens();
    assert!(matches!((&top.body, &bottom.body), (Top::Editor(_), Bottom::Keyboard(_))));
    assert_eq!(bench.nav.withheld(&top, &bottom), BOTH);
    tap_letter(&mut bench, 'q');
    assert_eq!(judged(&mut bench), BOTH, "typed words too");
}

#[test]
fn the_settings_file_and_the_undo_space_are_withheld_while_the_editor_holds_them() {
    let undo = server::paths::join(dirs::UNDO, "notes.txt");
    for path in [SETTINGS_FILE, undo.as_str()] {
        let mut bench = listed("withheld-held");
        bench.app.sd.mkdirs(dirs::UNDO).unwrap();
        bench.app.sd.write_all(path, b"words").unwrap();
        assert_eq!(judged(&mut bench), Withheld::default(), "the list at the root");
        begin(&mut bench, path);
        assert_eq!(judged(&mut bench), BOTH, "{path} while it is read");
    }
    let mut bench = listed("withheld-held-card");
    begin(&mut bench, PATH);
    assert_eq!(judged(&mut bench), Withheld::default(), "a card file while it is read");
}

#[test]
fn the_word_strip_never_reaches_a_page_when_the_top_does_not() {
    for keys in [EditorKeys::Standard, EditorKeys::Vim] {
        for is_nand in [false, true] {
            let mut bench = if is_nand { nand_editor("strip-nand", keys) } else { card_editor("strip-card", keys) };
            let (top, bottom) = bench.screens();
            let Bottom::Keyboard(board) = &bottom.body else { panic!("not the keyboard") };
            assert_eq!(board.vim.is_some(), keys == EditorKeys::Vim, "{keys:?} reached the keys");
            assert!(matches!(top.body, Top::Editor(_)));
            let seen = bench.nav.withheld(&top, &bottom);
            assert_eq!(seen.top, seen.bottom, "{keys:?} in NAND: {is_nand}");
            assert_eq!(seen.top, is_nand, "{keys:?} in NAND: {is_nand}");
        }
    }
}
