//! The card's places: each type's attribute per row and column.

#![expect(clippy::panic, reason = "invalid card table stops the build or test")]

use std::collections::HashSet;
use std::fmt::Write;

#[path = "src/model/card/keys.rs"]
mod keys;

use keys::{ATTRIBUTE_KEYS, TABLE_ROWS, TYPE_KEYS};

/// The file's first line.
pub const HEADER: &str = "type\trow\tcolumn\tattribute";
/// The sides, in the order of the crate's `Column`.
const COLUMNS: [&str; 2] = ["left", "right"];
const COLUMN_NAMES: [&str; 2] = ["Left", "Right"];

/// One place: type, column and attribute as key positions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Place {
    pub card: usize,
    /// From the top, from 1.
    pub row: i32,
    pub column: usize,
    pub attribute: usize,
}

/// Where `key` stands in `keys`; else the build stops.
fn position(keys: &[&str], key: &str, (at, what): (&str, &str)) -> usize {
    keys.iter().position(|known| *known == key).unwrap_or_else(|| panic!("{at}: unknown {what} `{key}`"))
}

/// `line`, read at `at`, as a place.
fn place(at: &str, line: &str) -> Place {
    let fields: Vec<&str> = line.split('\t').collect();
    let [card, row, column, attribute] = fields[..] else { panic!("{at}: {} fields where 4 belong", fields.len()) };
    let row: i32 = row.parse().unwrap_or_else(|_| panic!("{at}: row `{row}` is not a number"));
    assert!((1..=TABLE_ROWS).contains(&row), "{at}: row {row} is outside 1 to {TABLE_ROWS}");
    Place {
        card: position(&TYPE_KEYS, card, (at, "type")),
        row,
        column: position(&COLUMNS, column, (at, "column")),
        attribute: position(&ATTRIBUTE_KEYS, attribute, (at, "attribute")),
    }
}

/// Every place `text` names; a fault stops the build.
pub fn places(file: &str, text: &str) -> Vec<Place> {
    let mut lines = text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty());
    let first = lines.next().map(|(_, line)| line);
    assert!(first == Some(HEADER), "{file}: the first line is not the header `{HEADER}`");
    let (mut cells, mut shown, mut found) = (HashSet::new(), HashSet::new(), Vec::new());
    for (i, line) in lines {
        let at = format!("{file} line {}", i + 1);
        let place = place(&at, line);
        let card = TYPE_KEYS[place.card];
        let is_new = cells.insert((place.card, place.row, place.column));
        assert!(is_new, "{at}: `{card}` names row {} {} twice", place.row, COLUMNS[place.column]);
        let is_new = shown.insert((place.card, place.attribute));
        assert!(is_new, "{at}: `{card}` names `{}` twice", ATTRIBUTE_KEYS[place.attribute]);
        found.push(place);
    }
    let bare = (0..TYPE_KEYS.len()).find(|card| !found.iter().any(|place| place.card == *card));
    assert!(bare.is_none(), "{file}: `{}` has no places", bare.map_or("", |card| TYPE_KEYS[card]));
    found
}

/// `places` as Rust: the table `PLACES` of the crate's `CardPlace`.
pub fn code(places: &[Place]) -> String {
    let mut code = format!("/// Every place, in the file's order.\nstatic PLACES: [CardPlace; {}] = [\n", places.len());
    for place in places {
        let Place { card, row, column, attribute } = place;
        let column = COLUMN_NAMES[*column];
        writeln!(
            code,
            "    CardPlace {{ card: CardType::ALL[{card}], row: {row}, column: Column::{column}, attribute: Attribute::ALL[{attribute}] }},"
        )
        .unwrap();
    }
    code + "];\n"
}
