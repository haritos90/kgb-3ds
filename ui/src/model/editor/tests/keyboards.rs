//! Ticked keyboards, the step between them, capitals and held letters.

use super::*;

const fn key(action: KeyAction, span: u8, skip: u8) -> KeyDef {
    KeyDef { action, span, skip }
}

const fn letter(character: char) -> KeyDef {
    key(KeyAction::Char(character), 4, 0)
}

const fn capital(letter: char, capital: char) -> Capital {
    Capital { letter, capital }
}

/// Made up: a capital given by hand, a held letter.
static TEST: Letters = Letters {
    code: "test",
    label: "абв",
    has_case: true,
    rows: [
        KeyRow { parts: 12, keys: &[letter('а'), letter('б'), letter('i')] },
        KeyRow { parts: 12, keys: &[key(KeyAction::Char('в'), 4, 2), letter('г')] },
        KeyRow { parts: 12, keys: &[key(KeyAction::Shift, 4, 0), letter('д'), letter('е')] },
        KeyRow { parts: 2, keys: &[key(KeyAction::Char('.'), 1, 0), key(KeyAction::Char(','), 1, 0)] },
    ],
    capitals: &[
        capital('i', 'İ'),
        capital('ä', 'Ä'),
        capital('á', 'Á'),
        capital('а', 'А'),
        capital('б', 'Б'),
        capital('в', 'В'),
        capital('г', 'Г'),
        capital('д', 'Д'),
        capital('е', 'Е'),
    ],
    held: &[HeldLetter { letter: 'а', offered: &[KeyAction::Char('ä'), KeyAction::Char('á')] }],
};

/// Made up: letters without capitals, so no Shift.
static PLAIN: Letters = Letters {
    code: "plain",
    label: "αβγ",
    has_case: false,
    rows: [
        KeyRow { parts: 4, keys: &[letter('α')] },
        KeyRow { parts: 4, keys: &[letter('β')] },
        KeyRow { parts: 4, keys: &[letter('γ')] },
        KeyRow { parts: 1, keys: &[key(KeyAction::Char('.'), 1, 0)] },
    ],
    capitals: &[],
    held: &[],
};

const LETTERS_KEY: Spot = Spot::Key { row: ROW_KEYS - 1, index: 0 };

fn ticked() -> Keyboard {
    Keyboard { keyboards: vec![ENGLISH, &TEST, &PLAIN], ..Keyboard::default() }
}

#[test]
fn with_english_alone_nothing_switches_or_changes() {
    let mut board = Keyboard::default();
    let before = board.clone();
    assert!(!board.can_switch() && !board.next_keyboard());
    assert_eq!(board.press(LETTERS_KEY), None);
    assert_eq!(board, before);
    assert_eq!((board.letters().code, board.letters().label), ("en", "abc"));
}

#[test]
fn the_open_letters_key_steps_round_the_ticked_keyboards() {
    let mut board = ticked();
    assert!(board.next_keyboard());
    assert_eq!((board.letters().label, board.rows()[0]), ("абв", TEST.rows[0]));
    assert_eq!(board.press(LETTERS_KEY), None);
    assert_eq!(board.letters().code, "plain");
    board.page = KeyPage::Digits;
    board.press(LETTERS_KEY);
    assert_eq!((board.page, board.letters().code), (KeyPage::Letters, "plain"), "another page's tap only opens it");
    board.press(LETTERS_KEY);
    assert_eq!(board.letters(), ENGLISH, "round to English");
}

#[test]
fn commands_and_the_ex_line_keep_english_letters() {
    let mut board = Keyboard { chosen: 1, ..ticked() };
    for vim in [VimBoard::Commands, VimBoard::Ex] {
        board.vim = Some(vim);
        assert_eq!((board.letters(), board.can_switch()), (ENGLISH, false), "{vim:?}");
        assert!(!board.next_keyboard() && board.press(LETTERS_KEY).is_none());
        assert_eq!(board.chosen, 1, "{vim:?} keeps the choice for later");
    }
    for vim in [None, Some(VimBoard::Insert), Some(VimBoard::Search)] {
        board.vim = vim;
        assert_eq!((board.letters().code, board.can_switch()), ("test", true), "{vim:?}");
    }
}

#[test]
fn shift_types_the_keyboard_s_capitals_and_leaves_with_its_case() {
    let mut board = Keyboard { chosen: 1, shift: Shift::Once, ..ticked() };
    assert_eq!(board.press(Spot::Key { row: 0, index: 2 }), Some(KeyAction::Char('İ')), "given by hand");
    assert_eq!(board.shift, Shift::Off);
    board.shift = Shift::Locked;
    assert_eq!(board.press(Spot::Key { row: 0, index: 0 }), Some(KeyAction::Char('А')));
    assert_eq!(board.typed('7'), '7');
    assert!(board.next_keyboard());
    assert_eq!((board.letters().code, board.shift), ("plain", Shift::Off));
    assert!(board.rows()[2].keys.iter().all(|key| key.action != KeyAction::Shift));
}

#[test]
fn a_held_letter_offers_its_variants_until_the_next_tap() {
    let mut board = Keyboard { chosen: 1, words: vec!["fast".to_string()], ..ticked() };
    let (held, plain) = (Spot::Key { row: 0, index: 0 }, Spot::Key { row: 0, index: 1 });
    assert!(!board.hold(plain) && board.held.is_none(), "б offers nothing");
    assert!(board.hold(held));
    assert_eq!((board.strip_keys(), board.strip_words().len()), (TEST.held[0].offered, 0));
    assert_eq!(board.press(Spot::Strip(1)), Some(KeyAction::Char('á')));
    assert_eq!((board.held, board.strip_words().len()), (None, 1), "the strip comes back");
    board.hold(held);
    board.shift = Shift::Once;
    assert_eq!(board.press(Spot::Strip(0)), Some(KeyAction::Char('Ä')));
    board.hold(held);
    assert_eq!((board.press(plain), board.held), (None, None), "a tap elsewhere only puts the strip back");
    board.hold(held);
    board.drop_held();
    assert_eq!(board.held, None);
    assert!(!Keyboard::default().hold(held), "English offers nothing");
}

#[test]
fn ticking_keeps_english_first_and_each_id_finds_its_letters() {
    let mut board = Keyboard { chosen: 1, ..ticked() };
    board.tick(&[KeyboardId::ENGLISH, KeyboardId::ENGLISH]);
    assert_eq!((board.keyboards.clone(), board.chosen), (vec![ENGLISH], 0));
    assert_eq!(LETTERS.len(), KeyboardId::ALL.len());
    for id in KeyboardId::ALL {
        assert_eq!(Letters::of(id).code, id.code());
    }
}
