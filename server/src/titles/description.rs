//! A title's long description, if it adds to its name.

/// Marks that do not tell two texts apart.
const MARKS: [char; 3] = ['™', '®', '℠'];

/// The words of `text` on single spaces.
fn folded(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What `text` says, apart from case, marks and spacing.
fn gist(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        let mut clean = String::new();
        for character in word.chars() {
            if !MARKS.contains(&character) {
                clean.extend(character.to_lowercase());
            }
        }
        if !clean.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&clean);
        }
    }
    out
}

/// `text` on single spaces, unless empty or repeating `name`.
pub fn added(name: &str, text: &str) -> Option<String> {
    let text = folded(text);
    let says_something = !gist(&text).is_empty();
    (says_something && gist(&text) != gist(name)).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_adds_to_the_name_is_kept() {
        let kept = added("Orbit Notes", "A small notebook for the touch screen.");
        assert_eq!(kept.as_deref(), Some("A small notebook for the touch screen."));
        // Longer than the name is not the same.
        assert_eq!(added("Orbit", "Orbit Notes").as_deref(), Some("Orbit Notes"));
    }

    #[test]
    fn a_text_equal_to_the_name_is_not() {
        assert_eq!(added("Orbit Notes", "Orbit Notes"), None);
    }

    #[test]
    fn case_does_not_tell_texts_apart() {
        assert_eq!(added("Orbit Notes", "ORBIT notes"), None);
        assert_eq!(added("Ärger", "ärger"), None);
    }

    #[test]
    fn an_empty_text_adds_nothing() {
        assert_eq!(added("Orbit Notes", ""), None);
        assert_eq!(added("", ""), None);
    }

    #[test]
    fn spaces_and_line_breaks_alone_add_nothing() {
        assert_eq!(added("Orbit Notes", "   "), None);
        assert_eq!(added("Orbit Notes", " \n\t \r\n"), None);
        assert_eq!(added("Orbit Notes", "\u{3000}\u{a0}"), None);
        assert_eq!(added("Orbit Notes", "  Orbit \n Notes\n "), None);
    }

    #[test]
    fn a_line_break_in_the_middle_is_a_space() {
        let kept = added("Orbit Notes", "A small notebook\nfor the touch screen.\r\n\r\nFree.");
        assert_eq!(kept.as_deref(), Some("A small notebook for the touch screen. Free."));
    }

    #[test]
    fn a_trademark_sign_does_not_tell_texts_apart() {
        assert_eq!(added("Orbit Notes", "Orbit™ Notes"), None);
        assert_eq!(added("Orbit Notes®", "orbit notes"), None);
        assert_eq!(added("Orbit Notes", "Orbit Notes ℠"), None);
        assert_eq!(added("Orbit Notes", "Orbit ™ Notes"), None);
        // The kept text keeps its signs.
        assert_eq!(added("Orbit", "Orbit™ Notes").as_deref(), Some("Orbit™ Notes"));
        // A sign alone says nothing.
        assert_eq!(added("Orbit Notes", "™"), None);
    }

    #[test]
    fn a_different_text_is_kept_whole() {
        let text = "Open source title manager for the 3DS.";
        assert_eq!(added("FBI", text).as_deref(), Some(text));
        assert_eq!(added("", text).as_deref(), Some(text));
    }
}
