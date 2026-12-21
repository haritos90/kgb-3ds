use super::{SHOWN, open, shown};
use crate::model::CaretMove;

/// The caret's row and its text up to the caret.
fn spot(document: &super::Document) -> (usize, String) {
    let row = document.caret_row();
    let start = document.rows[row].start as usize;
    (row, document.text()[start..document.caret()].to_string())
}

#[test]
fn up_and_down_keep_the_place_across_wrapped_and_short_rows() {
    let mut document = open("0123456789abc\nab\n0123456789\nx");
    assert_eq!(shown(&document), ["0123456789", "abc", "ab", "0123456789", "x"]);
    document.put_caret(7);
    assert!(document.move_caret(CaretMove::Down));
    assert_eq!(spot(&document), (1, "abc".to_string()));
    document.move_caret(CaretMove::Down);
    assert_eq!(spot(&document), (2, "ab".to_string()));
    document.move_caret(CaretMove::Down);
    assert_eq!(spot(&document), (3, "0123456".to_string()), "the place across comes back");
    document.move_caret(CaretMove::Up);
    document.move_caret(CaretMove::Up);
    document.move_caret(CaretMove::Up);
    assert_eq!(document.caret(), 7);
    assert!(document.move_caret(CaretMove::Up), "up from the first row goes to the start");
    assert_eq!(document.caret(), 0);
    document.move_caret(CaretMove::FileEnd);
    assert!(!document.move_caret(CaretMove::Down));
}

#[test]
fn a_row_cut_mid_word_ends_before_the_cut() {
    let mut document = open("abcdefghijklmn\n0123456789012");
    document.put_caret(9);
    document.move_caret(CaretMove::Down);
    assert_eq!(spot(&document), (1, "klmn".to_string()));
    document.move_caret(CaretMove::Up);
    assert_eq!(spot(&document), (0, "abcdefghi".to_string()), "the cut belongs to the next row");
}

#[test]
fn word_moves_skip_marks_and_stop_at_word_ends() {
    let mut document = open("key = value_2 ; note\r\nnext");
    let mut stops = Vec::new();
    while document.move_caret(CaretMove::WordRight) {
        stops.push(document.caret());
    }
    assert_eq!(stops, [3, 13, 20, 26]);
    let mut back = Vec::new();
    while document.move_caret(CaretMove::WordLeft) {
        back.push(document.caret());
    }
    assert_eq!(back, [22, 16, 6, 0]);
}

#[test]
fn line_ends_stop_before_the_line_s_break() {
    let mut document = open("one two three four five\r\nsix");
    document.put_caret(12);
    assert!(document.move_caret(CaretMove::LineEnd));
    assert_eq!(document.caret(), "one two three four five".len());
    assert!(document.move_caret(CaretMove::LineStart));
    assert_eq!(document.caret(), 0);
    document.move_caret(CaretMove::FileEnd);
    document.move_caret(CaretMove::LineStart);
    assert_eq!(document.caret(), "one two three four five\r\n".len());
}

#[test]
fn pages_move_the_caret_and_the_view_together() {
    let text = (1..=40).map(|n| format!("line{n}")).collect::<Vec<_>>().join("\n") + "\n";
    let mut document = open(&text);
    document.move_caret(CaretMove::Down);
    document.move_caret(CaretMove::Right);
    assert!(document.move_caret(CaretMove::PageDown));
    assert_eq!(spot(&document), (1 + SHOWN, "l".to_string()));
    let first = document.first();
    document.move_caret(CaretMove::PageDown);
    assert_eq!((document.caret_row(), document.first()), (1 + 2 * SHOWN, first + SHOWN));
    document.move_caret(CaretMove::PageUp);
    document.move_caret(CaretMove::PageUp);
    assert_eq!(spot(&document), (1, "l".to_string()));
    document.move_caret(CaretMove::PageUp);
    assert_eq!((document.caret_row(), document.first()), (0, 0));
    document.move_caret(CaretMove::FileEnd);
    assert_eq!((document.caret(), document.first()), (text.len(), document.rows.len() - SHOWN));
    let page = document.page(String::new(), String::new());
    assert_eq!(page.rows.rows.iter().map(|row| row.number).collect::<Vec<_>>()[..2], [Some(36), Some(37)]);
    assert!(document.move_caret(CaretMove::FileStart));
    assert_eq!((document.caret(), document.first()), (0, 0));
}

#[test]
fn moves_never_mark_the_file_unsaved() {
    let mut document = open("a b\nc");
    for motion in [CaretMove::Right, CaretMove::Down, CaretMove::WordLeft, CaretMove::PageDown, CaretMove::FileEnd] {
        document.move_caret(motion);
    }
    assert!(!document.is_unsaved());
}
