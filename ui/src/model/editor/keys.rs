//! Each page's keys, row by row, sized in parts.

use super::{CaretMove, KeyAction, KeyDef, KeyPage};
use crate::lang::KeyboardId;
use KeyAction::{Backspace, Char, DeleteToEnd, Enter, Move, Page, Redo, Space, System, Tab, Undo};

/// Rows on every page: four, then the page tabs.
pub const ROW_KEYS: usize = 5;

/// A row of keys and the parts its width holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyRow {
    pub parts: u8,
    pub keys: &'static [KeyDef],
}

impl KeyRow {
    /// Where key `index` starts, in parts.
    pub fn start(self, index: usize) -> u8 {
        let before = self.keys.iter().take(index).map(|key| key.skip + key.span).sum::<u8>();
        before + self.keys.get(index).map_or(0, |key| key.skip)
    }
}

/// A standard key: two parts of a sixteen part row.
const fn key(action: KeyAction) -> KeyDef {
    KeyDef { action, span: 2, skip: 0 }
}

const fn wide(action: KeyAction, span: u8) -> KeyDef {
    KeyDef { action, span, skip: 0 }
}

const fn after(skip: u8, def: KeyDef) -> KeyDef {
    KeyDef { skip, ..def }
}

/// One standard key per character, all ASCII.
const fn typed<const N: usize>(text: &[u8; N]) -> [KeyDef; N] {
    let mut keys = [key(Space); N];
    let mut i = 0;
    while i < N {
        keys[i] = key(Char(text[i] as char));
        i += 1;
    }
    keys
}

const fn row(keys: &'static [KeyDef]) -> KeyRow {
    KeyRow { parts: 16, keys }
}

/// The tabs that open each page, then Space and Backspace.
const TABS: [KeyDef; 6] = [
    key(Page(KeyPage::Letters)),
    key(Page(KeyPage::Digits)),
    key(Page(KeyPage::Marks)),
    key(Page(KeyPage::Move)),
    wide(Space, 4),
    wide(Backspace, 4),
];

/// For one line, with the key of the system keyboard.
const LINE_TABS: [KeyDef; 7] = [TABS[0], TABS[1], TABS[2], TABS[3], key(System), wide(Space, 3), wide(Backspace, 3)];

/// A keyboard's letters page and what its letters type.
#[derive(Debug, PartialEq, Eq)]
pub struct Letters {
    /// Its file's name before `.tsv`.
    pub code: &'static str,
    /// What the key opening the letters shows.
    pub label: &'static str,
    /// Letters have capitals; Shift starts row three.
    pub has_case: bool,
    pub rows: [KeyRow; ROW_KEYS - 1],
    /// What Shift types, for each letter it changes.
    pub capitals: &'static [Capital],
    pub held: &'static [HeldLetter],
}

/// A letter and the capital Shift types for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capital {
    pub letter: char,
    pub capital: char,
}

/// A letter and the letters holding it offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldLetter {
    pub letter: char,
    pub offered: &'static [KeyAction],
}

include!(concat!(env!("OUT_DIR"), "/letters.rs"));

/// Every build has it; commands always use it.
pub const ENGLISH: &Letters = &LETTERS[0];

/// A pad of digits as the PIN's, then hex digits.
const DIGITS: [&[KeyDef]; 4] = [
    &[
        wide(Char('1'), 3),
        wide(Char('2'), 3),
        wide(Char('3'), 3),
        after(1, key(Char('a'))),
        key(Char('b')),
        key(Char('c')),
    ],
    &[
        wide(Char('4'), 3),
        wide(Char('5'), 3),
        wide(Char('6'), 3),
        after(1, key(Char('d'))),
        key(Char('e')),
        key(Char('f')),
    ],
    &[
        wide(Char('7'), 3),
        wide(Char('8'), 3),
        wide(Char('9'), 3),
        after(1, key(Char('x'))),
        key(Char(':')),
        key(Char(',')),
    ],
    &[
        wide(Char('.'), 3),
        wide(Char('0'), 3),
        wide(Char('-'), 3),
        after(1, key(Char('+'))),
        key(Char('#')),
        key(Char('%')),
    ],
];

/// Every mark a config file uses, the commonest first.
const MARKS: [&[KeyDef]; 4] = [
    &typed(b"=:;#/\\.,"),
    &typed(b"_-\"'[]{}"),
    &typed(b"()<>|*+%"),
    &[
        key(Char('!')),
        key(Char('?')),
        key(Char('@')),
        key(Char('~')),
        key(Char('$')),
        key(Char('&')),
        key(Tab),
        key(Enter),
    ],
];

/// The caret by character, line, word, page, file; then edits.
const MOVES: [&[KeyDef]; 4] = [
    &[
        wide(Move(CaretMove::LineStart), 4),
        wide(Move(CaretMove::Up), 4),
        wide(Move(CaretMove::LineEnd), 4),
        wide(Move(CaretMove::PageUp), 4),
    ],
    &[
        wide(Move(CaretMove::Left), 4),
        wide(Move(CaretMove::Down), 4),
        wide(Move(CaretMove::Right), 4),
        wide(Move(CaretMove::PageDown), 4),
    ],
    &[
        wide(Move(CaretMove::WordLeft), 4),
        wide(Move(CaretMove::WordRight), 4),
        wide(Move(CaretMove::FileStart), 4),
        wide(Move(CaretMove::FileEnd), 4),
    ],
    &[wide(Enter, 4), key(Tab), wide(DeleteToEnd, 6), key(Undo), key(Redo)],
];

/// One line takes no Tab or Enter: more marks.
const LINE_MARKS: [KeyDef; 8] = typed(b"!?@~$&^`");

/// The caret in one line, by character, word and end.
const LINE_MOVES: [&[KeyDef]; 4] = [
    &[wide(Move(CaretMove::Left), 8), wide(Move(CaretMove::Right), 8)],
    &[wide(Move(CaretMove::WordLeft), 8), wide(Move(CaretMove::WordRight), 8)],
    &[wide(Move(CaretMove::LineStart), 8), wide(Move(CaretMove::LineEnd), 8)],
    &[wide(DeleteToEnd, 16)],
];

impl Letters {
    /// The built keyboard of `id`; both lists share one order.
    pub fn of(id: KeyboardId) -> &'static Letters {
        &LETTERS[id as usize]
    }

    /// What Shift types for `character`.
    pub fn capital(&self, character: char) -> char {
        let given = self.capitals.iter().find(|each| each.letter == character);
        given.map_or(character, |each| each.capital)
    }

    /// What holding `letter` offers; most offer nothing.
    pub fn offered(&self, letter: char) -> &'static [KeyAction] {
        self.held.iter().find(|held| held.letter == letter).map_or(&[], |held| held.offered)
    }
}

/// The rows of `page`, then tabs; `letters` fills letters.
pub(super) fn rows(page: KeyPage, letters: &Letters, is_line: bool) -> [KeyRow; ROW_KEYS] {
    let own = match page {
        KeyPage::Letters => letters.rows,
        KeyPage::Digits => DIGITS.map(row),
        KeyPage::Marks if is_line => [MARKS[0], MARKS[1], MARKS[2], &LINE_MARKS].map(row),
        KeyPage::Marks => MARKS.map(row),
        KeyPage::Move if is_line => LINE_MOVES.map(row),
        KeyPage::Move => MOVES.map(row),
    };
    [own[0], own[1], own[2], own[3], row(if is_line { &LINE_TABS } else { &TABS })]
}
