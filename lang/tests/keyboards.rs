//! Keyboard files: what the reader takes and what it refuses.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

#[path = "../../tools/keyboard.rs"]
mod keyboard;

use std::path::Path;

use keyboard::{Capital, Held, KeyboardFile};

/// A file that the refusals below each break once.
const GOOD: &str = "name\tTest Keys\nlabel\tабв\nshift\tyes\nrow\tа б в\nrow\tг д\nrow\tе ж\nrow\tз и\n";

fn english() -> KeyboardFile {
    keyboard::read_all(Path::new("keyboards")).unwrap().remove(0)
}

#[test]
fn the_english_file_gives_todays_letters() {
    let english = english();
    assert_eq!((english.code.as_str(), english.name.as_str(), english.label.as_str()), ("en", "English", "abc"));
    let rows: Vec<String> = english.rows.iter().map(|row| row.iter().collect()).collect();
    assert_eq!(rows, ["qwertyuiop", "asdfghjkl", "zxcvbnm,", "./_-=:\"#"]);
    assert!(english.has_case && english.upper.is_empty() && english.held.is_empty());
}

#[test]
fn notes_and_blank_lines_are_skipped_and_held_letters_kept() {
    let text = format!("# a note\n\n{GOOD}upper\tи\tİ\nheld\tа\tä á\n");
    let keys = keyboard::parse("test", &text).unwrap();
    assert_eq!(keys.upper, [Capital { letter: 'и', capital: 'İ' }]);
    assert_eq!(keys.held, [Held { letter: 'а', offered: vec!['ä', 'á'] }]);
    assert_eq!((keys.capital('и'), keys.capital('а'), keys.capital('ß')), ('İ', 'А', 'ß'), "given, plain, none");
    let chars: String = keys.chars().into_iter().collect();
    assert_eq!(chars, "ÁÄáäİАБВГДЕЖЗабвгдежзи", "keys, held, capitals, label");
}

#[test]
fn each_fault_is_refused_naming_the_file_and_line() {
    let refusals = [
        ("test", "name\tTest Keys\n", "test.tsv: no `label` line"),
        (
            "test",
            "colour\tred\n",
            "test.tsv line 1: `colour` is not a field; the fields are name, label, shift, row, upper and held",
        ),
        ("test", "row\ta\tb\n", "test.tsv line 1: `row` takes one value after a tab, not 2"),
        ("test", "held\ta\n", "test.tsv line 1: `held` takes two values after a tab, not 1"),
        ("test", "shift\tmaybe\n", "test.tsv line 1: `shift` is yes or no, not `maybe`"),
        ("test", "row\tab c\n", "test.tsv line 1: `ab` is not one character: a key types one"),
        ("test", "row\ta  b\n", "test.tsv line 1: two spaces in a row: keys are apart by one"),
        ("test", "row\t\n", "test.tsv line 1: no keys after the tab"),
        ("test", "name\tA\nname\tB\n", "test.tsv line 2: a second `name` line"),
        ("Test", GOOD, "Test.tsv: the name before .tsv is the code: a-z, 0-9 and _, a letter first"),
    ];
    for (code, text, message) in refusals {
        assert_eq!(keyboard::parse(code, text).unwrap_err(), message);
    }
}

#[test]
fn a_keyboard_that_does_not_hold_together_is_refused() {
    let refusals = [
        (GOOD.replace("row\tз и\n", ""), "test.tsv: 3 rows; a letters page has 4"),
        (GOOD.replace("з и", "з а"), "test.tsv: `а` is a key twice"),
        (format!("{GOOD}upper\tя\tЯ\n"), "test.tsv: `я` is not a key, so it takes no `upper` line"),
        (format!("{GOOD}held\tа\tä\nheld\tа\tá\n"), "test.tsv: `а` has two `held` lines"),
        (format!("{GOOD}held\tа\tä ä\n"), "test.tsv: held `а` offers `ä` twice or itself"),
        (format!("{}upper\tа\tA\n", GOOD.replace("yes", "no")), "test.tsv: `upper` lines need `shift` yes"),
    ];
    for (text, message) in refusals {
        assert_eq!(keyboard::parse("test", &text).unwrap_err(), message);
    }
}

#[test]
fn english_leads_the_set_and_no_two_share_a_name() {
    let test = keyboard::parse("test", GOOD).unwrap();
    let no_english = keyboard::check_set(std::slice::from_ref(&test)).unwrap_err();
    assert_eq!(no_english, "no en.tsv: English is the keyboard every build has");
    let twin = KeyboardFile { code: "twin".to_string(), name: "test keys".to_string(), ..test.clone() };
    let shared = keyboard::check_set(&[english(), test, twin]).unwrap_err();
    assert_eq!(shared, "test.tsv and twin.tsv share the name `test keys`");
}

#[test]
fn a_character_no_font_draws_is_refused_naming_it() {
    let test = keyboard::parse("test", GOOD).unwrap();
    let missing = keyboard::drawn(&[english(), test.clone()], |character| character != 'ж').unwrap_err();
    assert_eq!(missing, "test.tsv: no font of the app draws `ж` (U+0436)");
    let wide = KeyboardFile { label: "😀".to_string(), ..test };
    let beyond = keyboard::drawn(&[wide], |_| true).unwrap_err();
    assert_eq!(beyond, "test.tsv: no font of the app draws `😀` (U+1F600)");
    assert_eq!(keyboard::drawn(&[english()], |_| true).unwrap().len(), 26 * 2 + 9, "a-z, A-Z, marks");
}
