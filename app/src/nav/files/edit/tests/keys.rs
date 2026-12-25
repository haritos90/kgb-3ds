//! Every key and touch reaches the text.

use server::config::EditorKeys;
use ui::model::{ENGLISH, Held, HeldLetter, Key, KeyPage, Letters, Shift, Spot, Touch};

use super::*;
use crate::buttons::Buttons;
use crate::nav::{Flow, Keys, light};
use crate::tests::wait_until;

/// The line's text before the caret, and the caret.
fn caret(bench: &mut Bench) -> (usize, usize) {
    let page = page(bench);
    (page.line, page.column)
}

#[test]
fn touching_letters_types_them_and_marks_the_file_unsaved() {
    let mut bench = editing("keys-touch");
    assert!(!page(&mut bench).is_unsaved);
    type_by_touch(&mut bench, "qz");
    assert_eq!(text(&bench), format!("qz{TEXT}"));
    let after = page(&mut bench);
    assert_eq!((after.line, after.column, after.is_unsaved), (1, 3, true));
    assert!(keyboard(&mut bench).can_save, "Save answers once something is unsaved");
}

#[test]
fn the_buttons_do_what_the_key_line_says() {
    let mut bench = editing("keys-buttons");
    bench.press(Key::A);
    assert_eq!(text(&bench), format!("\n{TEXT}"), "A is Enter");
    assert_eq!(caret(&mut bench), (2, 1));
    bench.press(Key::X);
    assert_eq!(text(&bench), TEXT, "X is Backspace");
    bench.press(Key::Right);
    bench.press(Key::Right);
    assert_eq!(caret(&mut bench), (1, 3));
    bench.press(Key::Down);
    let (line, column) = caret(&mut bench);
    assert_eq!(line, 2, "Down moves a row; the place across is kept in pixels");
    bench.press(Key::Left);
    assert_eq!(caret(&mut bench), (2, column - 1));
    bench.press(Key::Up);
    assert_eq!(caret(&mut bench).0, 1);
}

#[test]
fn select_steps_the_shift_and_l_and_r_step_the_pages() {
    let mut bench = editing("keys-shift");
    let shifts: Vec<Shift> = (0..3)
        .map(|_| {
            bench.press(Key::Select);
            keyboard(&mut bench).shift
        })
        .collect();
    assert_eq!(shifts, [Shift::Once, Shift::Locked, Shift::Off]);
    assert_eq!(text(&bench), TEXT, "the shift types nothing");
    bench.press(Key::R);
    assert_eq!(keyboard(&mut bench).page, KeyPage::Digits);
    bench.press(Key::L);
    bench.press(Key::L);
    assert_eq!(keyboard(&mut bench).page, KeyPage::Move, "the pages wrap");
}

#[test]
fn start_steps_ticked_keyboards_and_otherwise_leaves() {
    let mut bench = editing("keys-start");
    let second: &'static Letters = Box::leak(Box::new(Letters { code: "second", ..*ENGLISH }));
    bench.nav.files.session.as_mut().unwrap().keyboard.keyboards = vec![ENGLISH, second];
    let before = keyboard(&mut bench).chosen;
    assert!(matches!(bench.press(Key::Start), Flow::Stay));
    assert_ne!(keyboard(&mut bench).chosen, before, "START stepped the keyboard");
    assert!(bench.nav.files.is_editing());
    bench.nav.files.session.as_mut().unwrap().keyboard.keyboards = vec![ENGLISH];
    assert!(matches!(bench.press(Key::Start), Flow::Exit), "with one keyboard START leaves");
}

#[test]
fn the_circle_pad_scrolls_rows_and_leaves_the_caret() {
    let mut bench = listed("keys-stick");
    let long = "line\n".repeat(60);
    bench.app.sd.write_all("/long.txt", long.as_bytes()).unwrap();
    bench.nav.files.reload();
    bench.screens();
    open(&mut bench, "long.txt");
    assert!(bench.nav.files.is_editing());
    let none = Buttons::empty();
    let before = page(&mut bench).rows.first;
    // Past the caret's own row, so it leaves the view.
    wait_until(
        || {
            bench.keys(&Keys::new(none, none, none, (none, -140), None));
            page(&mut bench).rows.first > before
        },
        "the rows never scrolled",
    );
    let after = page(&mut bench);
    assert_eq!((after.line, after.column), (1, 1), "the caret stayed on its row");
    assert_eq!(after.caret, None, "the caret is scrolled out of view");
    assert!(!after.is_unsaved);
}

#[test]
fn an_idle_frame_changes_nothing_and_asks_for_no_redraw() {
    let mut bench = editing("keys-idle");
    let none = Buttons::empty();
    assert!(matches!(bench.keys(&Keys::new(none, none, none, (none, 0), None)), Flow::Still));
}

#[test]
fn a_held_button_lights_where_the_key_line_names_it_and_the_pad_lights_always() {
    let mut bench = editing("keys-lit");
    for key in [Key::A, Key::B, Key::L, Key::R, Key::X, Key::Right, Key::Start] {
        let (top, bottom) = light(Some(Held::Key(key)), bench.screens());
        assert_eq!((top.held, bottom.held), (Some(key), Some(Held::Key(key))), "{key:?}");
    }
    assert!(matches!(bench.screens().1.body, Bottom::Keyboard(_)));
}

#[test]
fn a_touched_key_lights_through_the_keyboard_until_it_lifts() {
    let mut bench = editing("keys-touched");
    let row = row_of(&keyboard(&mut bench), KeyAction::Char('a'));
    let (_, bottom) = light(Some(Held::Spot(row)), bench.screens());
    let Bottom::Keyboard(board) = bottom.body else { panic!("not the keyboard") };
    assert_eq!(board.pressed, Some(board.spots()[row]));
    let (_, bottom) = light(None, bench.screens());
    let Bottom::Keyboard(board) = bottom.body else { panic!("not the keyboard") };
    assert_eq!(board.pressed, None);
}

#[test]
fn holding_a_letter_offers_its_others_and_a_tap_on_one_types_it() {
    let mut bench = editing("keys-hold");
    let offers = [HeldLetter { letter: 'e', offered: &[KeyAction::Char('é'), KeyAction::Char('è')] }];
    let own: &'static Letters = Box::leak(Box::new(Letters { held: Box::leak(Box::new(offers)), ..*ENGLISH }));
    bench.nav.files.session.as_mut().unwrap().keyboard.keyboards = vec![own];
    let row = row_of(&keyboard(&mut bench), KeyAction::Char('e'));
    bench.tap(Touch::Hold(row));
    let board = keyboard(&mut bench);
    assert_eq!(board.held, Some('e'));
    let offer = board.spots().iter().position(|spot| matches!(spot, Spot::Strip(_))).expect("an offer");
    bench.tap(Touch::Row(offer));
    assert_eq!(keyboard(&mut bench).held, None, "the offers go once one is typed");
    assert_eq!(text(&bench), format!("é{TEXT}"));
}

/// The keys the touch screen shows: vim's mode, or none.
fn vim_mode(bench: &mut Bench) -> Option<ui::model::VimBoard> {
    keyboard(bench).vim
}

#[test]
fn the_editor_keys_setting_applies_the_next_time_the_editor_opens() {
    let mut bench = listed("keys-setting");
    open(&mut bench, NAME);
    assert_eq!(vim_mode(&mut bench), None, "Standard until chosen");
    bench.app.update_settings(|settings| settings.editor_keys = EditorKeys::Vim);
    pump(&mut bench);
    assert_eq!(vim_mode(&mut bench), None, "the open file keeps its keys");
    bench.press(Key::B);
    open(&mut bench, NAME);
    assert_eq!(vim_mode(&mut bench), Some(ui::model::VimBoard::Commands), "Vim from the next open");
    bench.app.update_settings(|settings| settings.editor_keys = EditorKeys::Standard);
    bench.press(Key::B);
    assert!(!bench.nav.files.is_editing());
    open(&mut bench, NAME);
    assert_eq!(vim_mode(&mut bench), None, "and Standard again");
}
