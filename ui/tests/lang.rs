//! Every language column of the tables keeps its promises.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

#[path = "../../tools/tsv.rs"]
#[expect(dead_code, clippy::panic, clippy::print_stdout, reason = "build table helper")]
mod tsv;

#[path = "../../lang/table.rs"]
#[expect(dead_code, reason = "the build script uses the rest")]
mod table;

use ui::font::Face;
use ui::lang::{self, FaceName, LabelFace, Marks, NumberFormat};
use ui::{Label, Language};

/// The shipped table, then one only the tests read.
const TABLES: [&str; 2] = ["../lang/translations.tsv", "../lang/tests/second_language.tsv"];

/// The faces as the screens draw them.
struct Fonts;

impl table::Drawing for Fonts {
    fn width(&self, face: &str, text: &str) -> i32 {
        named(face).width(text)
    }

    fn has_glyph(&self, face: &str, character: char) -> bool {
        u32::from(named(face).glyph(character).ch) == character as u32
    }
}

fn named(face: &str) -> &'static Face {
    let at = table::FACES.iter().position(|name| *name == face).unwrap();
    lang::face(FaceName::ALL[at])
}

/// About how many lower-case letters of `face` fit `pixels`.
fn letters(face: &Face, pixels: i32) -> u32 {
    let sum: i32 = ('a'..='z').map(|character| i32::from(face.glyph(character).advance)).sum();
    (pixels * 16 * 26 / sum) as u32
}

#[test]
fn every_language_fits_its_rooms_and_faces() {
    for file in TABLES {
        let table = table::read(file);
        let problems = [table.problems(), table.drawing_problems(&Fonts)].concat();
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}

#[test]
fn every_face_draws_every_mark_the_settings_offer() {
    for format in NumberFormat::ALL {
        let marks = Marks::new(Language::DEFAULT, format);
        for face in table::FACES {
            let drawn = marks
                .decimal()
                .chars()
                .chain(marks.group().chars())
                .all(|mark| table::Drawing::has_glyph(&Fonts, face, mark));
            assert!(drawn, "{face} cannot draw {:?} or {:?}", marks.decimal(), marks.group());
        }
    }
}

#[test]
fn every_language_fills_every_row() {
    assert_eq!(table::read(TABLES[0]).untranslated(), Vec::<String>::new());
    let left = [
        "../lang/tests/second_language.tsv line 9: `count_files` has no `ru` text",
        "../lang/tests/second_language.tsv line 13: `nand_rename` has no `ru` text",
    ];
    assert_eq!(table::read(TABLES[1]).untranslated(), left);
}

#[test]
fn the_app_offers_the_tables_languages() {
    let codes: Vec<&str> = Language::ALL.iter().map(|language| language.code()).collect();
    assert_eq!(codes, table::read(TABLES[0]).codes);
}

#[test]
fn letters_follow_the_rule() {
    let wrong: Vec<String> = Label::ALL
        .iter()
        .copied()
        .map(|label| (label, letters(label.face(), label.px())))
        .filter(|(label, rule)| label.letters() != *rule)
        .map(|(label, rule)| format!("{}\t{rule}", label.key()))
        .collect();
    assert!(wrong.is_empty(), "letters should be:\n{}", wrong.join("\n"));
}

#[test]
fn status_marks_texts_fit_and_have_no_missing_translation() {
    for label in [Label::SettingStatusMarks, Label::SettingStatusMarksNote] {
        for language in Language::ALL {
            let text = language.text(label);
            assert!(!text.is_empty(), "{label:?} missing in {language:?}");
            assert!(label.face().width(text) <= label.px(), "{label:?} too wide in {language:?}");
        }
    }
}

#[test]
fn platform_labels_and_demo_tag_keep_their_own_faces_and_rooms() {
    assert_eq!((Label::Platform3ds.face_name(), Label::Platform3ds.px()), (FaceName::Small, 170));
    assert_eq!((Label::PlatformNew3ds.face_name(), Label::PlatformNew3ds.px()), (FaceName::Label, 140));
    let (_, rows) = tsv::read(TABLES[0]);
    let demo = rows.iter().find(|row| row.cells[0] == "tag_demo").unwrap();
    assert!(!demo.cells[4].contains('{'), "tag_demo must stand alone: {:?}", demo.cells[4]);
}
