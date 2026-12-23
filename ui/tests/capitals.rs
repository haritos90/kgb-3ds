//! Every message, value and option starts with a capital.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use std::collections::BTreeSet;
use std::fmt::Debug;

use support::samples;
use ui::canvas::record;
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_note, draw_top};
use ui::{Canvas, Label, Language};

/// What sets a line's messages apart.
const JOINER: &str = "· ";
/// Samples showing a file's lines or an app's words.
const FILES: [&str; 4] = ["browse-text", "editor", "reader", "store-details"];
/// Names written small, then the samples' folders.
const NAMES: [&str; 8] = ["eShop", "nds-bootstrap", "open_agb_firm", "music", "new", "screenshots", "undo", "updates"];
/// The units of a time difference.
const UNITS: [&str; 3] = ["h", "m", "s"];

/// `text` with its first letter small.
fn lowered(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_default(|first| first.to_lowercase().chain(letters).collect())
}

/// Every row's words up to its first gap, lowered.
fn openings() -> BTreeSet<String> {
    let forms = Label::ALL.iter().flat_map(|label| Language::DEFAULT.text(*label).split('|'));
    let heads = forms.filter_map(|form| form.split('{').next()).map(str::trim_end);
    heads.filter(|head| head.starts_with(char::is_alphabetic)).map(lowered).collect()
}

/// Whether a row's text is `part` or opens it.
fn is_of_a_row(part: &str, openings: &BTreeSet<String>) -> bool {
    let goes_on = |row: &String| part.strip_prefix(row.as_str()).is_some_and(|rest| rest.starts_with([' ', ',', ':']));
    openings.contains(part) || openings.iter().any(goes_on)
}

/// The messages of the table in `text` that begin small.
fn small<'a>(text: &'a str, openings: &BTreeSet<String>) -> Vec<&'a str> {
    let is_named = |part: &str| UNITS.contains(&part) || NAMES.iter().any(|name| part.starts_with(name));
    let parts = text.split(JOINER).map(str::trim).filter(|part| part.starts_with(char::is_lowercase));
    parts.filter(|part| is_of_a_row(part, openings) && !is_named(part)).collect()
}

/// Every quoted text of the model's `Debug`.
fn texts(model: &impl Debug) -> BTreeSet<String> {
    let written = format!("{model:?}");
    let (mut found, mut open, mut letters) = (BTreeSet::new(), None, written.char_indices());
    while let Some((at, letter)) = letters.next() {
        match (letter, open) {
            ('\\', _) => drop(letters.next()),
            ('"', None) => open = Some(at + 1),
            ('"', Some(start)) => {
                found.insert(written[start..at].to_string());
                open = None;
            }
            _ => {}
        }
    }
    found
}

/// The texts of `model` that `draw` shows whole.
fn shown(model: &impl Debug, (w, h): (i32, i32), draw: impl FnOnce(&mut Canvas)) -> BTreeSet<String> {
    let mut canvas = Canvas::new(w, h);
    record::start();
    draw(&mut canvas);
    let drawn: BTreeSet<String> = record::finish_with_texts().1.into_iter().map(|drawn| drawn.text).collect();
    texts(model).intersection(&drawn).cloned().collect()
}

#[test]
fn every_text_of_the_table_starts_with_a_capital_on_every_sample() {
    let openings = openings();
    let mut found = BTreeSet::new();
    let mut check = |name: &str, texts: BTreeSet<String>| {
        if FILES.iter().any(|file| name.starts_with(file)) {
            return;
        }
        let ours = texts.iter().flat_map(|text| small(text, &openings));
        found.extend(ours.map(|part| format!("{part:?} on {name}")));
    };
    for (name, model) in samples::tops() {
        check(name, shown(&model, TOP, |canvas| draw_top(canvas, &model)));
    }
    for (name, model) in samples::bottoms() {
        check(name, shown(&model, BOTTOM, |canvas| draw_bottom(canvas, &model)));
    }
    for (name, noted) in samples::picture::noted() {
        check(name, shown(&noted.text, TOP, |canvas| draw_note(canvas, &noted.text, noted.tone)));
    }
    assert!(found.is_empty(), "begin small: {found:#?}");
}

#[test]
fn a_part_after_a_dot_is_a_message_of_its_own() {
    let openings = openings();
    assert_eq!(small("FBI.cia · copy", &openings), ["copy"]);
    assert_eq!(small("off", &openings), ["off"]);
    assert_eq!(small("no Wi-Fi", &openings), ["no Wi-Fi"]);
    assert!(small("Folder · 12 items · eShop purchases · copies.zip", &openings).is_empty());
}
