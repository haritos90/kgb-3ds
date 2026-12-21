//! The title card's table: places per type, values per attribute.

mod keys;

pub use keys::{ATTRIBUTE_KEYS, TABLE_ROWS, TYPE_KEYS};

use super::{Part, Tone};

/// A type of software, with its own places.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CardType {
    /// A 3DS game or demo, or its update or DLC.
    Game,
    Homebrew,
    System,
    /// A DS game or DSiWare.
    Ds,
    Gba,
    /// A game of an older system.
    Older,
}

impl CardType {
    /// In the order of `TYPE_KEYS`.
    pub const ALL: [Self; 6] = [Self::Game, Self::Homebrew, Self::System, Self::Ds, Self::Gba, Self::Older];

    /// Its name in `title_card.tsv`.
    pub fn key(self) -> &'static str {
        TYPE_KEYS[self as usize]
    }

    /// Its places, as `title_card.tsv` names them.
    pub fn places(self) -> impl Iterator<Item = &'static CardPlace> {
        PLACES.iter().filter(move |place| place.card == self)
    }

    /// Whether it shows `attribute` anywhere.
    pub fn shows(self, attribute: Attribute) -> bool {
        self.places().any(|place| place.attribute == attribute)
    }
}

/// An attribute the card's table can show.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Attribute {
    Type,
    Form,
    Via,
    Runs,
    Base,
    Update,
    Dlc,
    Publisher,
    Code,
    Version,
    Latest,
    PlayTime,
    ScreenTime,
    Launches,
    Last,
    Encryption,
}

impl Attribute {
    /// In the order of `ATTRIBUTE_KEYS`.
    pub const ALL: [Self; 16] = [
        Self::Type,
        Self::Form,
        Self::Via,
        Self::Runs,
        Self::Base,
        Self::Update,
        Self::Dlc,
        Self::Publisher,
        Self::Code,
        Self::Version,
        Self::Latest,
        Self::PlayTime,
        Self::ScreenTime,
        Self::Launches,
        Self::Last,
        Self::Encryption,
    ];

    /// Its name in `title_card.tsv`.
    pub fn key(self) -> &'static str {
        ATTRIBUTE_KEYS[self as usize]
    }
}

/// A side of the card's table.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Column {
    Left,
    Right,
}

/// Where a type shows an attribute.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CardPlace {
    pub card: CardType,
    /// From the top, from 1.
    pub row: i32,
    pub column: Column,
    pub attribute: Attribute,
}

include!(concat!(env!("OUT_DIR"), "/card.rs"));

/// A cell's words in a tone, or a part's mark.
#[derive(Clone, PartialEq, Debug)]
pub enum CellValue {
    Text(String, Tone),
    /// A tick or a cross, in the part's tone.
    Mark(Part),
}

/// The list's letter for a part, before the part's label.
#[derive(Clone, PartialEq, Debug)]
pub struct Letter {
    pub text: String,
    pub part: Part,
}

/// One attribute: its label, value and widest value.
#[derive(Clone, PartialEq, Debug)]
pub struct TableCell {
    pub attribute: Attribute,
    pub label: String,
    pub value: CellValue,
    /// The widest value of this type here; columns hold still.
    pub widest: String,
    pub letter: Option<Letter>,
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn each_type_and_attribute_has_its_own_key() {
        let types: Vec<&str> = CardType::ALL.iter().map(|card| card.key()).collect();
        let attributes: Vec<&str> = Attribute::ALL.iter().map(|attribute| attribute.key()).collect();
        assert_eq!(types, TYPE_KEYS);
        assert_eq!(attributes, ATTRIBUTE_KEYS);
        assert!(CardType::ALL.iter().enumerate().all(|(i, card)| *card as usize == i));
        assert!(Attribute::ALL.iter().enumerate().all(|(i, attribute)| *attribute as usize == i));
    }

    /// System parts take a game's places; its version sits lower.
    const MOVED: [(CardType, Attribute); 1] = [(CardType::System, Attribute::Version)];

    #[test]
    fn an_attribute_keeps_its_place_on_every_type() {
        for attribute in Attribute::ALL {
            let at: HashSet<(i32, Column)> = PLACES
                .iter()
                .filter(|place| place.attribute == attribute && !MOVED.contains(&(place.card, attribute)))
                .map(|place| (place.row, place.column))
                .collect();
            assert!(at.len() <= 1, "{}: {at:?}", attribute.key());
        }
    }
}
