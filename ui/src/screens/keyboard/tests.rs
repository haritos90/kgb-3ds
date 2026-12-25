use super::*;
use crate::model::LineField;

#[test]
fn the_strip_counts_only_the_words_that_fit() {
    let words = ["mono", "Moon", "Moonlit", "false"].map(String::from);
    assert_eq!(words_shown(Language::DEFAULT, None, &words), 3);
    assert_eq!(words_shown(Language::DEFAULT, None, &words[..2]), 2);
    assert_eq!(words_shown(Language::DEFAULT, Some(VimBoard::Insert), &words), 3, "Esc is B's key");
    assert_eq!(words_shown(Language::DEFAULT, Some(VimBoard::Commands), &words), 0, "commands take no words");
    for line in [VimBoard::Search, VimBoard::Ex] {
        assert_eq!(words_shown(Language::DEFAULT, Some(line), &words), 0, "the line takes no words");
    }
}

fn boards() -> Vec<Keyboard> {
    let words = vec!["false".to_string(), "fast".to_string(), "filter".to_string()];
    let file = Keyboard { words, can_save: true, ..Keyboard::default() };
    let boards = [file, typing("quarry")].into_iter();
    boards.flat_map(|board| KeyPage::ALL.map(|page| Keyboard { page, ..board.clone() })).collect()
}

/// The keys of one line that holds `text`.
fn typing(text: &str) -> Keyboard {
    Keyboard { line: Some(LineField::new(text, "Search", 64)), can_save: true, ..Keyboard::default() }
}

fn reached(board: &Keyboard, x: i32, y: i32) -> Option<Spot> {
    match board.touch(Language::DEFAULT, x, y)? {
        Touch::Row(at) => board.spots().get(at).copied(),
        _ => None,
    }
}

#[test]
fn a_tap_on_a_key_s_middle_or_its_gap_reaches_that_key() {
    for board in boards() {
        for (line, row) in board.rows().into_iter().enumerate() {
            for i in 0..row.keys.len() {
                let cell = cell(row, line, i);
                let spot = Some(Spot::Key { row: line, index: i });
                for (x, y) in [
                    (cell.x + cell.w / 2, cell.y + cell.h / 2),
                    (cell.x, cell.y),
                    (cell.right() - 1, cell.bottom() - 1),
                ] {
                    assert_eq!(reached(&board, x, y), spot, "{:?} {spot:?} at {x},{y}", board.page);
                }
            }
        }
    }
}

#[test]
fn the_blank_ends_of_a_row_reach_its_nearest_key() {
    let board = Keyboard::default();
    let action = |x: i32, y: i32| reached(&board, x, y).and_then(|spot| board.def(spot)).map(|key| key.action);
    let middle = |line: usize| cell(board.rows()[line], line, 0).y + KEY_PITCH / 2;
    assert_eq!(action(0, middle(1)), Some(KeyAction::Char('a')));
    assert_eq!(action(BOTTOM.0 - 1, middle(1)), Some(KeyAction::Char('l')));
    let digits = Keyboard { page: KeyPage::Digits, ..Keyboard::default() };
    let gap = BOTTOM.0 * 9 / 16 + 2;
    let tapped = reached(&digits, gap, middle(0)).and_then(|spot| digits.def(spot)).map(|key| key.action);
    assert_eq!(tapped, Some(KeyAction::Char('3')));
}

#[test]
fn faces_keep_a_finger_s_size_and_stay_on_the_screen() {
    for board in boards() {
        for (line, row) in board.rows().into_iter().enumerate() {
            for i in 0..row.keys.len() {
                let cell = cell(row, line, i);
                let face = face(cell);
                let least = if board.page == KeyPage::Letters && line < 4 { (28, 32) } else { (36, 40) };
                assert!(face.w >= least.0 && face.h == 36, "{:?} row {line} key {i}: {face:?}", board.page);
                assert!(cell.w >= least.1 && cell.h >= KEY_PITCH, "{:?} row {line} key {i}: {cell:?}", board.page);
                assert!(face.x >= 0 && face.right() <= BOTTOM.0 && face.bottom() <= BOTTOM.1);
            }
        }
    }
}

#[test]
fn words_fit_between_back_and_save_and_answer_taps() {
    let board = &boards()[0];
    let save = save(Language::DEFAULT, board).area;
    let faces = strip_faces(board, save.x).words;
    assert_eq!(faces.len(), board.words.len());
    assert!(faces.iter().all(|face| face.x > BACK.right() && face.right() < save.x));
    let middle = |face: Rect| (face.x + face.w / 2, face.y + face.h / 2);
    let (x, y) = middle(faces[1]);
    assert_eq!(board.touch(Language::DEFAULT, x, y), Some(Touch::Row(1)));
    assert_eq!(board.touch(Language::DEFAULT, 0, 0), Some(Touch::Key(Key::B)));
    assert_eq!(board.touch(Language::DEFAULT, BOTTOM.0 - 1, 0), Some(Touch::Key(Key::Y)));
}

#[test]
fn a_line_is_cleared_by_its_cross_and_ended_by_done_or_cancel() {
    let board = typing("quarry");
    let done = save(Language::DEFAULT, &board).area;
    let cross = field::cross_face(&board, done.x).expect("a cross");
    assert!(cross.x > BACK.right() && cross.right() < done.x && cross.w >= STRIP_KEY);
    let (x, y) = (cross.x + cross.w / 2, cross.y + cross.h / 2);
    assert_eq!(reached(&board, x, y), Some(Spot::Clear));
    assert_eq!(board.clone().press(Spot::Clear), Some(KeyAction::Clear));
    assert_eq!(reached(&board, BACK.right() + 20, y), None, "the text itself is no key");
    assert_eq!(reached(&typing(""), x, y), None, "an empty line has nothing to clear");
    assert_eq!(board.touch(Language::DEFAULT, 0, 0), Some(Touch::Key(Key::B)));
    assert_eq!(board.touch(Language::DEFAULT, BOTTOM.0 - 1, 0), Some(Touch::Key(Key::Y)));
}

#[test]
fn a_line_has_the_system_keyboard_s_key_in_place_of_tab_enter_and_undo() {
    let actions = |board: Keyboard| -> Vec<KeyAction> {
        let pages = KeyPage::ALL.map(|page| Keyboard { page, ..board.clone() });
        pages.iter().flat_map(Keyboard::rows).flat_map(|row| row.keys).map(|key| key.action).collect()
    };
    let (line, file) = (actions(typing("")), actions(Keyboard::default()));
    for action in [KeyAction::Enter, KeyAction::Tab, KeyAction::Undo, KeyAction::Redo] {
        assert!(!line.contains(&action) && file.contains(&action), "{action:?}");
    }
    assert!(line.contains(&KeyAction::System) && !file.contains(&KeyAction::System));
    let mark = |action: &KeyAction| matches!(action, KeyAction::Char(_));
    assert!(file.iter().filter(|action| mark(action)).all(|each| line.contains(each)), "a line types every character");
}

#[test]
fn the_command_strip_fits_its_six_keys_and_answers_taps() {
    let board = Keyboard { vim: Some(VimBoard::Commands), can_save: true, ..boards()[0].clone() };
    let save = save(Language::DEFAULT, &board).area;
    let faces = strip_faces(&board, save.x);
    assert_eq!((faces.keys.len(), faces.words.len()), (board.strip_keys().len(), 0));
    assert!(faces.keys.iter().all(|face| face.x > BACK.right() && face.right() < save.x));
    for (i, face) in faces.keys.iter().enumerate() {
        let (x, y) = (face.x + face.w / 2, face.y + face.h / 2);
        assert_eq!(board.touch(Language::DEFAULT, x, y), Some(Touch::Row(i)), "strip key {i}");
    }
}
#[test]
fn b_s_key_reads_what_b_does_in_one_place() {
    let locale = Locale { language: Language::DEFAULT, marks: Language::DEFAULT.marks() };
    let key = |vim, back| {
        let board = Keyboard { vim, back, ..Keyboard::default() };
        let shape = board.shape(locale);
        (shape.controls[0].key, shape.controls[0].label.to_string(), shape.controls[0].area)
    };
    let (closing, escaping) = (key(Some(VimBoard::Commands), Back::Close), key(Some(VimBoard::Insert), Back::Escape));
    assert_eq!((closing.1.as_str(), escaping.1.as_str()), ("Exit", "Esc"));
    assert_eq!((closing.0, closing.2), (Key::B, escaping.2), "one place in both");
    assert_eq!(key(None, Back::Close).2, BACK, "standard keys keep the back arrow");
    for (vim, back) in
        [(None, Back::Close), (Some(VimBoard::Commands), Back::Close), (Some(VimBoard::Ex), Back::Escape)]
    {
        let board = Keyboard { vim, back, ..Keyboard::default() };
        let middle = (BACK.x + BACK.w / 2, BACK.y + BACK.h / 2);
        assert_eq!(board.touch(Language::DEFAULT, middle.0, middle.1), Some(Touch::Key(Key::B)), "{vim:?}");
    }
}
#[test]
fn the_d_pad_lights_vim_s_moves_only_where_letters_move() {
    let commands = Keyboard { vim: Some(VimBoard::Commands), ..Keyboard::default() };
    let lit = ['h', 'j', 'k', 'l'].map(|letter| key_of(&commands, Some(KeyAction::Char(letter))));
    assert_eq!(lit, [Some(Key::Left), Some(Key::Down), Some(Key::Up), Some(Key::Right)]);
    assert_eq!(key_of(&commands, Some(KeyAction::Char('w'))), None);
    let shifted = Keyboard { shift: Shift::Once, ..commands.clone() };
    for board in [Keyboard::default(), Keyboard { vim: Some(VimBoard::Insert), ..Keyboard::default() }, shifted] {
        assert_eq!(key_of(&board, Some(KeyAction::Char('j'))), None, "{:?} {:?}", board.vim, board.shift);
    }
}

#[test]
fn a_held_button_lights_the_key_it_presses() {
    let one = Keyboard::default();
    assert_eq!(key_of(&one, Some(KeyAction::Enter)), Some(Key::A));
    assert_eq!(key_of(&one, Some(KeyAction::Shift)), Some(Key::Select));
    let letters = Some(KeyAction::Page(KeyPage::Letters));
    assert_eq!(key_of(&one, letters), None, "START has no keyboard to step to");
    let second: &'static crate::model::Letters =
        Box::leak(Box::new(crate::model::Letters { code: "second", ..*crate::model::ENGLISH }));
    let two = Keyboard { keyboards: vec![crate::model::ENGLISH, second], ..Keyboard::default() };
    assert_eq!(key_of(&two, letters), Some(Key::Start));
    let digits = Keyboard { page: KeyPage::Digits, ..two };
    assert_eq!(key_of(&digits, letters), Some(Key::L), "another page's key lights for L");
}
