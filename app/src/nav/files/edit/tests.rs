//! The editor on the bench, in and out.

mod entry;
mod held;
mod keys;
mod leaving;
mod nand;
mod saving;
mod warning;
mod withheld;

pub(in crate::nav) use self::nand::{press_keys, shown_keys, unlocks};
pub(in crate::nav) use self::warning::{NOTE, in_nand, in_nand_at};

use server::config::EditorKeys;
use ui::model::{Bottom, Key, KeyAction, Keyboard, Top, Touch};

use crate::nav::files::actions::Action;
use crate::nav::tests::{choose, files, prompt};
use crate::tests::Bench;
use crate::whole::FsExt;

pub(in crate::nav) const NAME: &str = "game.ini";
pub(in crate::nav) const PATH: &str = "/game.ini";
/// A small config, lines ending in LF.
pub(in crate::nav) const TEXT: &str = "; Pixel Quest\n[display]\nscale = 2\nshow_fps = true\n";

/// Files listing `NAME` among others; the editor not yet open.
pub(in crate::nav) fn listed(name: &str) -> Bench {
    let mut bench = files(name, &["notes.txt"]);
    bench.app.sd.write_all(PATH, TEXT.as_bytes()).unwrap();
    bench.nav.files.reload();
    bench.screens();
    bench
}

/// Lets the frames of a read or a save pass.
pub(in crate::nav) fn pump(bench: &mut Bench) {
    for _ in 0..4 {
        bench.screens();
    }
}

/// Opens `name` in the editor, as Options does.
pub(in crate::nav) fn open(bench: &mut Bench, name: &str) {
    choose(bench, name, Action::Edit);
    pump(bench);
}

/// `NAME` open in the editor.
pub(in crate::nav) fn editing(name: &str) -> Bench {
    let mut bench = listed(name);
    open(&mut bench, NAME);
    assert!(bench.nav.files.is_editing(), "the editor is open");
    bench
}

/// The text in the editor.
pub(in crate::nav) fn text(bench: &Bench) -> String {
    bench.nav.files.session.as_ref().map(|session| session.document.text().to_string()).expect("an open editor")
}

/// The file on the card.
pub(in crate::nav) fn on_card(bench: &Bench, path: &str) -> String {
    String::from_utf8(bench.app.sd.read_all(path).unwrap()).unwrap()
}

/// The keyboard on the touch screen.
pub(in crate::nav) fn keyboard(bench: &mut Bench) -> Keyboard {
    match bench.screens().1.body {
        Bottom::Keyboard(board) => board,
        _ => panic!("not the keyboard"),
    }
}

/// The row of the key typing `action`.
pub(in crate::nav) fn row_of(board: &Keyboard, action: KeyAction) -> usize {
    let spots = board.spots();
    spots.iter().position(|spot| board.def(*spot).is_some_and(|def| def.action == action)).expect("that key")
}

/// A tap on the key typing `letter`.
fn tap_letter(bench: &mut Bench, letter: char) {
    let row = row_of(&keyboard(bench), KeyAction::Char(letter));
    bench.tap(Touch::Row(row));
}

/// Types `typed` by touch, letter by letter.
pub(in crate::nav) fn type_by_touch(bench: &mut Bench, typed: &str) {
    typed.chars().for_each(|letter| tap_letter(bench, letter));
}

/// The editor's top screen.
pub(in crate::nav) fn page(bench: &mut Bench) -> ui::model::EditorPage {
    match bench.screens().0.body {
        Top::Editor(page) => page,
        _ => panic!("not the editor"),
    }
}

/// The question on the touch screen: title, name, lines.
fn asked(bench: &mut Bench) -> (String, String, Vec<String>) {
    crate::nav::tests::words(&prompt(bench))
}

/// Taps `character`, turning to the page that has it.
pub(in crate::nav) fn tap_char(bench: &mut Bench, character: char) {
    for _ in 0..4 {
        let board = keyboard(bench);
        let spots = board.spots();
        let found =
            spots.iter().position(|spot| board.def(*spot).is_some_and(|def| def.action == KeyAction::Char(character)));
        if let Some(row) = found {
            bench.tap(Touch::Row(row));
            return;
        }
        bench.press(Key::R);
    }
    panic!("no key for {character:?}");
}

/// Open with vim keys, a letter typed, back in Normal.
pub(in crate::nav) fn vim(name: &str) -> Bench {
    let mut bench = listed(name);
    bench.app.update_settings(|settings| settings.editor_keys = EditorKeys::Vim);
    open(&mut bench, NAME);
    tap_char(&mut bench, 'i');
    tap_char(&mut bench, 'q');
    bench.press(Key::B);
    bench
}
