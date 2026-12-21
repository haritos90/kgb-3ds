//! Where the caret may stand: between whole characters as drawn.

/// Marks drawn on the character before them, by code point.
const MARKS: [(u32, u32); 24] = [
    (0x0300, 0x036F),
    (0x0483, 0x0489),
    (0x0591, 0x05BD),
    (0x05BF, 0x05C7),
    (0x0610, 0x061A),
    (0x064B, 0x065F),
    (0x0670, 0x0670),
    (0x06D6, 0x06ED),
    (0x0900, 0x0903),
    (0x093A, 0x094F),
    (0x0951, 0x0957),
    (0x0962, 0x0963),
    (0x0E31, 0x0E31),
    (0x0E34, 0x0E3A),
    (0x0E47, 0x0E4E),
    (0x1AB0, 0x1AFF),
    (0x1DC0, 0x1DFF),
    (0x200D, 0x200D),
    (0x20D0, 0x20FF),
    (0x3099, 0x309A),
    (0xFE00, 0xFE0F),
    (0xFE20, 0xFE2F),
    (0x1F3FB, 0x1F3FF),
    (0xE0100, 0xE01EF),
];
/// Joins the characters either side into one.
const JOINER: char = '\u{200D}';

pub fn is_mark(character: char) -> bool {
    let code = character as u32;
    MARKS.iter().any(|&(first, last)| (first..=last).contains(&code))
}

/// Whether `next` belongs with `previous` on screen.
fn joins(previous: char, next: char) -> bool {
    match (previous, next) {
        ('\r', '\n') => true,
        // A line always starts at a place.
        ('\r' | '\n', _) => false,
        _ => is_mark(next) || previous == JOINER,
    }
}

/// The next place after `at`; the end stays.
pub fn next(text: &str, at: usize) -> usize {
    let mut chars = text[at..].char_indices();
    let Some((_, mut previous)) = chars.next() else { return at };
    for (i, character) in chars {
        if !joins(previous, character) {
            return at + i;
        }
        previous = character;
    }
    text.len()
}

/// The place before `at`; the start stays.
pub fn previous(text: &str, at: usize) -> usize {
    let mut chars = text[..at].char_indices().rev();
    let Some((mut start, mut next)) = chars.next() else { return at };
    for (i, character) in chars {
        if !joins(character, next) {
            break;
        }
        (start, next) = (i, character);
    }
    start
}

/// `at` if it is a place, else the place before.
pub fn settle(text: &str, at: usize) -> usize {
    let at = at.min(text.len());
    let mut place = text.as_bytes()[..at].iter().rposition(|byte| *byte == b'\n').map_or(0, |i| i + 1);
    loop {
        let after = next(text, place);
        if after > at || after == place {
            return place;
        }
        place = after;
    }
}

/// Whether `character` makes words, for moves and the strip.
pub fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}
