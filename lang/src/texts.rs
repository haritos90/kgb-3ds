//! What languages and labels read from the generated tables.

use super::FaceName;
use super::generated::{CODES, FACE_OF, FORM_MARK, LABEL_KEYS, LETTERS, PLURALS, PX, TEXTS};
use super::generated::{Label, Language};

impl Language {
    /// The first column, English; missing texts fall back to it.
    pub const DEFAULT: Language = Language::ALL[0];

    /// The language's column name, also its word in the settings.
    pub fn code(self) -> &'static str {
        CODES[self as usize]
    }

    /// The language's name in itself.
    pub fn name(self) -> &'static str {
        self.text(Label::LanguageName)
    }

    /// The text, or the default language's where there is none.
    pub fn text(self, label: Label) -> &'static str {
        self.own(label).1
    }

    /// The language whose text `label` shows, and that text.
    fn own(self, label: Label) -> (Language, &'static str) {
        let own = TEXTS[self as usize][label as usize];
        if own.is_empty() {
            (Language::DEFAULT, TEXTS[Language::DEFAULT as usize][label as usize])
        } else {
            (self, own)
        }
    }

    /// The label's text with `fills` in its gaps.
    pub fn fill(self, label: Label, fills: &[&str]) -> String {
        fill(self.text(label), fills)
    }

    /// `items` joined two at a time by the `pair` pattern.
    pub fn join<T: AsRef<str>>(self, pair: Label, items: &[T]) -> String {
        let first = items.first().map_or_default(|item| item.as_ref().to_string());
        items.iter().skip(1).fold(first, |joined, item| self.fill(pair, &[&joined, item.as_ref()]))
    }

    /// The counted label's form for `n`, `fills` in its gaps.
    pub fn counted_with(self, label: Label, n: usize, fills: &[&str]) -> String {
        let (language, text) = self.own(label);
        let mut forms = text.split(FORM_MARK);
        let form = forms.clone().nth(PLURALS[language as usize].form(n));
        fill(form.or_else(|| forms.next_back()).unwrap_or_default(), fills)
    }
}

impl Default for Language {
    fn default() -> Language {
        Language::DEFAULT
    }
}

impl Label {
    /// The label's name in the table.
    pub fn key(self) -> &'static str {
        LABEL_KEYS[self as usize]
    }

    /// The font face the label is drawn in.
    pub fn face_name(self) -> FaceName {
        FACE_OF[self as usize]
    }

    /// The room the label has on screen, in pixels.
    pub fn px(self) -> i32 {
        PX[self as usize] as i32
    }

    /// About how many letters fit that room.
    pub fn letters(self) -> u32 {
        LETTERS[self as usize]
    }
}

/// Fills gaps: `{}` in turn, `{2}` with the second value.
fn fill(text: &str, fills: &[&str]) -> String {
    let mut out = String::new();
    let (mut rest, mut next) = (text, 0);
    while let Some((before, after)) = rest.split_once('{') {
        let (inside, tail) = after.split_once('}').unwrap_or((after, ""));
        let place = if inside.is_empty() {
            next
        } else {
            inside.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).unwrap_or(usize::MAX)
        };
        next += 1;
        out.push_str(before);
        out.push_str(fills.get(place).copied().unwrap_or_default());
        rest = tail;
    }
    out.push_str(rest);
    out
}
