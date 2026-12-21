//! Every keyboard file, shipped or made up, passes these checks.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use std::collections::BTreeSet;
use std::path::Path;

use support::samples::editor::keyboards::{ALL, keyboard, keyboard_layout, letters_of, made_up};
use support::{sample, sample_top, touch};
use ui::font;
use ui::lang::KeyboardId;
use ui::model::{Bottom, KeyAction, LETTERS, Letters, Spot, Touch};
use ui::screens::BOTTOM;
use ui::text::Text;

/// The app's own keyboard files.
const SHIPPED: &str = "../lang/keyboards";
/// Room for the letters key's label: three or four letters.
const LABEL_ROOM: i32 = 32;

fn typed(letters: &Letters) -> Vec<char> {
    let keys = letters.rows.iter().flat_map(|row| row.keys).map(|key| key.action);
    keys.filter_map(|action| if let KeyAction::Char(character) = action { Some(character) } else { None }).collect()
}

#[test]
fn the_built_pages_are_the_files_laid_out_by_the_rule() {
    let files = keyboard::read_all(Path::new(SHIPPED)).unwrap();
    let laid: Vec<&Letters> = files.iter().map(letters_of).collect();
    assert_eq!(laid, LETTERS.iter().collect::<Vec<_>>());
    let codes: Vec<&str> = KeyboardId::ALL.iter().map(|id| id.code()).collect();
    assert_eq!(codes, LETTERS.iter().map(|each| each.code).collect::<Vec<_>>());
}

#[test]
fn every_key_keeps_the_least_cell_and_answers_a_tap_in_its_sample() {
    for (name, letters) in ALL.iter() {
        let screen = sample(name);
        sample_top(name);
        let Bottom::Keyboard(board) = &screen.body else { panic!("{name}: no keyboard") };
        assert_eq!(board.letters(), *letters, "{name}");
        for (line, row) in letters.rows.iter().enumerate() {
            for (i, key) in row.keys.iter().enumerate() {
                let start = row.start(i);
                let (left, right) =
                    (keyboard_layout::part_x(start, row.parts), keyboard_layout::part_x(start + key.span, row.parts));
                assert!(
                    right - left >= keyboard_layout::LEAST_KEY_PX,
                    "{name}: row {} key {i} is {} px",
                    line + 1,
                    right - left
                );
                let at = board.spots().iter().position(|spot| *spot == Spot::Key { row: line, index: i });
                let tapped = (0..BOTTOM.1)
                    .any(|y| at.is_some() && touch(&screen, i32::midpoint(left, right), y) == at.map(Touch::Row));
                assert!(tapped, "{name}: row {} key {i} answers no tap", line + 1);
            }
        }
    }
}

#[test]
fn the_faces_draw_every_character_a_keyboard_types_or_shows() {
    for (name, letters) in ALL.iter() {
        let mut chars: BTreeSet<char> = typed(letters).into_iter().chain(letters.label.chars()).collect();
        chars.extend(letters.capitals.iter().flat_map(|each| [each.letter, each.capital]));
        let offered = letters.held.iter().flat_map(|held| held.offered).map(|action| match action {
            KeyAction::Char(character) => *character,
            other => panic!("{name}: holding offers {other:?}"),
        });
        chars.extend(offered);
        for face in [font::BODY, font::BOLD, font::TITLE] {
            let missing: Vec<&char> =
                chars.iter().filter(|each| u32::from(face.glyph(**each).ch) != u32::from(**each)).collect();
            assert!(missing.is_empty(), "{name}: a {} px face lacks {missing:?}", face.size_px);
        }
    }
}

#[test]
fn each_label_fits_its_key_and_no_letter_code_or_name_comes_twice() {
    let mut codes = BTreeSet::new();
    for (name, letters) in ALL.iter() {
        let width = Text::Value.width(letters.label);
        assert!(!letters.label.is_empty() && width <= LABEL_ROOM, "{name}: `{}` is {width} px", letters.label);
        let keys = typed(letters);
        assert_eq!(keys.iter().collect::<BTreeSet<_>>().len(), keys.len(), "{name}: a letter twice");
        assert!(codes.insert(letters.code), "{name}: a second `{}`", letters.code);
    }
    let shipped = KeyboardId::ALL.map(KeyboardId::name);
    let names: Vec<String> =
        shipped.iter().map(ToString::to_string).chain(made_up().into_iter().map(|file| file.name)).collect();
    let unique: BTreeSet<String> = names.iter().map(|name| name.to_lowercase()).collect();
    assert_eq!(unique.len(), names.len(), "{names:?}");
}

#[test]
fn the_made_up_keyboards_say_everything_a_file_can() {
    let files = made_up();
    let test = files.iter().find(|file| file.code == "test").unwrap();
    assert!(test.rows.iter().any(|row| row.len() == keyboard_layout::most_keys()), "a row as full as may be");
    assert!(!test.upper.is_empty() && !test.held.is_empty());
    assert_eq!(test.capital('i'), 'İ', "a capital given by hand");
    assert!(files.iter().any(|file| !file.has_case), "a keyboard without capitals");
}
