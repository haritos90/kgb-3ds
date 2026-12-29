use super::*;

mod keyboards;

/// Each page of the keyboard.
fn boards() -> Vec<Keyboard> {
    KeyPage::ALL.map(|page| Keyboard { page, ..Keyboard::default() }).to_vec()
}

fn typed_on(board: &Keyboard) -> String {
    let actions = board.rows().into_iter().flat_map(|row| row.keys.iter().map(|key| key.action));
    actions.filter_map(|action| if let KeyAction::Char(character) = action { Some(character) } else { None }).collect()
}

#[test]
fn every_row_fills_its_width_and_no_key_overlaps() {
    for board in boards() {
        for keys in board.rows() {
            let used: u8 = keys.keys.iter().map(|key| key.skip + key.span).sum();
            assert!(used <= keys.parts && keys.parts - used <= 2, "{:?}: {used} of {}", board.page, keys.parts);
            let starts: Vec<u8> = (0..keys.keys.len()).map(|i| keys.start(i)).collect();
            assert!(starts.windows(2).all(|pair| pair[0] < pair[1]));
        }
    }
}

#[test]
fn the_letters_lie_as_a_computer_s() {
    let board = Keyboard::default();
    let rows: Vec<String> = board.rows()[..4]
        .iter()
        .map(|row| row.keys.iter().filter_map(|key| if let KeyAction::Char(at) = key.action { Some(at) } else { None }))
        .map(String::from_iter)
        .collect();
    assert_eq!(rows, ["qwertyuiop", "asdfghjkl", "zxcvbnm,", "./_-=:\"#"]);
    assert_eq!(board.def(Spot::Key { row: 2, index: 0 }).map(|key| key.action), Some(KeyAction::Shift));
}

#[test]
fn every_letter_and_config_mark_has_a_key() {
    let marks = "=:;#/\\.,_-\"'[]{}()<>|*+%!?@~$&";
    let letters = typed_on(&Keyboard::default());
    assert!(('a'..='z').all(|letter| letters.contains(letter)), "{letters}");
    let marked = typed_on(&Keyboard { page: KeyPage::Marks, ..Keyboard::default() });
    assert!(marks.chars().all(|mark| marked.contains(mark)), "{marked}");
    let digits = typed_on(&Keyboard { page: KeyPage::Digits, ..Keyboard::default() });
    assert!(('0'..='9').chain('a'..='f').all(|digit| digits.contains(digit)), "{digits}");
}

#[test]
fn the_commonest_config_marks_sit_beside_the_letters() {
    let letters = typed_on(&Keyboard::default());
    assert!("=./_-".chars().all(|mark| letters.contains(mark)), "{letters}");
}

#[test]
fn shift_capitals_one_letter_then_all_then_none() {
    let mut board = Keyboard::default();
    let shift = Spot::Key { row: 2, index: 0 };
    let first = Spot::Key { row: 0, index: 0 };
    let dot = Spot::Key { row: 3, index: 0 };
    assert_eq!(board.press(shift), None);
    assert_eq!((board.press(dot), board.shift), (Some(KeyAction::Char('.')), Shift::Once));
    assert_eq!((board.press(first), board.shift), (Some(KeyAction::Char('Q')), Shift::Off));
    board.press(shift);
    board.press(shift);
    assert_eq!([board.press(first), board.press(first)], [Some(KeyAction::Char('Q')); 2]);
    assert_eq!(board.shift, Shift::Locked);
    board.press(shift);
    assert_eq!((board.press(first), board.shift), (Some(KeyAction::Char('q')), Shift::Off));
}

#[test]
fn a_tab_opens_its_page_and_l_r_go_round() {
    let mut board = Keyboard::default();
    assert_eq!(board.press(Spot::Key { row: 4, index: 3 }), None);
    assert_eq!(board.page, KeyPage::Move);
    assert_eq!((KeyPage::Letters.step(-1), KeyPage::Move.step(1)), (KeyPage::Move, KeyPage::Letters));
    assert_eq!(board.press(Spot::Key { row: 4, index: 5 }), Some(KeyAction::Backspace));
}

#[test]
fn the_strip_offers_commands_in_normal_and_words_in_insert() {
    let words = vec!["false".to_string(), "fast".to_string()];
    let board = |vim| Keyboard { vim, words: words.clone(), ..Keyboard::default() };
    let commands = board(Some(VimBoard::Commands));
    assert!(commands.strip_words().is_empty());
    let strip: Vec<KeyAction> = commands.strip_keys().to_vec();
    assert_eq!(strip[..3], [KeyAction::Char('0'), KeyAction::Char('^'), KeyAction::Char('$')]);
    assert_eq!(strip[3..], [KeyAction::Char('{'), KeyAction::Char('}'), KeyAction::Char('?')]);
    let insert = board(Some(VimBoard::Insert));
    assert_eq!((insert.strip_keys().len(), insert.strip_words().len()), (0, 2));
    for line in [board(Some(VimBoard::Search)), board(Some(VimBoard::Ex))] {
        assert_eq!((line.strip_keys().len(), line.strip_words().len()), (0, 0));
        assert!(!line.is_command_mode());
    }
    assert_eq!((board(None).strip_keys().len(), board(None).strip_words().len()), (0, 2));
    assert!(commands.is_command_mode() && !insert.is_command_mode());
}

#[test]
fn a_tap_presses_a_strip_key_and_the_strip_comes_first() {
    let mut board = Keyboard { vim: Some(VimBoard::Commands), ..Keyboard::default() };
    assert_eq!(board.press(Spot::Strip(3)), Some(KeyAction::Char('{')));
    assert_eq!(board.press(Spot::Strip(5)), Some(KeyAction::Char('?')));
    assert_eq!(board.press(Spot::Strip(6)), None);
    assert_eq!(board.spots().count(), 6 + 10 + 9 + 9 + 8 + 6);
    let words = vec!["false".to_string(), "fast".to_string()];
    let typing = Keyboard { words, ..Keyboard::default() };
    assert!(typing.spots().take(3).eq([Spot::Word(0), Spot::Word(1), Spot::Key { row: 0, index: 0 }]));
    assert_eq!(typing.spots().count(), 2 + 10 + 9 + 9 + 8 + 6);
}

#[test]
fn spot_at_and_spot_index_match_spots_across_all_modes() {
    let line = Some(LineField { text: "abc".into(), caret: 3, hint: "", most: 64 });
    let words = vec!["alpha".into(), "beta".into()];
    let mut held = Keyboard { line: line.clone(), words: words.clone(), ..Keyboard::default() };
    held.held = Some('a');
    let cases = [
        Keyboard::default(),
        Keyboard { vim: Some(VimBoard::Commands), words: words.clone(), ..Keyboard::default() },
        Keyboard { vim: Some(VimBoard::Insert), words: words.clone(), ..Keyboard::default() },
        Keyboard { line, words, ..Keyboard::default() },
        Keyboard { page: KeyPage::Digits, ..Keyboard::default() },
        Keyboard { page: KeyPage::Marks, ..Keyboard::default() },
        Keyboard { page: KeyPage::Move, ..Keyboard::default() },
        held,
    ];
    for board in &cases {
        let spots: Spots = board.spots();
        let all: Vec<Spot> = spots.collect();
        for (index, &spot) in all.iter().enumerate() {
            assert_eq!(board.spot_at(index), Some(spot));
            assert_eq!(board.spot_index(spot), Some(index));
        }
        assert_eq!(board.spot_at(all.len()), None);
        assert_eq!(board.spot_index(Spot::Strip(board.strip_keys().len())), None);
        assert_eq!(board.spot_index(Spot::Word(board.strip_words().len())), None);
        assert_eq!(board.spot_index(Spot::Key { row: ROW_KEYS, index: 0 }), None);
        assert_eq!(board.spot_index(Spot::Key { row: 0, index: 99 }), None);
        if board.strip_line().is_none() {
            assert_eq!(board.spot_index(Spot::Clear), None);
        }
    }
}
