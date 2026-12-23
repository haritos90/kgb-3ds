//! Which table row a drawn text was made from.

use std::collections::BTreeSet;

use ui::lang::capitalized;
use ui::{Label, Language};

/// A row's form split into the words around its gaps.
struct Pieces {
    label: Label,
    words: Vec<String>,
}

impl Pieces {
    fn letters(&self) -> usize {
        self.words.iter().map(|word| letters(word)).sum()
    }

    /// How closely `drawn` follows the form, if at all.
    fn likeness(&self, drawn: &str) -> Option<Likeness> {
        let (first, last) = (&self.words[0], &self.words[self.words.len() - 1]);
        if self.words.len() == 1 && *first == drawn {
            return Some(Likeness::Whole);
        }
        let mut rest = drawn;
        let in_order = self.words.iter().all(|word| {
            let at = rest.find(word.as_str());
            at.inspect(|at| rest = &rest[at + word.len()..]).is_some()
        });
        if self.words.len() > 1 && in_order && drawn.starts_with(first.as_str()) && drawn.ends_with(last.as_str()) {
            return Some(Likeness::Filled);
        }
        let is_worded =
            |word: &String| letters(word) > 2 && word.chars().any(|character| character.is_ascii_alphabetic());
        let is_part = |word: &String| is_worded(word) && (word.contains(drawn) || drawn.contains(word.as_str()));
        (letters(drawn) > 2 && self.words.iter().any(is_part)).then_some(Likeness::Part)
    }
}

/// How a drawn text matches a row, the closest first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Likeness {
    Whole,
    /// The row with values in its gaps.
    Filled,
    /// A wrapped line of it, or a text holding it.
    Part,
}

fn letters(text: &str) -> usize {
    text.chars().filter(|character| character.is_alphabetic()).count()
}

/// Letters `language` writes that the default never does.
fn marks(language: Language) -> BTreeSet<char> {
    let chars = |language: Language| {
        Label::ALL.iter().copied().flat_map(|label| language.text(label).chars()).collect::<BTreeSet<_>>()
    };
    chars(language).difference(&chars(Language::DEFAULT)).copied().collect()
}

/// A form's words around its gaps, empty ends kept.
fn words(form: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut rest = form;
    while let Some((before, after)) = rest.split_once('{') {
        words.push(before.to_string());
        rest = after.split_once('}').map_or("", |(_, tail)| tail);
    }
    words.push(rest.to_string());
    words
}

/// The row `drawn` likely comes from, first on a tie.
pub fn of(drawn: &str, language: Language) -> Option<&'static str> {
    // Names and paths are written alike in every language.
    let marks = marks(language);
    if !drawn.chars().any(|character| marks.contains(&character)) {
        return None;
    }
    let forms = |written: fn(&str) -> String| {
        let labels = Label::ALL.iter().copied();
        let of_label = move |label: Label| {
            language.text(label).split('|').map(move |form| Pieces { label, words: words(&written(form)) })
        };
        labels.flat_map(of_label)
    };
    // Where a line begins, a row is raised.
    let rated = (forms(str::to_string).chain(forms(capitalized)))
        .filter(|candidate| candidate.letters() > 0)
        .filter_map(|candidate| candidate.likeness(drawn).map(|like| (like, candidate)));
    let best = rated.min_by_key(|(like, pieces)| (*like, std::cmp::Reverse(pieces.letters())));
    best.map(|(_, pieces)| pieces.label.key())
}
