//! A list's text search, and how it matches words.

use std::iter::once;

/// The most characters a search keeps.
pub const SEARCH_CHARS: usize = 64;

/// Letters that match their plain form, in lower case.
const ACCENTED: [(char, &str); 20] = [
    ('a', "àáâãäåāăą"),
    ('c', "çćĉċč"),
    ('d', "ďđð"),
    ('e', "èéêëēĕėęě"),
    ('g', "ĝğġģ"),
    ('h', "ĥħ"),
    ('i', "ìíîïĩīĭįı"),
    ('j', "ĵ"),
    ('k', "ķ"),
    ('l', "ĺļľŀł"),
    ('n', "ñńņňŉ"),
    ('o', "òóôõöøōŏő"),
    ('r', "ŕŗř"),
    ('s', "śŝşš"),
    ('t', "ţťŧ"),
    ('u', "ùúûüũūŭůűų"),
    ('w', "ŵ"),
    ('y', "ýÿŷ"),
    ('z', "źżž"),
    ('е', "ё"),
];
/// Letters that match two plain ones.
const LIGATURES: [(char, [char; 2]); 3] = [('ß', ['s', 's']), ('æ', ['a', 'e']), ('œ', ['o', 'e'])];
/// Marks that join the letter before them.
const COMBINING: std::ops::RangeInclusive<char> = '\u{300}'..='\u{36F}';

/// `character`, its accent off; a ligature gives two.
fn plain(character: char) -> impl Iterator<Item = char> + Clone {
    if let Some((_, [first, second])) = LIGATURES.iter().find(|(own, _)| *own == character) {
        return once(*first).chain(Some(*second));
    }
    let base = ACCENTED.iter().find(|(_, accented)| accented.contains(character)).map_or(character, |(base, _)| *base);
    once(base).chain(None)
}

/// `text` lower case, accents and joining marks off.
fn folded(text: &str) -> impl Iterator<Item = char> + Clone + '_ {
    let letters = text.chars().flat_map(char::to_lowercase).filter(|character| !COMBINING.contains(character));
    letters.flat_map(plain)
}

/// Whether `term` lies inside `word`, as folded.
fn has_term(word: &str, term: &[char]) -> bool {
    let mut rest = folded(word);
    loop {
        let mut probe = rest.clone();
        if term.iter().all(|wanted| probe.next() == Some(*wanted)) {
            return true;
        }
        if rest.next().is_none() {
            return false;
        }
    }
}

/// What narrows a list: typed words found in row words.
#[derive(Clone, Default, Debug)]
pub struct Search {
    /// As shown: single-spaced, at most `SEARCH_CHARS` long.
    text: String,
    /// The typed words, folded.
    terms: Vec<Vec<char>>,
    /// Moves with every change of the text.
    stamp: u32,
}

impl Search {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_active(&self) -> bool {
        !self.text.is_empty()
    }

    /// Moves whenever the text changes.
    pub fn stamp(&self) -> u32 {
        self.stamp
    }

    /// Takes `text`; a blank one clears.
    pub fn set(&mut self, text: &str) {
        let spaced = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let kept: String = spaced.chars().take(SEARCH_CHARS).collect();
        let kept = kept.trim_end();
        if kept == self.text {
            return;
        }
        let terms = kept.split(' ').map(|word| folded(word).collect::<Vec<char>>());
        self.terms = terms.filter(|term| !term.is_empty()).collect();
        self.text = kept.to_string();
        self.stamp = self.stamp.wrapping_add(1);
    }

    /// Empties the search; true when there was one.
    pub fn clear(&mut self) -> bool {
        let was_active = self.is_active();
        self.set("");
        was_active
    }

    /// Whether every typed word is in `words`; no search, always.
    pub fn matches(&self, words: &[&str]) -> bool {
        self.terms.iter().all(|term| words.iter().any(|word| has_term(word, term)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(search: &str, word: &str) -> bool {
        let mut typed = Search::default();
        typed.set(search);
        typed.matches(&[word])
    }

    #[test]
    fn case_does_not_matter_in_any_script_that_has_it() {
        assert!(found("QUARRY hun", "Quarry Hunters 4"));
        assert!(found("quarry", "QUARRY HUNTERS"));
        assert!(found("ПРИВЕТ", "привет, мир"));
        assert!(found("σοφία", "ΣΟΦΊΑ"));
        assert!(!found("quarries", "Quarry Hunters"));
    }

    #[test]
    fn a_plain_letter_finds_its_accented_forms_and_the_other_way() {
        assert!(found("cafe", "Café Étoilé"));
        assert!(found("étoile", "etoile"));
        assert!(found("strasse", "Straße"));
        assert!(found("sahin", "ŞAHİN"));
        assert!(found("aether", "Æther"));
        assert!(found("ёлка", "елка"));
        assert!(!found("cafe", "Cabaret"));
    }

    #[test]
    fn a_decomposed_accent_is_the_same_as_a_whole_one() {
        assert!(found("caf\u{e9}", "cafe\u{301} noir"));
        assert!(found("cafe\u{301}", "caf\u{e9}"));
    }

    #[test]
    fn other_scripts_match_as_typed_and_only_that() {
        assert!(found("ゼルダ", "ゼルダの伝説"));
        assert!(found("伝説", "ゼルダの伝説"));
        assert!(!found("ぜるだ", "ゼルダの伝説"));
        assert!(found("مرحبا", "مرحبا بالعالم"));
    }

    #[test]
    fn every_typed_word_must_be_found_in_any_order() {
        assert!(found("ult quarry", "Quarry Hunters 4 Ultimate"));
        assert!(!found("quarry zebra", "Quarry Hunters 4 Ultimate"));
        let mut typed = Search::default();
        typed.set("ctr bfge");
        assert!(typed.matches(&["Island Villa", "CTR-P-BFGE"]));
        assert!(!typed.matches(&["Island Villa", "CTR-P-ABCD"]));
    }

    #[test]
    fn no_search_finds_everything() {
        let typed = Search::default();
        assert!(!typed.is_active() && typed.matches(&[""]) && typed.matches(&[]));
        assert!(found("   ", "anything"));
        assert!(found("\u{301}", "anything"));
    }

    #[test]
    fn the_text_is_tidied_and_kept_short() {
        let mut typed = Search::default();
        typed.set("  quarry \t  hunters  ");
        assert_eq!(typed.text(), "quarry hunters");
        typed.set(&format!("{} z", "a".repeat(SEARCH_CHARS - 1)));
        assert_eq!(typed.text().chars().count(), SEARCH_CHARS - 1, "no space ends it");
        typed.set(&"é".repeat(100));
        assert_eq!(typed.text().chars().count(), SEARCH_CHARS);
    }

    #[test]
    fn the_stamp_moves_only_with_a_change() {
        let mut typed = Search::default();
        let start = typed.stamp();
        typed.set("a");
        typed.set(" a ");
        assert_eq!(typed.stamp(), start.wrapping_add(1));
        assert!(typed.clear() && !typed.is_active());
        assert_eq!(typed.stamp(), start.wrapping_add(2));
        assert!(!typed.clear());
        assert_eq!(typed.stamp(), start.wrapping_add(2));
    }
}
