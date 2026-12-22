use std::sync::atomic::{AtomicUsize, Ordering};

use super::super::Layout;
use super::super::tests::{Fixed, MOST, open};
use super::*;
use crate::model::{Band, KeyAction, VimBoard};

/// Keys a second apart unless said, as typed into `vim`.
fn press(vim: &mut Vim, document: &mut Document, keys: &str) {
    for (i, character) in keys.chars().enumerate() {
        let key = match character {
            '⎋' => VimKey::Escape,
            '⌫' => VimKey::Backspace,
            '⏎' => VimKey::NewLine,
            '⌦' => VimKey::Delete,
            _ => VimKey::Char(character),
        };
        vim.press(document, key, i as u64 * (JJ_WAIT_MS + 1));
    }
}

#[test]
fn jj_in_time_leaves_insert_taking_back_the_first_j() {
    let (mut document, mut vim) = (open("one\n"), Vim::new());
    press(&mut vim, &mut document, "Ai");
    vim.press(&mut document, VimKey::Char('j'), 10_000);
    assert_eq!((document.text(), vim.mode()), ("oneij\n", VimMode::Insert), "the first j shows");
    vim.press(&mut document, VimKey::Char('j'), 10_000 + JJ_WAIT_MS);
    assert_eq!((document.text(), document.caret(), vim.mode()), ("onei\n", 3, VimMode::Normal));
    vim.press(&mut document, VimKey::Char('.'), 20_000);
    assert_eq!(document.text(), "oneii\n", "the change repeats without its jj");
}

#[test]
fn a_late_or_moved_second_j_types_both() {
    let (mut document, mut vim) = (open("one\n"), Vim::new());
    press(&mut vim, &mut document, "ijj");
    assert_eq!((document.text(), vim.mode()), ("jjone\n", VimMode::Insert));
    vim.press(&mut document, VimKey::Char('j'), 100_000);
    vim.press(&mut document, VimKey::Move(CaretMove::Left), 100_001);
    vim.press(&mut document, VimKey::Char('j'), 100_002);
    assert_eq!((document.text(), vim.mode()), ("jjjjone\n", VimMode::Insert));
}

#[test]
fn jj_alone_changes_nothing_and_leaves_nothing_to_undo() {
    let (mut document, mut vim) = (open("one\n"), Vim::new());
    vim.press(&mut document, VimKey::Char('i'), 0);
    vim.press(&mut document, VimKey::Char('j'), 1);
    vim.press(&mut document, VimKey::Char('j'), 2);
    assert_eq!((document.text(), vim.mode()), ("one\n", VimMode::Normal));
    assert!(!document.is_unsaved() && !document.can_undo());
}

#[test]
fn an_unknown_command_does_nothing_and_clears_what_waits() {
    let (mut document, mut vim) = (open("one two\n"), Vim::new());
    for keys in ["Q", "dq", "2cz", "gq", "y⏎", "d⌦", "⏎", "⌦", "ZZ"] {
        press(&mut vim, &mut document, keys);
        assert_eq!((document.text(), document.caret(), vim.pending()), ("one two\n", 0, String::new()), "{keys}");
        assert_eq!(vim.mode(), VimMode::Normal, "{keys}");
    }
    press(&mut vim, &mut document, "dzw");
    assert_eq!((document.text(), document.caret()), ("one two\n", 4), "w moves after the dropped d");
}

#[test]
fn what_waits_is_shown_as_typed() {
    let (mut document, mut vim) = (open("one two\n"), Vim::new());
    press(&mut vim, &mut document, "2d3");
    assert_eq!(vim.pending(), "2d3");
    press(&mut vim, &mut document, "i");
    assert_eq!(vim.pending(), "2d3i");
    press(&mut vim, &mut document, "⎋");
    assert_eq!(vim.pending(), "");
}

#[test]
fn deleting_a_last_line_without_a_line_end_goes_to_the_line_before() {
    let (mut document, mut vim) = (open("one\n\n  two"), Vim::new());
    press(&mut vim, &mut document, "jjdd");
    assert_eq!((document.text(), document.caret()), ("one\n", 0));
}

#[test]
fn an_empty_file_gains_no_line_end() {
    let (mut document, mut vim) = (open(""), Vim::new());
    press(&mut vim, &mut document, "iX⎋");
    assert_eq!((document.text(), document.caret()), ("X", 0));
}

#[test]
fn an_operator_that_changes_nothing_leaves_no_step() {
    let (mut document, mut vim) = (open("ab\n\ncd\n"), Vim::new());
    press(&mut vim, &mut document, "xjx");
    assert_eq!(document.text(), "b\n\ncd\n");
    press(&mut vim, &mut document, "u");
    assert_eq!((document.text(), document.caret()), ("ab\n\ncd\n", 0));
}

#[test]
fn backspace_in_insert_erases_before_where_it_began() {
    let (mut document, mut vim) = (open("ab\ncd\n"), Vim::new());
    press(&mut vim, &mut document, "ji⌫⌫⎋");
    assert_eq!((document.text(), document.caret()), ("acd\n", 0));
}

#[test]
fn a_strip_word_deletes_after_the_caret_and_repeats() {
    let (mut document, mut vim) = (open("one two\n"), Vim::new());
    press(&mut vim, &mut document, "i⌦⌦⌦ten⎋w.");
    assert_eq!(document.text(), "ten ten\n");
}

#[test]
fn an_insert_too_long_to_keep_is_done_once() {
    let (mut document, mut vim) = (Document::new(String::new(), 1 << 16, &Fixed), Vim::new());
    let typed = "a".repeat(600);
    press(&mut vim, &mut document, &format!("2i{typed}⎋"));
    assert_eq!(document.text(), typed);
    press(&mut vim, &mut document, ".");
    assert_eq!(document.text(), typed, "nothing is left to repeat");
    assert!(vim.held_bytes() < 64, "{}", vim.held_bytes());
}

#[test]
fn the_register_and_the_steps_share_one_cap() {
    let line = "0123456789 abcdefghi\n";
    let mut document = Document::new(line.repeat(3000), 1 << 16, &Fixed);
    let mut vim = Vim::new();
    for _ in 0..400 {
        press(&mut vim, &mut document, "xj");
    }
    press(&mut vim, &mut document, "gg1000yy");
    assert_eq!(vim.register().text.len(), 20_600);
    assert!(document.history.held_bytes() + vim.held_bytes() <= UNDO_CAP_BYTES);
    assert!(document.can_undo(), "some steps are still kept");
    press(&mut vim, &mut document, "yG");
    assert_eq!(vim.register(), &Register::default(), "more than the cap is not kept");
}

#[test]
fn an_emoji_of_several_parts_is_one_letter() {
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    let (mut document, mut vim) = (open(&format!("a{family}b\n")), Vim::new());
    press(&mut vim, &mut document, "lx");
    assert_eq!((document.text(), vim.register().text.as_str()), ("ab\n", family));
}

#[test]
fn a_selection_bands_every_row_it_crosses() {
    let (mut document, mut vim) = (open("one two three\nfour\n"), Vim::new());
    press(&mut vim, &mut document, "wvj");
    let page = vim.page(&document, String::new(), "notes.txt".to_string());
    let texts: Vec<&str> = page.rows.rows.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(texts, ["one two", "three", "four", ""]);
    let bands: Vec<Option<Band>> = page.rows.rows.iter().map(|row| row.band).collect();
    let band = |start, end, takes_line_end| Some(Band { start, end, takes_line_end });
    assert_eq!(bands, [band(4, 7, false), band(0, 5, true), band(0, 4, false), None]);
    press(&mut vim, &mut document, "⎋");
    let page = vim.page(&document, String::new(), "notes.txt".to_string());
    assert!(page.rows.rows.iter().all(|row| row.band.is_none()), "no band outside Visual");
}

#[test]
fn an_empty_line_selected_shows_its_line_end() {
    let (mut document, mut vim) = (open("one\n\ntwo\n"), Vim::new());
    press(&mut vim, &mut document, "Vj");
    let page = vim.page(&document, String::new(), "notes.txt".to_string());
    let bands: Vec<Option<Band>> = page.rows.rows.iter().map(|row| row.band).collect();
    let band = |start, end, takes_line_end| Some(Band { start, end, takes_line_end });
    assert_eq!(bands, [band(0, 3, true), band(0, 0, true), None, None]);
}

#[test]
fn in_visual_unknown_keys_and_undo_keep_the_selection() {
    let (mut document, mut vim) = (open("one two\n"), Vim::new());
    press(&mut vim, &mut document, "vluUpPrQ⏎⌦");
    assert_eq!(
        (document.text(), vim.mode(), vim.visual_start(), document.caret()),
        ("one two\n", VimMode::Visual, Some(0), 1)
    );
}

/// Types `line`, then New line; what the vim mode asks.
fn run(vim: &mut Vim, document: &mut Document, line: &str) -> Option<Ask> {
    press(vim, document, line);
    vim.press(document, VimKey::NewLine, 0)
}

#[test]
fn the_ex_line_saves_closes_or_notes_an_unknown_command() {
    let (mut document, mut vim) = (open("one\n"), Vim::new());
    let asks = [
        (":w", Some(Ask::Save)),
        (":q", Some(Ask::Close)),
        (":wq", Some(Ask::SaveThenClose)),
        (":x", Some(Ask::SaveThenClose)),
        (":q!", Some(Ask::Discard)),
        (":", None),
    ];
    for (line, ask) in asks {
        assert_eq!(run(&mut vim, &mut document, line), ask, "{line}");
        assert_eq!((vim.command_line(), vim.note()), (None, None), "{line}");
    }
    assert_eq!(run(&mut vim, &mut document, ":s/o/0"), None);
    assert_eq!((document.text(), vim.note()), ("one\n", Some(VimNote::UnknownCommand)));
    press(&mut vim, &mut document, "x");
    assert_eq!((document.text(), vim.note()), ("ne\n", None), "the note goes at the next key");
}

#[test]
fn the_line_shows_as_typed_and_backspace_or_escape_edit_it() {
    let (mut document, mut vim) = (open("one two\n"), Vim::new());
    press(&mut vim, &mut document, "/tw");
    assert_eq!(vim.command_line().as_deref(), Some("/tw"));
    press(&mut vim, &mut document, "⌫");
    assert_eq!(vim.command_line().as_deref(), Some("/t"));
    press(&mut vim, &mut document, "⎋");
    assert_eq!((vim.command_line(), document.caret()), (None, 0));
    press(&mut vim, &mut document, ":⌫");
    assert_eq!((vim.command_line(), vim.mode()), (None, VimMode::Normal), "backspace closes an empty line");
}

#[test]
fn the_line_stops_growing_at_its_bound() {
    let (mut document, mut vim) = (open("one two\n"), Vim::new());
    press(&mut vim, &mut document, "/");
    let mut type_many = |vim: &mut Vim| {
        for _ in 0..line::LINE_MOST_BYTES {
            vim.press(&mut document, VimKey::Char('é'), 0);
        }
        (vim.command_line().unwrap_or_default().len(), vim.held_bytes())
    };
    let (shown, held) = type_many(&mut vim);
    assert_eq!(shown, 1 + line::LINE_MOST_BYTES);
    assert_eq!(type_many(&mut vim), (shown, held), "nothing more is kept");
}

#[test]
fn a_search_not_found_leaves_the_text_and_says_so() {
    let (mut document, mut vim) = (open("one two\n"), Vim::new());
    assert_eq!(run(&mut vim, &mut document, "d/six"), None);
    assert_eq!((document.text(), document.caret(), vim.note()), ("one two\n", 0, Some(VimNote::NotFound)));
    assert_eq!(run(&mut vim, &mut document, "/o"), None);
    assert_eq!((document.caret(), vim.note()), (6, None), "found past the caret");
}

#[test]
fn keyboard_keys_reach_the_mode_as_vim_reads_them() {
    let (mut document, mut vim) = (open("one two\n"), Vim::new());
    let act = |vim: &mut Vim, document: &mut Document, action| vim.press_action(document, action, 0);
    assert_eq!(vim.board(), VimBoard::Commands);
    act(&mut vim, &mut document, KeyAction::DeleteToEnd);
    assert_eq!(document.text(), "\n", "D");
    act(&mut vim, &mut document, KeyAction::Undo);
    assert_eq!(document.text(), "one two\n");
    act(&mut vim, &mut document, KeyAction::Redo);
    act(&mut vim, &mut document, KeyAction::Undo);
    for action in [KeyAction::Char('w'), KeyAction::Char('i')] {
        act(&mut vim, &mut document, action);
    }
    assert_eq!((vim.board(), document.caret()), (VimBoard::Insert, 4));
    act(&mut vim, &mut document, KeyAction::DeleteToEnd);
    act(&mut vim, &mut document, KeyAction::Undo);
    assert_eq!((document.text(), vim.mode()), ("one \n", VimMode::Insert), "Undo waits for Normal");
    press(&mut vim, &mut document, "⎋");
    act(&mut vim, &mut document, KeyAction::Char(':'));
    assert_eq!(vim.board(), VimBoard::Ex);
}

#[test]
fn a_strip_word_replaces_the_caret_word_in_one_step() {
    let (mut document, mut vim) = (open("fa one\n"), Vim::new());
    vim.put_word(&mut document, "false", 0);
    assert_eq!(document.text(), "fa one\n", "only Insert takes words");
    press(&mut vim, &mut document, "a");
    vim.put_word(&mut document, "false", 10_000);
    assert_eq!((document.text(), document.caret()), ("false one\n", 5));
    press(&mut vim, &mut document, "⎋u");
    assert_eq!(document.text(), "fa one\n");
}

#[test]
fn jj_leaves_replace_putting_back_what_the_first_j_wrote_over() {
    let (mut document, mut vim) = (open("one two\n"), Vim::new());
    press(&mut vim, &mut document, "Rx");
    vim.press(&mut document, VimKey::Char('j'), 10_000);
    assert_eq!((document.text(), vim.mode()), ("xje two\n", VimMode::Replace));
    vim.press(&mut document, VimKey::Char('j'), 10_000 + JJ_WAIT_MS);
    assert_eq!((document.text(), document.caret(), vim.mode()), ("xne two\n", 0, VimMode::Normal));
}

#[test]
fn in_replace_a_strip_word_writes_over_from_what_this_stay_wrote() {
    let (mut document, mut vim) = (open("a = Mxxxxxxx end\n"), Vim::new());
    press(&mut vim, &mut document, "5lRoo");
    assert_eq!((document.text(), vim.mode()), ("a = Mooxxxxx end\n", VimMode::Replace));
    vim.put_word(&mut document, "Moonlit", 10_000);
    assert_eq!((document.text(), document.caret()), ("a = Moonlitx end\n", 11));
    press(&mut vim, &mut document, "⎋u");
    assert_eq!(document.text(), "a = Mxxxxxxx end\n", "one step");
}

#[test]
fn counts_on_both_sides_stay_within_what_a_text_holds() {
    let text = "one\ntwo\nthree\n";
    let (mut document, mut vim) = (open(text), Vim::new());
    press(&mut vim, &mut document, "G65535d65535");
    assert_eq!(vim.pending.total(), MOST_COUNT);
    press(&mut vim, &mut document, "d");
    assert_eq!(document.text(), text, "no line follows the last");
    press(&mut vim, &mut document, "gg65535");
    vim.press(&mut document, VimKey::Move(CaretMove::Down), 0);
    assert_eq!(document.caret(), text.len() - "three\n".len());
    press(&mut vim, &mut document, "gg65535d65535d");
    assert_eq!(document.text(), "");
}

#[test]
fn a_counted_search_goes_round_the_matches() {
    let (mut document, mut vim) = (open("a b a b a b a\n"), Vim::new());
    assert_eq!(run(&mut vim, &mut document, "/a"), None);
    let places = [("65535n", 0), ("n", 4), ("65534N", 12), ("2N", 4), ("5n", 8), ("N", 4), ("N", 0), ("N", 12)];
    for (keys, at) in places {
        press(&mut vim, &mut document, keys);
        assert_eq!(document.caret(), at, "{keys}");
    }
}

#[test]
fn a_put_or_a_replace_past_the_cap_changes_nothing() {
    let text = "one two\nthree\n";
    let (mut document, mut vim) = (open(text), Vim::new());
    for keys in ["yw65535p", "yw65535P", "yy65535p", "Gyy65535p"] {
        press(&mut vim, &mut document, keys);
        assert_eq!((document.text(), document.can_undo()), (text, false), "{keys}");
    }
    let mut full = Document::new("abc\n".to_string(), 4, &Fixed);
    press(&mut vim, &mut full, "3r日");
    assert_eq!((full.text(), full.caret()), ("abc\n", 0));
}

/// `Fixed`, counting the lines it wraps.
struct Counted(AtomicUsize);

impl Layout for Counted {
    fn shown(&self) -> usize {
        Fixed.shown()
    }

    fn wrap(&self, line: &str, row: &mut dyn FnMut(usize, usize)) {
        self.0.fetch_add(1, Ordering::Relaxed);
        Fixed.wrap(line, row);
    }

    fn width(&self, text: &str) -> i32 {
        Fixed.width(text)
    }
}

#[test]
fn a_count_types_its_keys_again_as_one_edit_up_to_the_cap() {
    static COUNTED: Counted = Counted(AtomicUsize::new(0));
    let cases = [
        ("", "65535ia⎋", "a".repeat(MOST)),
        ("", "65535oa⎋", "\na".repeat(MOST / 2)),
        ("xyz\n", "65535Ra⎋", format!("{}\n", "a".repeat(MOST - 1))),
        ("xyz\nend\n", "65535i⌦⎋", "\nend\n".to_string()),
        ("abc\nxyz\n", "j$65535i⌫⎋", "z\n".to_string()),
        ("xyz\n", "65535i⎋", "xyz\n".to_string()),
        ("xyz\n", "3iab⌫c⎋", "acacacxyz\n".to_string()),
        ("uvwxyz\n", "3Rab⌫c⎋", "acacac\n".to_string()),
    ];
    for (text, keys, expected) in cases {
        let (mut document, mut vim) = (Document::new(text.to_string(), MOST, &COUNTED), Vim::new());
        press(&mut vim, &mut document, keys);
        assert_eq!(document.text(), expected, "{keys}");
        let wrapped = COUNTED.0.swap(0, Ordering::Relaxed);
        assert!(wrapped < 16 + expected.lines().count(), "{keys}: {wrapped} lines wrapped");
        press(&mut vim, &mut document, "u");
        assert_eq!(document.text(), text, "{keys}, undone");
        COUNTED.0.store(0, Ordering::Relaxed);
    }
}
