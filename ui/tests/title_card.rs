//! The card's data file: the build takes only sound lines.
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failure here stops the run")]

#[path = "../card.rs"]
mod card;

use ui::model::{ATTRIBUTE_KEYS, CardType, Column, TYPE_KEYS};

const FILE: &str = "title_card.tsv";

fn shipped() -> String {
    std::fs::read_to_string(FILE).unwrap()
}

/// `lines` after the header.
fn table(lines: &[&str]) -> String {
    [card::HEADER].iter().chain(lines).flat_map(|line| [line, "\n"]).collect()
}

/// One place per type but `game`; a test's lines decide.
fn others() -> Vec<String> {
    TYPE_KEYS[1..].iter().map(|key| format!("{key}\t1\tleft\ttype")).collect()
}

/// What the build says when it stops on `text`.
fn stop(text: &str) -> String {
    let stopped = std::panic::catch_unwind(|| card::places(FILE, text)).expect_err("the build stops");
    *stopped.downcast::<String>().expect("a message")
}

/// Why `lines`, with every other type placed, do not build.
fn fault(lines: &[&str]) -> String {
    let others = others();
    let all: Vec<&str> = lines.iter().copied().chain(others.iter().map(String::as_str)).collect();
    stop(&table(&all))
}

#[test]
fn the_shipped_file_builds() {
    let places = card::places(FILE, &shipped());
    assert_eq!(card::code(&places).matches("CardPlace {").count(), places.len());
}

#[test]
fn each_type_shows_the_places_the_file_names() {
    let places = card::places(FILE, &shipped());
    for (i, card) in CardType::ALL.into_iter().enumerate() {
        let named: Vec<(i32, bool, &str)> = places
            .iter()
            .filter(|place| place.card == i)
            .map(|place| (place.row, place.column == 0, ATTRIBUTE_KEYS[place.attribute]))
            .collect();
        let built: Vec<(i32, bool, &str)> =
            card.places().map(|place| (place.row, place.column == Column::Left, place.attribute.key())).collect();
        assert_eq!(built, named, "{}", card.key());
    }
}

#[test]
fn a_line_that_does_not_read_stops_the_build() {
    assert!(fault(&["game\t1\tleft"]).contains("line 2: 3 fields"));
    assert!(fault(&["game\tfirst\tleft\ttype"]).contains("line 2: row `first`"));
    assert!(fault(&["game\t1\tmiddle\ttype"]).contains("line 2: unknown column `middle`"));
    assert!(stop("type\trow\n").contains("header"));
}

#[test]
fn a_place_or_attribute_named_twice_stops_the_build() {
    assert!(fault(&["game\t1\tleft\ttype", "game\t1\tleft\tform"]).contains("line 3: `game` names row 1 left twice"));
    assert!(fault(&["game\t1\tleft\ttype", "game\t2\tright\ttype"]).contains("line 3: `game` names `type` twice"));
}

#[test]
fn an_unknown_type_or_attribute_stops_the_build() {
    assert!(fault(&["arcade\t1\tleft\ttype"]).contains("line 2: unknown type `arcade`"));
    assert!(fault(&["game\t1\tleft\tcolour"]).contains("line 2: unknown attribute `colour`"));
}

#[test]
fn a_row_out_of_range_stops_the_build() {
    assert!(fault(&["game\t0\tleft\ttype"]).contains("line 2: row 0 is outside 1 to 5"));
    assert!(fault(&["game\t6\tleft\ttype"]).contains("line 2: row 6 is outside 1 to 5"));
    assert!(fault(&[]).contains("`game` has no places"));
}
