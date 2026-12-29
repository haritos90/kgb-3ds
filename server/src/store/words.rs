//! The one filter for every text of a store.

use lang::capitalized;

/// The longest name, version or caption, in bytes.
pub const MOST_NAME_BYTES: usize = 240;

/// How a text is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// One line: its breaks become spaces.
    Line,
    /// Lines, none of them empty.
    Lines,
}

/// Whether `letter` shows nothing or turns the writing direction.
pub fn is_hidden(letter: char) -> bool {
    letter.is_control()
        || matches!(
            letter,
            '\u{AD}'
                | '\u{61C}'
                | '\u{200B}'
                | '\u{200E}'
                | '\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{E0000}'..='\u{E007F}'
        )
}

/// Whether `letter` leaves no ink on a screen.
fn is_blank(letter: char) -> bool {
    letter.is_whitespace()
        || is_hidden(letter)
        || matches!(
            letter,
            '\u{34F}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200C}'..='\u{200D}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FFA0}'
                | '\u{E0100}'..='\u{E01EF}'
        )
}

/// `name` for comparing by sight: its ink alone, case folded.
pub fn drawn(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for letter in name.chars() {
        if !is_blank(letter) {
            out.extend(letter.to_lowercase());
        }
    }
    out
}

/// Whether a line ends at `letter`.
fn is_break(letter: char) -> bool {
    matches!(letter, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

impl Shape {
    /// `raw` without hidden letters, empty lines and outer space.
    fn clean(self, raw: &str) -> String {
        let end = if self == Shape::Lines { '\n' } else { ' ' };
        let mut text = String::with_capacity(raw.len());
        // What parts the next letter from the last.
        let mut space = String::new();
        for letter in raw.chars() {
            if is_break(letter) {
                space.clear();
                space.push(end);
            } else if letter.is_whitespace() {
                space.push(if letter.is_control() { ' ' } else { letter });
            } else if !is_hidden(letter) {
                if !text.is_empty() {
                    text.push_str(&space);
                }
                space.clear();
                text.push(letter);
            }
        }
        text
    }

    /// `raw` cleaned; none when over `most` bytes.
    pub fn read(self, raw: &str, most: usize) -> Option<String> {
        Some(self.clean(raw)).filter(|text| text.len() <= most)
    }

    /// `raw` cleaned, its end cut past `most` bytes.
    pub fn cut(self, raw: &str, most: usize) -> String {
        let mut text = self.clean(raw);
        text.truncate(text.floor_char_boundary(most));
        // Else a second pass would shorten it again.
        text.truncate(text.trim_end().len());
        text
    }
}

/// A name, a version or a failure's detail.
pub fn named(raw: &str) -> String {
    Shape::Line.cut(raw, MOST_NAME_BYTES)
}

/// Licences as their authors write them.
const LICENCES: [&str; 21] = [
    "0BSD",
    "AGPL-3.0",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC-BY-4.0",
    "CC-BY-NC-4.0",
    "CC-BY-NC-SA-4.0",
    "CC-BY-SA-4.0",
    "CC0-1.0",
    "EPL-2.0",
    "EUPL-1.2",
    "GPL-2.0",
    "GPL-3.0",
    "ISC",
    "LGPL-2.1",
    "LGPL-3.0",
    "MIT",
    "MPL-2.0",
    "WTFPL",
];
/// What may follow, for the versions it covers.
const LICENCE_ENDS: [&str; 4] = ["", "+", "-only", "-or-later"];

/// A licence as its authors write it, however `raw` does.
pub fn licence(raw: &str) -> String {
    let written = |name: &&str| {
        let (own, end) = raw.split_at_checked(name.len())?;
        let is_known = own.eq_ignore_ascii_case(name) && LICENCE_ENDS.contains(&end);
        is_known.then(|| format!("{name}{end}"))
    };
    LICENCES.iter().find_map(written).unwrap_or_else(|| capitalized(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licences_read_as_their_authors_write_them() {
        let written = [
            ("mit", "MIT"),
            ("gpl-3.0", "GPL-3.0"),
            ("GPL-3.0", "GPL-3.0"),
            ("gpl-3.0+", "GPL-3.0+"),
            ("agpl-3.0-only", "AGPL-3.0-only"),
            ("apache-2.0", "Apache-2.0"),
            ("bsd-3-clause", "BSD-3-Clause"),
            ("cc0-1.0", "CC0-1.0"),
            ("zlib", "Zlib"),
            ("unlicense", "Unlicense"),
            ("other", "Other"),
            ("mitre terms", "Mitre terms"),
            ("GPL v3", "GPL v3"),
            ("é", "É"),
            ("", ""),
        ];
        for (raw, shown) in written {
            assert_eq!(licence(raw), shown, "{raw}");
        }
    }

    #[test]
    fn hidden_letters_are_left_out() {
        for hidden in ["\0", "\u{7}", "\u{1b}", "\u{9b}", "\u{200e}", "\u{202e}", "\u{2066}", "\u{feff}", "\u{e0041}"] {
            for shape in [Shape::Line, Shape::Lines] {
                assert_eq!(shape.cut(&format!("{hidden}Sam{hidden}ple{hidden}"), 9), "Sample", "{hidden:?} {shape:?}");
            }
        }
        // Letters of any script stay, joined ones too.
        for text in ["Пример 日本 éa", "عربي עברית", "👩\u{200d}🚀"] {
            assert_eq!(named(text), text);
        }
    }

    #[test]
    fn names_that_draw_alike_compare_as_one() {
        let letters =
            "\u{200d}\u{200c}\u{34f}\u{115f}\u{1160}\u{3164}\u{2800}\u{fe0f}\u{180e}\u{ffa0}\u{e0100}\u{17b4}";
        for blank in letters.chars().chain(['\u{a0}', ' ', '\u{3000}', '\u{200b}']) {
            assert_eq!(drawn(&format!("{blank}Lamp{blank} PLUS")), "lampplus", "{blank:?}");
        }
        for other in ["Lamp-Plus", "Lamp Plus 2", "Lämp Plus"] {
            assert_ne!(drawn(other), "lampplus");
        }
    }

    #[test]
    fn line_breaks_never_leave_an_empty_line() {
        let text = " Go on?\n\n\n \u{3000}\t\u{202e}\r\n\r\nPress A.\n  - a\u{2028}\u{2029}- b\n\n";
        assert_eq!(Shape::Lines.cut(text, 99), "Go on?\nPress A.\n  - a\n- b");
        assert_eq!(Shape::Line.cut("One\n\nTwo\tThree\n", 99), "One Two Three");
        assert_eq!(Shape::Lines.cut("\n \n", 99), "");
    }

    #[test]
    fn a_text_too_long_is_refused_or_cut() {
        for shape in [Shape::Line, Shape::Lines] {
            // What the filter drops does not count.
            assert_eq!(shape.read("abc\u{202e}\n", 3).as_deref(), Some("abc"));
            assert_eq!((shape.read("abcd", 3), shape.cut("abcd", 3)), (None, "abc".into()));
            // A letter is never cut in two.
            assert_eq!((shape.cut("éé", 3), shape.cut("日日", 5)), ("é".into(), "日".into()));
        }
        assert_eq!(named(&"a".repeat(MOST_NAME_BYTES + 1)).len(), MOST_NAME_BYTES);
    }

    #[test]
    fn filtering_a_filtered_text_changes_nothing() {
        // A name or a version, and an app's notes.
        for (shape, most) in [(Shape::Line, MOST_NAME_BYTES), (Shape::Lines, 64 * 1024)] {
            for part in ["", " ", "  ", "\u{3000}", "\t", "\n", "\n  ", "\u{202e} ", "é ", "\u{200d} "] {
                for before in most - 6..=most + 1 {
                    let once = shape.cut(&format!(" {}{part}end ", "a".repeat(before)), most);
                    let is_same = shape.cut(&once, most) == once && shape.read(&once, most).as_ref() == Some(&once);
                    assert!(is_same && once.len() <= most, "{shape:?} {part:?} {before}");
                }
            }
        }
    }
}
