//! Titles and labels draw without a placeholder, CJK aside.

#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

use std::collections::BTreeSet;
use std::fs;

use ui::font::{BIG, BODY, BOLD, FINE, Face, LABEL, READ_10, READ_12, READ_15, READ_18, READ_21, SMALL, TINY, TITLE};

const FACES: [&Face; 13] =
    [BIG, TITLE, BOLD, BODY, READ_10, READ_12, READ_15, READ_18, READ_21, LABEL, SMALL, FINE, TINY];
/// Faces that draw title and file names.
const NAME_FACES: [&Face; 10] = [TITLE, BOLD, BODY, READ_10, READ_12, READ_15, READ_18, READ_21, LABEL, SMALL];
/// Circled digits stand a little above the capitals.
const CIRCLE_OVERHANG: i32 = 4;
/// What the games table's names and publishers spell, CJK aside.
const TABLE_CHARACTERS: &str = " !\"#$&'()+,-./0123456789:?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[]_abcdefghijklmnopqrstuvwxyz~©®´×áäçéñóöüΨω‐―’”•…™ⅠⅡⅢⅣⅦⅧⅩ↑∞≒≠①②③○★☆♡♥♪";
const TRANSLATIONS: &str = "../lang/translations.tsv";
/// Hangul, kana, CJK and fullwidth forms.
const OUT_OF_SCOPE: [(u32, u32); 7] = [
    (0x1100, 0x11FF),
    (0x3000, 0x33FF),
    (0x3400, 0x9FFF),
    (0xAC00, 0xD7AF),
    (0xF900, 0xFAFF),
    (0xFF00, 0xFFEF),
    (0x20000, 0x2FFFF),
];

fn is_in_scope(character: char) -> bool {
    !character.is_control() && !OUT_OF_SCOPE.iter().any(|&(first, last)| (first..=last).contains(&(character as u32)))
}

/// What the translations and `more` spell.
fn used_characters(more: &str) -> BTreeSet<char> {
    let translations = fs::read_to_string(format!("{}/{TRANSLATIONS}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    translations.chars().chain(more.chars()).filter(|&character| is_in_scope(character)).collect()
}

fn missing(face: &Face, used: &BTreeSet<char>) -> String {
    used.iter().filter(|&&character| u32::from(face.glyph(character).ch) != character as u32).collect()
}

#[test]
fn name_faces_draw_every_title_character() {
    let used = used_characters(TABLE_CHARACTERS);
    for face in NAME_FACES {
        let lacking = missing(face, &used);
        assert!(lacking.is_empty(), "{} px lacks {lacking}", face.size_px);
    }
}

#[test]
fn every_face_draws_every_label() {
    let used = used_characters("");
    for face in FACES {
        let lacking = missing(face, &used);
        assert!(lacking.is_empty(), "{} px lacks {lacking}", face.size_px);
    }
}

#[test]
fn symbols_beside_the_letters_keep_their_place_on_the_baseline() {
    for face in NAME_FACES {
        for character in "★♪Ⅳ①ω".chars() {
            let glyph = face.glyph(character);
            assert!(
                glyph.h > 0 && i32::from(glyph.top) <= face.ascent + CIRCLE_OVERHANG,
                "{character} at {} px",
                face.size_px
            );
        }
    }
}
