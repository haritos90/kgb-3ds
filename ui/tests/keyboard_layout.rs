//! The rule laying out any keyboard file's rows as keys.

#[path = "../keyboard_layout.rs"]
mod keyboard_layout;

use keyboard_layout::{Cap, KEYBOARD_PX, LEAST_KEY_PX, LaidRow, TooManyKeys, lay_out, most_keys, part_x};
use ui::model::{KeyAction, LETTERS};
use ui::screens::BOTTOM;

fn rows(text: [&str; 4]) -> Vec<Vec<char>> {
    text.iter().map(|row| row.chars().collect()).collect()
}

/// Each key's cell width in pixels.
fn cells(row: &LaidRow) -> Vec<i32> {
    let mut start = 0;
    let mut widths = Vec::new();
    for key in &row.keys {
        start += key.skip;
        widths.push(part_x(start + key.span, row.parts) - part_x(start, row.parts));
        start += key.span;
    }
    widths
}

/// Each key's span, after its skip as a negative number.
fn spans(row: &LaidRow) -> Vec<i32> {
    let blank = |skip: u8| (skip > 0).then_some(-i32::from(skip));
    row.keys.iter().flat_map(|key| blank(key.skip).into_iter().chain([i32::from(key.span)])).collect()
}

#[test]
fn english_keeps_the_keys_it_had() {
    let laid = lay_out(&rows(["qwertyuiop", "asdfghjkl", "zxcvbnm,", "./_-=:\"#"]), true).unwrap();
    assert_eq!(laid.iter().map(|row| row.parts).collect::<Vec<_>>(), [40, 40, 40, 8]);
    assert_eq!(spans(&laid[0]), [4; 10]);
    assert_eq!(spans(&laid[1]), [-2, 4, 4, 4, 4, 4, 4, 4, 4, 4], "half a key in");
    assert_eq!(spans(&laid[2]), [6, 4, 4, 4, 4, 4, 4, 4, 6], "Shift and the comma share the rest");
    assert_eq!(laid[2].keys[0].cap, Cap::Shift);
    assert_eq!(cells(&laid[3]), [40; 8], "eight marks a fifth of the old forty parts each");
    assert_eq!(cells(&laid[0]), [32; 10]);
    assert_eq!(KEYBOARD_PX, BOTTOM.0);
}

#[test]
fn the_built_pages_are_the_rule_applied_to_each_file() {
    let english = &LETTERS[0];
    let laid = lay_out(&rows(["qwertyuiop", "asdfghjkl", "zxcvbnm,", "./_-=:\"#"]), true).unwrap();
    for (built, rule) in english.rows.iter().zip(&laid) {
        assert_eq!(built.parts, rule.parts);
        let actions = rule.keys.iter().map(|key| match key.cap {
            Cap::Char(character) => KeyAction::Char(character),
            Cap::Shift => KeyAction::Shift,
        });
        let rule_keys: Vec<_> =
            rule.keys.iter().zip(actions).map(|(key, action)| (action, key.span, key.skip)).collect();
        let built_keys: Vec<_> = built.keys.iter().map(|key| (key.action, key.span, key.skip)).collect();
        assert_eq!(built_keys, rule_keys);
    }
    assert_eq!((english.code, english.label), ("en", "abc"));
}

#[test]
fn twelve_keys_fit_a_row_and_thirteen_are_refused() {
    assert_eq!(most_keys(), 12);
    let twelve = lay_out(&rows(["йцукенгшщзхъ", "фывапролджэ", "ячсмитьбю", "αβγδεζηθ"]), true).unwrap();
    let widths = cells(&twelve[0]);
    assert_eq!((widths.iter().min(), widths.iter().max()), (Some(&26), Some(&27)));
    assert_eq!(spans(&twelve[1])[0], -2, "eleven keys sit half a key in");
    assert_eq!(spans(&twelve[2]), [8, 4, 4, 4, 4, 4, 4, 4, 4, 8], "Shift and the last share two keys' room");
    let thirteen = lay_out(&rows(["abcdefghijklm", "a", "b", "c"]), false).unwrap_err();
    assert_eq!(thirteen.message(), "row 1 has 13 keys, but only 12 fit at 26 px or wider");
    let marks = lay_out(&rows(["a", "b", "c", "0123456789+-="]), true).unwrap_err();
    assert_eq!(marks, TooManyKeys { row: 4, keys: 13, has_shift: false });
    let shifted = lay_out(&rows(["a", "b", "cdefghijklmn", "o"]), true).unwrap_err();
    assert_eq!(shifted.message(), "row 3 has 13 keys, Shift included, but only 12 fit at 26 px or wider");
}

#[test]
fn without_case_row_three_is_letters_only_and_centred() {
    let laid = lay_out(&rows(["abcdefghij", "klmnopqrs", "tuvwxyz", "1234"]), false).unwrap();
    assert!(laid.iter().flat_map(|row| &row.keys).all(|key| key.cap != Cap::Shift));
    assert_eq!(spans(&laid[2]), [-6, 4, 4, 4, 4, 4, 4, 4], "a key and a half in");
}

#[test]
fn no_row_of_any_size_has_a_key_under_the_floor() {
    for n in 1..=most_keys() {
        let row: String = ('a'..='z').take(n).collect();
        let short: String = ('a'..='z').skip(n).take(1).collect();
        for has_case in [true, false] {
            let laid = lay_out(&rows([&row, &short, "Z", &row.to_uppercase()]), has_case).unwrap();
            let narrowest = laid.iter().flat_map(cells).min().unwrap();
            assert!(narrowest >= LEAST_KEY_PX, "{n} keys: {narrowest} px");
        }
    }
}
