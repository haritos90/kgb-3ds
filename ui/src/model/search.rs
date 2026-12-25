//! A list's text search, typed and changed.

use lang::search::{self, Terms};

pub use lang::search::SEARCH_CHARS;

/// What narrows a list: typed words found in row words.
#[derive(Clone, Default, Debug)]
pub struct Search {
    /// As shown: single-spaced, at most `SEARCH_CHARS` long.
    text: String,
    terms: Terms,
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

    /// Takes `text`, a blank one clearing; true once changed.
    pub fn set(&mut self, text: &str) -> bool {
        let kept = search::tidied(text);
        if kept == self.text {
            return false;
        }
        self.terms = Terms::of(&kept);
        self.text = kept;
        self.stamp = self.stamp.wrapping_add(1);
        true
    }

    /// Empties the search; true when there was one.
    pub fn clear(&mut self) -> bool {
        let was_active = self.is_active();
        self.set("");
        was_active
    }

    /// Whether every typed word is in `words`; no search, always.
    pub fn matches(&self, words: &[&str]) -> bool {
        self.terms.matches(words)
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
    fn full_widths_and_more_letters_match_their_plain_forms() {
        assert!(found("quarry 3d", "ＱＵＡＲＲＹ ３Ｄ"));
        assert!(found("３ｄ", "Quarry 3D"));
        assert!(found("thorn", "Þorn") && found("þorn", "Thorn"));
        assert!(found("ijssel", "Ĳssel") && found("sofnj", "ſofŋj"));
        assert!(found("σοφίας", "ΣΟΦΊΑΣ"));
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
