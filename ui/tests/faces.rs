//! Labels are drawn in the faces their table rows name.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use std::collections::BTreeSet;
use std::path::Path;
use std::{fs, ptr};

use support::samples;
use ui::canvas::record::{self, Drawn};
use ui::font::Face;
use ui::lang::{self, FaceName};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_note, draw_top};
use ui::{Canvas, Label, Language};

/// The faces, which screens reach only through `Text`.
const FACES: [&str; 13] = [
    "BIG", "TITLE", "BOLD", "BODY", "READ_10", "READ_12", "READ_15", "READ_18", "READ_21", "LABEL", "SMALL", "FINE",
    "TINY",
];
/// Where a file's unit tests begin.
const TESTS: &str = "\nmod tests {";

/// Every text the samples draw, in the default language.
fn drawn() -> Vec<Drawn> {
    samples::texts::set_language(Language::DEFAULT);
    let (mut top, mut bottom) = (Canvas::new(TOP.0, TOP.1), Canvas::new(BOTTOM.0, BOTTOM.1));
    record::start();
    samples::tops().iter().for_each(|(_, model)| draw_top(&mut top, model));
    samples::bottoms().iter().for_each(|(_, model)| draw_bottom(&mut bottom, model));
    for (_, noted) in samples::picture::noted() {
        draw_top(&mut top, &noted.top);
        draw_note(&mut top, &noted.text, noted.tone);
        draw_bottom(&mut bottom, &noted.bottom);
        draw_note(&mut bottom, &noted.text, noted.tone);
    }
    record::finish_with_texts().1
}

/// The table's name for `face`; reading faces have none.
fn name(face: &Face) -> Option<FaceName> {
    FaceName::ALL.into_iter().find(|name| ptr::eq(lang::face(*name), face))
}

#[test]
fn every_label_is_drawn_in_the_face_its_row_names() {
    let drawn = drawn();
    let faces_of = |text: &str| -> Vec<FaceName> {
        drawn.iter().filter(|seen| seen.text == text).filter_map(|seen| name(seen.face)).collect()
    };
    let text = |label: Label| Language::DEFAULT.text(label);
    // Shared texts, and lone marks keys type, hide their label.
    let is_alone = |label: Label| {
        let own = text(label);
        let is_mark = own.chars().count() == 1 && !own.chars().all(char::is_alphanumeric);
        // Causes and advice are raised where shown.
        let is_cause = ["error_", "fix_"].iter().any(|kind| label.key().starts_with(kind));
        !is_mark && !is_cause && Label::ALL.iter().filter(|other| text(**other) == own).count() == 1
    };
    let fault = |label: Label| {
        let faces = if is_alone(label) { faces_of(text(label)) } else { Vec::new() };
        let named = label.face_name();
        (!faces.is_empty() && !faces.contains(&named)).then(|| {
            let shown: BTreeSet<String> = faces.iter().map(|face| format!("{face:?}")).collect();
            format!("{}: the table says {named:?}, the screens draw {shown:?}", label.key())
        })
    };
    let faults: Vec<String> = Label::ALL.iter().copied().filter_map(fault).collect();
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// The shipped screen sources: each path and its code.
fn screens() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = vec![root.join("screens.rs")];
    let mut folders = vec![root.join("screens")];
    while let Some(folder) = folders.pop() {
        for path in fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
            if path.is_dir() {
                folders.push(path);
            } else if path.file_name().is_some_and(|name| name != "tests.rs") {
                found.push(path);
            }
        }
    }
    let code = |path: &Path| {
        let text = fs::read_to_string(path).unwrap();
        text[..text.find(TESTS).unwrap_or(text.len())].to_string()
    };
    found.iter().map(|path| (path.display().to_string(), code(path))).collect()
}

#[test]
fn screens_draw_text_by_role() {
    let is_word = |character: char| character.is_alphanumeric() || character == '_';
    let names = |code: &str| -> Vec<String> {
        let words = code.split(|character: char| !is_word(character));
        words.filter(|word| FACES.contains(word)).map(String::from).collect()
    };
    let fault = |(path, code): (String, String)| {
        let named = names(&code);
        (!named.is_empty()).then(|| format!("{path}: {named:?}"))
    };
    let faults: Vec<String> = screens().into_iter().filter_map(fault).collect();
    assert!(faults.is_empty(), "faces named outside `Text`:\n{}", faults.join("\n"));
}
