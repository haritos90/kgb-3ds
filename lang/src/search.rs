//! How every list's search folds text and finds words.

use std::ops::RangeInclusive;

/// The most characters a search keeps.
pub const SEARCH_CHARS: usize = 64;
/// Folded text takes at most this many times its bytes.
pub const FOLD_GROWTH: usize = 2;
/// The most letters one character folds to, as in `ﬃ`.
const LETTERS_MAX: usize = 3;
/// The first character `LATIN` holds.
const LATIN_FIRST: u32 = 0xDF;
/// U+00DF to U+017F as plain letters; `.` keeps the character.
const LATIN: &[u8] = concat!(
    "SaaaaaaAceeeeiiiidnooooo.ouuuuyTy",
    "aaaaaaccccccccddddeeeeeeeeeegggggggghhhhiiiiiiiiiiJJjjkk.lllllll",
    "lllnnnnnnnnnooooooOOrrrrrrssssssssttttttuuuuuuuuuuuuwwyyyzzzzzzs",
)
.as_bytes();
const _: () = assert!(LATIN.len() == 0x180 - LATIN_FIRST as usize);
/// Capitals in `LATIN` that stand for two letters.
const PAIRS: [(u8, [char; 2]); 5] =
    [(b'A', ['a', 'e']), (b'O', ['o', 'e']), (b'S', ['s', 's']), (b'T', ['t', 'h']), (b'J', ['i', 'j'])];
/// Accents written as their own characters.
const MARKS: RangeInclusive<char> = '\u{300}'..='\u{36F}';
/// What `ŉ` puts before its N in capitals.
const APOSTROPHE: char = '\u{2BC}';
/// Full-width forms of the printable ASCII characters.
const FULL_WIDTH: RangeInclusive<u32> = 0xFF01..=0xFF5E;
const FULL_WIDTH_SHIFT: u32 = 0xFEE0;

fn is_mark(letter: char) -> bool {
    MARKS.contains(&letter) || letter == APOSTROPHE
}

/// A small letter without accent or width; some give two.
fn bare(letter: char) -> impl Iterator<Item = char> {
    let code = letter as u32;
    let latin = code.checked_sub(LATIN_FIRST).and_then(|at| LATIN.get(at as usize));
    let letters = match latin {
        _ if letter == 'ё' => [Some('е'), None],
        _ if FULL_WIDTH.contains(&code) => [char::from_u32(code - FULL_WIDTH_SHIFT), None],
        None | Some(b'.') => [Some(letter), None],
        Some(plain) => match PAIRS.iter().find(|(capital, _)| capital == plain) {
            Some((_, pair)) => pair.map(Some),
            None => [Some(char::from(*plain)), None],
        },
    };
    letters.into_iter().flatten()
}

/// The letters `character` stands for, in any script.
fn spelled(character: char) -> impl Iterator<Item = char> {
    let small = character.to_lowercase().filter(|letter| !is_mark(*letter));
    // Through capitals, so that `ς` and `σ` are one letter.
    let cased = small.flat_map(char::to_uppercase).flat_map(char::to_lowercase);
    cased.filter(|letter| !is_mark(*letter)).flat_map(bare)
}

/// The letters `character` stands for; most text is ASCII.
fn letters(character: char) -> [Option<char>; LETTERS_MAX] {
    let mut found = [None; LETTERS_MAX];
    if character.is_ascii() {
        found[0] = Some(character.to_ascii_lowercase());
    } else {
        found.iter_mut().zip(spelled(character)).for_each(|(slot, letter)| *slot = Some(letter));
    }
    found
}

/// `text` as searches compare it: no case, accents, full widths.
pub fn plain(text: &str) -> impl Iterator<Item = char> + Clone + '_ {
    text.chars().flat_map(|character| letters(character).into_iter().flatten())
}

/// `text` from its first letter or digit; all without one.
pub fn from_letter(text: &str) -> &str {
    text.find(char::is_alphanumeric).map_or(text, |at| &text[at..])
}

/// Orders `name` in lists: folded from its letter, then whole.
pub fn name_key(name: &str) -> (String, String) {
    let folded: String = plain(name).collect();
    (from_letter(&folded).to_string(), folded)
}

/// `text` as a search keeps it: single-spaced, at most `SEARCH_CHARS`.
pub fn tidied(text: &str) -> String {
    let spaced = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = spaced.char_indices().nth(SEARCH_CHARS).map_or(spaced.len(), |(end, _)| end);
    spaced[..end].trim_end().to_string()
}

/// Whether `word`, folded already, lies inside `field`.
fn holds(field: &str, word: &str) -> bool {
    let mut wanted = word.chars();
    let Some(first) = wanted.next() else { return true };
    let mut rest = plain(field);
    while let Some(letter) = rest.next() {
        let mut probe = rest.clone();
        if letter == first && wanted.clone().all(|next| probe.next() == Some(next)) {
            return true;
        }
    }
    false
}

/// The typed words, each to be found in some field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Terms {
    /// Folded, a space between words.
    folded: String,
}

impl Terms {
    /// The words of `text` as `tidied` keeps it.
    pub fn of(text: &str) -> Terms {
        let kept = tidied(text);
        let mut folded = String::with_capacity(FOLD_GROWTH * kept.len());
        folded.extend(plain(&kept));
        Terms { folded }
    }

    fn words(&self) -> impl Iterator<Item = &str> {
        self.folded.split(' ').filter(|word| !word.is_empty())
    }

    /// Whether there is no word to find.
    pub fn is_empty(&self) -> bool {
        self.words().next().is_none()
    }

    /// Whether each word is in a field; no words, always.
    pub fn matches(&self, fields: &[&str]) -> bool {
        self.words().all(|word| fields.iter().any(|field| holds(field, word)))
    }

    /// Whether each word is in `folded`, text `plain` made.
    pub fn matches_plain(&self, folded: &str) -> bool {
        self.words().all(|word| folded.contains(word))
    }

    /// Whether all that these match, `older` matches too.
    pub fn narrows(&self, older: &Terms) -> bool {
        older.matches_plain(&self.folded)
    }

    /// The bytes it holds besides its own size.
    pub fn bytes(&self) -> usize {
        self.folded.capacity()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folded(text: &str) -> String {
        plain(text).collect()
    }

    #[test]
    fn accents_cases_and_full_widths_go() {
        assert_eq!(folded("Brindémon"), "brindemon");
        assert_eq!(folded("ÉCRELUNE Brûmolt Ñavarel"), "ecrelune brumolt navarel");
        assert_eq!(folded("Straße STRAẞE Æther Œuvre Þorn"), "strasse strasse aether oeuvre thorn");
        assert_eq!(folded("Łódź Ĳssel ŉ Ŋ ſ ı İ"), "lodz ijssel n n s i i");
        assert_eq!(folded("Brinde\u{301}mon"), "brindemon");
        assert_eq!(folded("ＱＵＡＲＲＹ　３Ｄ！"), "quarry\u{3000}3d!");
        assert_eq!(folded("ラビ×ラビ Ёлка Σοφίας ΣΟΦΊΑΣ"), "ラビ×ラビ елка σοφίασ σοφίασ");
        assert_eq!(folded("ﬃ ΐ"), "ffi ι");
    }

    #[test]
    fn folding_loses_no_letter_settles_at_once_and_at_most_doubles() {
        let mut growth = 0;
        // No letter past these has another case.
        for character in '\0'..='\u{1FFFF}' {
            let once: Vec<char> = letters(character).into_iter().flatten().collect();
            assert!(spelled(character).eq(once.iter().copied()), "{character:?} is cut short");
            if once != [character] {
                let again = once.iter().flat_map(|letter| letters(*letter)).flatten();
                assert!(again.eq(once.iter().copied()), "{character:?} folds further");
            }
            let bytes: usize = once.iter().map(|letter| letter.len_utf8()).sum();
            growth = growth.max(bytes.div_ceil(character.len_utf8()));
        }
        assert_eq!(growth, FOLD_GROWTH);
    }

    #[test]
    fn a_name_is_ordered_from_its_first_letter_or_digit() {
        for (name, start) in [
            ("(Trial A) Quarry", "Trial A) Quarry"),
            ("\"Quarry\" 3D", "Quarry\" 3D"),
            (".quarry", "quarry"),
            ("¿Quarry?", "Quarry?"),
            ("~ 7 Quarries", "7 Quarries"),
            ("Écrelune", "Écrelune"),
            ("【ヨル】ミチ", "ヨル】ミチ"),
            ("!?", "!?"),
            ("", ""),
        ] {
            assert_eq!(from_letter(name), start);
        }
        assert_eq!(name_key("¡Écrelune!"), ("ecrelune!".into(), "¡ecrelune!".into()));
        assert!(name_key("(Quarry") < name_key("Quarry"), "the whole name parts them");
    }

    #[test]
    fn each_word_is_found_in_any_field_and_any_order() {
        let terms = Terms::of("  ult   quarry ");
        assert!(terms.matches(&["Quarry Hunters 4 Ultimate"]));
        assert!(terms.matches(&["Ultimate", "QUARRY"]));
        assert!(!terms.matches(&["Quarry Hunters 4"]) && !terms.matches(&[]));
        assert!(Terms::of("aab").matches(&["aaab"]), "a false start does not hide it");
        assert!(!Terms::of("aab").matches(&["aa", "b"]), "a word lies in one field");
        let folded = folded("Quarry Hunters\tKettle Ink");
        assert!(Terms::of("kettle QUARRY").matches_plain(&folded) && !Terms::of("kettle zebra").matches_plain(&folded));
        assert!(!Terms::of("hunterskettle").matches_plain(&folded) && Terms::default().matches_plain(""));
    }

    #[test]
    fn a_longer_word_or_another_narrows_a_search() {
        let narrows = |text: &str, older: &str| Terms::of(text).narrows(&Terms::of(older));
        for (text, older) in [("quarry", "quarr"), ("quarry", "arr"), ("ink quarry", "QUARRY"), ("a", ""), ("É", "e")]
        {
            assert!(narrows(text, older), "{text} after {older}");
        }
        for (text, older) in [("quarr", "quarry"), ("", "a"), ("quarry", "quarry ink"), ("ink kettle", "inkk")] {
            assert!(!narrows(text, older), "{text} after {older}");
        }
    }

    #[test]
    fn no_word_finds_everything() {
        for text in ["", "   ", "\u{301}", "\u{301} \u{301}"] {
            let terms = Terms::of(text);
            assert!(terms.is_empty() && terms.matches(&["anything"]) && terms.matches(&[]), "{text:?}");
        }
        assert!(!Terms::of("\u{301} a").is_empty());
    }

    #[test]
    fn a_search_is_tidied_and_kept_short() {
        assert_eq!(tidied("  quarry \t \u{3000} hunters\n"), "quarry hunters");
        assert_eq!(tidied(&format!("{} z", "a".repeat(SEARCH_CHARS - 1))), "a".repeat(SEARCH_CHARS - 1));
        assert_eq!(tidied(&"é".repeat(100)).chars().count(), SEARCH_CHARS);
        let long = Terms::of(&"é".repeat(100));
        assert_eq!(long, Terms::of(&"e".repeat(SEARCH_CHARS)));
        assert_eq!(long.bytes(), FOLD_GROWTH * "é".len() * SEARCH_CHARS);
    }
}
