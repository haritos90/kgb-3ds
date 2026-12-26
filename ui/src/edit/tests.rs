mod history;
mod moves;
mod view;
mod words;

use super::*;
use crate::font::Span;
use crate::model::{Caret, CaretMove};
use crate::screens::wrap_spans;

/// A pixel per character, a tab four: easy to count.
pub(super) struct Fixed;

pub(super) const ROOM: i32 = 10;
pub(super) const SHOWN: usize = 6;
const SIXTEENTHS: i32 = 16;
const TAB_WIDTH: i32 = 4;

fn widths(text: &str) -> impl Iterator<Item = ((usize, char), i32)> + '_ {
    text.char_indices().map(|(i, character)| ((i, character), if character == '\t' { TAB_WIDTH } else { 1 }))
}

impl Layout for Fixed {
    fn shown(&self) -> usize {
        SHOWN
    }

    fn wrap(&self, line: &str, row: &mut dyn FnMut(usize, usize)) {
        let spans = widths(line).map(|(at, width)| (at, Span::even(width * SIXTEENTHS)));
        wrap_spans(spans, line.len(), ROOM, row);
    }

    fn width(&self, text: &str) -> i32 {
        widths(text).map(|(_, width)| width).sum()
    }
}

pub(super) const MOST: usize = 4096;

pub(super) fn open(text: &str) -> Document {
    Document::new(text.to_string(), MOST, &Fixed)
}

/// The rows' texts, as the page would draw them.
pub(super) fn shown(document: &Document) -> Vec<&str> {
    document.rows.iter().map(|row| &document.text[row.start as usize..row.end as usize]).collect()
}

/// Files as found: line ends, marks, no last line end.
const FOUND: [&str; 12] = [
    "",
    "\n",
    "\r\n\r\n",
    "scale = 2\nfilter = sharp\n",
    "scale = 2\r\nfilter = sharp\r\n",
    "scale = 2\r\nfilter = sharp",
    "mixed\r\nends\nhere\r\n",
    "lone\rreturn\n",
    "\tindented\twith tabs\n\n\n",
    "name = Café crème — 日本語 ✓\n",
    "decomposed = Cafe\u{301} cre\u{300}me\n",
    "family = \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} and a very long line that wraps over rows",
];

const MOTIONS: [CaretMove; 12] = [
    CaretMove::Right,
    CaretMove::Down,
    CaretMove::WordRight,
    CaretMove::LineEnd,
    CaretMove::PageDown,
    CaretMove::FileEnd,
    CaretMove::Left,
    CaretMove::Up,
    CaretMove::WordLeft,
    CaretMove::LineStart,
    CaretMove::PageUp,
    CaretMove::FileStart,
];

#[test]
fn a_file_opened_and_moved_through_keeps_every_byte() {
    for found in FOUND {
        let mut document = open(found);
        assert_eq!(document.text().as_bytes(), found.as_bytes());
        for motion in MOTIONS.iter().cycle().take(60) {
            document.move_caret(*motion);
        }
        assert_eq!(document.text().as_bytes(), found.as_bytes(), "{found:?}");
        assert!(!document.is_unsaved(), "{found:?}");
    }
}

#[test]
fn typing_then_deleting_it_gives_the_same_bytes_but_unsaved() {
    for found in FOUND {
        let mut document = open(found);
        document.move_caret(CaretMove::Down);
        assert!(document.type_text("x=1") && document.apply(KeyAction::Enter));
        assert_ne!(document.text(), found);
        (0..4).for_each(|_| assert!(document.backspace(), "{found:?}"));
        assert_eq!(document.text().as_bytes(), found.as_bytes(), "{found:?}");
        assert!(document.is_unsaved());
        document.mark_saved();
        assert!(!document.is_unsaved());
    }
}

#[test]
fn a_new_line_takes_the_file_s_own_line_end() {
    for (found, newline) in [("a\r\nb", "\r\n"), ("a\nb\r\n", "\n"), ("one line", "\n"), ("", "\n")] {
        let mut document = open(found);
        document.move_caret(CaretMove::FileEnd);
        document.apply(KeyAction::Enter);
        assert_eq!(document.text(), format!("{found}{newline}"));
        assert_eq!(document.newline().as_str(), newline);
    }
}

#[test]
fn keys_type_tabs_spaces_and_letters_at_the_caret() {
    let mut document = open("key=\n");
    document.move_caret(CaretMove::LineEnd);
    for action in [KeyAction::Tab, KeyAction::Char('Ö'), KeyAction::Space, KeyAction::Char('1')] {
        assert!(document.apply(action));
    }
    assert_eq!(document.text(), "key=\tÖ 1\n");
    assert!(!document.apply(KeyAction::Shift) && !document.apply(KeyAction::Page(crate::model::KeyPage::Digits)));
}

#[test]
fn backspace_takes_a_whole_line_end_or_character() {
    let mut document = open("a\r\nb");
    document.put_caret(3);
    assert!(document.backspace());
    assert_eq!((document.text(), document.caret()), ("ab", 1));
    let mut document = open("Cafe\u{301}!");
    document.put_caret(6);
    document.backspace();
    assert_eq!(document.text(), "Caf!");
    let mut document = open("\u{1F468}\u{200D}\u{1F469}x");
    document.put_caret(11);
    document.backspace();
    assert_eq!(document.text(), "x");
    assert!(!document.backspace(), "nothing before the start");
}

#[test]
fn delete_to_line_end_cuts_the_rest_then_joins_the_next_line() {
    let mut document = open("volume = 80 ; loud\r\nlatency = 64\r\n");
    document.put_caret("volume = 80".len());
    assert!(document.apply(KeyAction::DeleteToEnd));
    assert_eq!(document.text(), "volume = 80\r\nlatency = 64\r\n");
    assert!(document.delete_to_end());
    assert_eq!(document.text(), "volume = 80latency = 64\r\n");
    document.move_caret(CaretMove::FileEnd);
    assert!(!document.delete_to_end(), "nothing after the end");
}

#[test]
fn the_caret_stops_only_between_whole_characters() {
    for found in FOUND {
        let mut document = open(found);
        let mut places = vec![0];
        while document.move_caret(CaretMove::Right) {
            places.push(document.caret());
        }
        for place in &places {
            assert!(found.is_char_boundary(*place), "{found:?} at {place}");
            assert!(!(found[..*place].ends_with('\r') && found[*place..].starts_with('\n')), "{found:?} at {place}");
            let next = found[*place..].chars().next();
            assert!(!next.is_some_and(|mark| ('\u{300}'..='\u{36F}').contains(&mark)), "{found:?} at {place}");
        }
        let mut back = vec![document.caret()];
        while document.move_caret(CaretMove::Left) {
            back.push(document.caret());
        }
        back.reverse();
        assert_eq!(places, back, "{found:?}");
        for inside in 0..=found.len() {
            document.put_caret(inside);
            assert!(places.contains(&document.caret()) && document.caret() <= inside, "{found:?} at {inside}");
        }
    }
}

#[test]
fn typing_before_a_mark_puts_the_caret_past_it() {
    let mut document = open("e\u{301}");
    assert!(document.type_text("a"));
    assert_eq!((document.text(), document.caret()), ("ae\u{301}", 1));
    let mut document = open("\u{301}");
    document.type_text("x");
    assert_eq!(document.caret(), "x\u{301}".len());
}

#[test]
fn the_text_never_grows_past_its_cap() {
    let mut document = Document::new("1234".to_string(), 6, &Fixed);
    document.move_caret(CaretMove::FileEnd);
    assert!(document.type_text("56"));
    assert!(!document.type_text("7") && !document.apply(KeyAction::Enter));
    assert_eq!(document.text(), "123456");
    assert!(!document.put_word("seven77") && document.put_word("x"));
    assert_eq!(document.text(), "x");
    assert!(document.text.capacity() >= 6 && document.held_bytes() >= 6);
}

#[test]
fn long_lines_wrap_at_spaces_else_mid_word() {
    let document = open("alpha beta gamma\nabcdefghijklmnop\n\tx\n");
    assert_eq!(shown(&document), ["alpha beta", "gamma", "abcdefghij", "klmnop", "\tx", ""]);
}

/// A pseudo-random walk of edits, the same every run.
fn walk(found: &str, seed: u64, mut each: impl FnMut(&mut Document)) {
    let mut document = open(found);
    let mut state = seed;
    let mut roll = |n: u64| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 33) % n
    };
    for _ in 0..400 {
        let _changed = match roll(9) {
            0 => document.type_text(["a", " ", "long_word", "é", "\t"][roll(5) as usize]),
            1 => document.apply(KeyAction::Enter),
            2 => document.backspace(),
            3 => document.delete_to_end(),
            4 => document.put_word("value"),
            _ => document.move_caret(MOTIONS[roll(12) as usize]),
        };
        each(&mut document);
    }
}

#[test]
fn rows_rewrapped_after_each_edit_match_a_whole_wrap() {
    for (found, seed) in [(FOUND[11], 7), (FOUND[6], 3), (FOUND[9], 5)] {
        walk(found, seed, |document| {
            let whole = rows::wrap_all(&document.text, document.layout);
            assert_eq!(document.rows, whole, "{:?}", document.text);
        });
    }
}

#[test]
fn the_view_keeps_the_caret_row_off_the_edges() {
    walk(FOUND[11], 11, |document| {
        let row = document.caret_row();
        let (first, total) = (document.first, document.rows.len());
        assert!(row >= first && row < first + SHOWN, "row {row}, first {first}");
        assert!(first + SHOWN <= total.max(SHOWN), "first {first} of {total}");
        let (above, below) = (row.min(EDGE_ROWS), (total - 1 - row).min(EDGE_ROWS));
        assert!(row - first >= above && first + SHOWN - 1 - row >= below, "row {row}, first {first}");
    });
}

#[test]
fn the_page_shows_numbers_bands_and_the_caret_where_they_are() {
    let mut document = open("[a]\nlong = one two three four\nend\n");
    document.put_caret("[a]\nlong = one two thr".len());
    let page = document.page("/3ds/".into(), "x.ini".into());
    let numbers: Vec<Option<usize>> = page.rows.rows.iter().map(|row| row.number).collect();
    let texts: Vec<&str> = page.rows.rows.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(texts, ["[a]", "long = one", "two three", "four", "end", ""]);
    assert_eq!(numbers, [Some(1), Some(2), None, None, Some(3), Some(4)]);
    let current: Vec<bool> = page.rows.rows.iter().map(|row| row.is_current).collect();
    assert_eq!(current, [false, true, true, true, false, false]);
    assert_eq!((page.caret, page.line, page.column), (Some(Caret { row: 2, at: 7 }), 2, 19));
    assert_eq!((page.rows.first, page.rows.total, page.is_unsaved, page.name.as_str()), (0, 6, false, "x.ini"));
}

#[test]
fn the_column_counts_characters_as_drawn() {
    let mut document = open("a\te\u{301}x\r\nnext");
    document.move_caret(CaretMove::LineEnd);
    assert_eq!(document.line_column(), LineColumn { line: 1, column: 5 });
    document.move_caret(CaretMove::Right);
    assert_eq!(document.line_column(), LineColumn { line: 2, column: 1 });
}
