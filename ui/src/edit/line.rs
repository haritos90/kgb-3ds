//! One line being typed: a search, a name.

use super::{clusters, moves};
use crate::model::{CaretMove, KeyAction, LineField};

/// `text` without what one line cannot show.
fn printable(text: &str) -> impl Iterator<Item = char> {
    text.chars().filter(|character| !character.is_control())
}

impl LineField {
    /// `text` whole, the caret after it.
    pub fn new(text: &str, hint: &'static str, most: usize) -> LineField {
        let mut held = String::with_capacity(text.len().max(most));
        held.extend(printable(text));
        LineField { caret: held.len(), text: held, hint, most }
    }

    /// A file's `name`, the caret before its extension.
    pub fn file(name: &str, hint: &'static str, most: usize) -> LineField {
        let mut line = LineField::new(name, hint, most);
        // A name that starts with its only dot has none.
        line.caret = line.text.rfind('.').filter(|at| *at > 0).unwrap_or(line.caret);
        line
    }

    /// Takes what fits of `text`, the caret after it.
    pub fn put(&mut self, text: &str) {
        let mut room = self.room();
        self.text.clear();
        for character in printable(text) {
            let Some(left) = room.checked_sub(character.len_utf16()) else { break };
            room = left;
            self.text.push(character);
        }
        self.caret = self.text.len();
    }

    /// Its most units, or a longer first text's.
    pub fn room(&self) -> usize {
        self.most.max(self.text.encode_utf16().count())
    }

    /// Does what a key does; whether the text changed.
    pub fn apply(&mut self, action: KeyAction) -> bool {
        let text = &self.text;
        match action {
            KeyAction::Char(character) => return self.insert(character),
            KeyAction::Space => return self.insert(' '),
            KeyAction::Backspace => return self.delete(clusters::previous(text, self.caret), self.caret),
            KeyAction::DeleteToEnd => return self.delete(self.caret, text.len()),
            KeyAction::Clear => return self.delete(0, text.len()),
            KeyAction::Move(motion) => {
                self.caret = match motion {
                    CaretMove::Left => clusters::previous(text, self.caret),
                    CaretMove::Right => clusters::next(text, self.caret),
                    CaretMove::WordLeft => moves::word_left(text, self.caret),
                    CaretMove::WordRight => moves::word_right(text, self.caret),
                    CaretMove::Up | CaretMove::PageUp | CaretMove::LineStart | CaretMove::FileStart => 0,
                    CaretMove::Down | CaretMove::PageDown | CaretMove::LineEnd | CaretMove::FileEnd => text.len(),
                }
            }
            KeyAction::Enter
            | KeyAction::Tab
            | KeyAction::Undo
            | KeyAction::Redo
            | KeyAction::Shift
            | KeyAction::Page(_)
            | KeyAction::System => {}
        }
        false
    }

    /// Types `character` at the caret; refused past the most.
    fn insert(&mut self, character: char) -> bool {
        if self.text.encode_utf16().count() + character.len_utf16() > self.most {
            return false;
        }
        self.text.insert(self.caret, character);
        self.caret += character.len_utf8();
        true
    }

    /// Deletes bytes `start..end`; the caret goes there.
    fn delete(&mut self, start: usize, end: usize) -> bool {
        self.text.replace_range(start..end, "");
        self.caret = start;
        start < end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `line` after `keys`: letters type, `<` is Backspace.
    fn typed(line: &mut LineField, keys: &str) -> String {
        for key in keys.chars() {
            line.apply(if key == '<' { KeyAction::Backspace } else { KeyAction::Char(key) });
        }
        line.text.clone()
    }

    fn moved(line: &mut LineField, motions: &[CaretMove]) -> usize {
        motions.iter().for_each(|motion| assert!(!line.apply(KeyAction::Move(*motion)), "a move types nothing"));
        line.caret
    }

    #[test]
    fn keys_type_and_delete_where_the_caret_stands() {
        let mut line = LineField::new("quarry", "", 64);
        assert_eq!(typed(&mut line, "x<s"), "quarrys", "the caret starts at the end");
        assert_eq!(moved(&mut line, &[CaretMove::Left; 7]), 0);
        assert!(!line.apply(KeyAction::Backspace), "nothing before the caret");
        assert_eq!(typed(&mut line, "a"), "aquarrys");
        assert!(line.apply(KeyAction::DeleteToEnd));
        assert_eq!((line.text.as_str(), line.caret), ("a", 1));
        assert!(!line.apply(KeyAction::DeleteToEnd) && line.apply(KeyAction::Space));
        assert!(line.apply(KeyAction::Clear) && !line.apply(KeyAction::Clear));
        assert_eq!((line.text.as_str(), line.caret), ("", 0));
    }

    #[test]
    fn the_caret_moves_by_letters_words_and_to_the_ends() {
        let mut line = LineField::new("Moon Garden", "", 64);
        assert_eq!(moved(&mut line, &[CaretMove::WordLeft]), 5);
        assert_eq!(moved(&mut line, &[CaretMove::Up]), 0);
        assert_eq!(moved(&mut line, &[CaretMove::WordRight, CaretMove::Right]), 5);
        assert_eq!(moved(&mut line, &[CaretMove::Down, CaretMove::Right]), 11);
        assert_eq!(moved(&mut line, &[CaretMove::LineStart, CaretMove::Left]), 0);
    }

    #[test]
    fn an_accent_goes_with_its_letter() {
        let mut line = LineField::new("cafe\u{301}", "", 64);
        assert_eq!(moved(&mut line, &[CaretMove::Left]), 3, "the caret never stands inside it");
        moved(&mut line, &[CaretMove::Right]);
        assert_eq!(typed(&mut line, "<"), "caf");
    }

    #[test]
    fn typing_stops_at_the_most_and_a_longer_first_text_stays_whole() {
        let mut line = LineField::new("ab", "", 3);
        assert_eq!(typed(&mut line, "éd"), "abé", "an accent counts once");
        assert!(!line.apply(KeyAction::Space));
        assert_eq!(typed(&mut line, "<\u{1F600}"), "ab", "the card counts two units for it");
        assert_eq!(typed(&mut line, "<\u{1F600}c"), "a\u{1F600}");
        let mut long = LineField::new("abcde", "", 3);
        assert_eq!(typed(&mut long, "f<"), "abcd");
    }

    #[test]
    fn a_text_put_is_cut_at_the_most_between_characters() {
        let mut line = LineField::new("ab", "", 4);
        for (put, kept) in
            [("quarry", "quar"), ("\u{e9}t\u{e9}s.", "\u{e9}t\u{e9}s"), ("abc\u{1F600}d", "abc"), ("a\nb\tcde", "abcd")]
        {
            line.put(put);
            assert_eq!((line.text.as_str(), line.caret), (kept, kept.len()));
        }
        let mut long = LineField::new("abcde", "", 3);
        long.put("fghijk");
        assert_eq!(long.text, "fghij", "as long as the first text");
    }

    #[test]
    fn a_file_s_name_opens_with_the_caret_before_its_extension() {
        for (name, caret) in [("quarry.cia", 6), ("a.tar.gz", 5), ("notes", 5), (".nomedia", 8), ("", 0)] {
            assert_eq!(LineField::file(name, "", 255).caret, caret, "{name}");
        }
    }

    #[test]
    fn a_line_holds_no_line_ends_or_other_controls() {
        let mut line = LineField::new("one\r\ntwo\t", "", 64);
        assert_eq!(line.text.as_str(), "onetwo");
        for action in [KeyAction::Enter, KeyAction::Tab, KeyAction::Undo, KeyAction::System] {
            assert!(!line.apply(action), "{action:?}");
        }
        line.put("three\0");
        assert_eq!((line.text.as_str(), line.caret), ("three", 5));
    }

    #[test]
    fn typing_up_to_the_most_takes_no_more_memory() {
        let mut line = LineField::new("", "", 64);
        let room = line.text.capacity();
        typed(&mut line, &"a".repeat(80));
        assert_eq!((line.text.len(), line.text.capacity()), (64, room));
    }
}
