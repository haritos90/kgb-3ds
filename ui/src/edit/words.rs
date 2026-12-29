//! The word strip: the file's own words fitting the caret.

use super::clusters::is_word;

/// Most words the strip offers.
pub const WORDS_SHOWN: usize = 4;
/// Longer words would not fit the strip.
const WORD_MOST_CHARS: usize = 24;
/// Values that swap for each other.
const OPPOSITES: [(&str, &str); 5] =
    [("true", "false"), ("on", "off"), ("yes", "no"), ("enabled", "disabled"), ("0", "1")];
/// Where a line's key ends and its value starts.
const SEPARATORS: [char; 2] = ['=', ':'];
const COMMENTS: [&str; 3] = [";", "#", "//"];

/// The bytes of the word at `at`; empty between words.
pub fn around(text: &str, at: usize) -> (usize, usize) {
    let before = text[..at].char_indices().rev().take_while(|(_, character)| is_word(*character)).last();
    let after = text[at..].char_indices().find(|(_, character)| !is_word(*character));
    (before.map_or(at, |(i, _)| i), after.map_or(text.len(), |(i, _)| at + i))
}

/// Every whole word of `text`.
fn words_of(text: &str) -> impl Iterator<Item = &str> {
    text.split(|character: char| !is_word(character)).filter(|word| !word.is_empty())
}

/// `word` with its first letter a capital.
fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_default(|first| first.to_uppercase().chain(chars).collect())
}

/// The value that swaps for `word`, in its case.
fn opposite(word: &str) -> Option<String> {
    let lower = word.to_lowercase();
    let swapped = |&(one, two): &(&'static str, &'static str)| match lower.as_str() {
        found if found == one => Some(two),
        found if found == two => Some(one),
        _ => None,
    };
    let other = OPPOSITES.iter().find_map(swapped)?;
    let is_shouted = word.chars().any(char::is_uppercase) && !word.chars().any(char::is_lowercase);
    Some(match () {
        () if is_shouted => other.to_uppercase(),
        () if word.starts_with(char::is_uppercase) => capitalized(other),
        () => other.to_string(),
    })
}

/// Whether `word` starts with `typed`, whatever the case.
fn starts_folded(word: &str, typed: &str) -> bool {
    let mut letters = word.chars().flat_map(char::to_lowercase);
    typed.chars().flat_map(char::to_lowercase).all(|letter| letters.next() == Some(letter))
}

/// A line's value, if it is one word.
fn value_of(line: &str) -> Option<&str> {
    let line = line.trim();
    if COMMENTS.iter().any(|mark| line.starts_with(mark)) {
        return None;
    }
    let value = if let Some(at) = line.find(SEPARATORS) {
        &line[at + 1..]
    } else {
        let mut parts = line.split_whitespace();
        let (Some(_), Some(value), None) = (parts.next(), parts.next(), parts.next()) else { return None };
        value
    };
    let value = value.trim().trim_end_matches(',').trim_end().trim_matches('"');
    (!value.is_empty() && value.chars().all(is_word)).then_some(value)
}

/// `words` without repeats, the commonest first, ties as they came.
#[optimize(size)]
fn by_count<'a>(words: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut ranked: Vec<(&'a str, usize, usize)> = Vec::new();
    for (i, word) in words.enumerate() {
        if let Some(slot) = ranked.iter_mut().find(|(known, _, _)| *known == word) {
            slot.1 += 1;
        } else {
            ranked.push((word, 1, i));
        }
    }
    for i in 1..ranked.len() {
        let mut at = i;
        while at > 0
            && (ranked[at].1 > ranked[at - 1].1
                || (ranked[at].1 == ranked[at - 1].1 && ranked[at].2 < ranked[at - 1].2))
        {
            ranked.swap(at - 1, at);
            at -= 1;
        }
    }
    let mut out = Vec::with_capacity(ranked.len());
    for (word, _, _) in ranked {
        out.push(word);
    }
    out
}

/// The strip at byte `at`: opposite, words begun, common values.
pub fn words(text: &str, at: usize) -> Vec<String> {
    let (start, end) = around(text, at);
    let (here, typed) = (&text[start..end], &text[start..at]);
    let mut offered: Vec<String> = Vec::with_capacity(WORDS_SHOWN);
    let mut offer = |word: &str| {
        let is_new = word != here && !offered.iter().any(|known| known == word);
        if offered.len() < WORDS_SHOWN && is_new && word.chars().count() <= WORD_MOST_CHARS {
            offered.push(word.to_string());
        }
    };
    if let Some(other) = opposite(here) {
        offer(&other);
    }
    let longer = typed.chars().count();
    let begun = |word: &&str| !typed.is_empty() && word.chars().count() > longer && starts_folded(word, typed);
    by_count(words_of(text).filter(begun)).into_iter().for_each(&mut offer);
    by_count(text.lines().filter_map(value_of)).into_iter().for_each(&mut offer);
    offered
}
