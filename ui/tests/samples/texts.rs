//! The language the samples are written in.

use std::cell::Cell;

use ui::Language;
use ui::lang::{Label, capitalized};

thread_local! {
    static LANGUAGE: Cell<Language> = const { Cell::new(Language::DEFAULT) };
}

/// Writes the samples' texts in `language` from now on.
pub fn set_language(language: Language) {
    LANGUAGE.set(language);
}

pub fn language() -> Language {
    LANGUAGE.get()
}

pub(super) fn text(label: Label) -> String {
    language().text(label).to_string()
}

/// A text as a line of its own starts.
pub(super) fn capital(label: Label) -> String {
    capitalized(&text(label))
}

pub(super) fn fill(label: Label, fills: &[&str]) -> String {
    language().fill(label, fills)
}
