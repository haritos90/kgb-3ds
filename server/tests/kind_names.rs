//! The page lists every kind the console labels.

#![expect(clippy::expect_used, reason = "a failure here fails the test")]

use std::collections::BTreeSet;
use std::fs;

const CONSOLE: &str = "../ui/src/screens/job_parts.rs";
const PAGE: &str = "web/index/base.js";
/// Where the console's labels start.
const LABELS_FROM: &str = "fn kind_label";
/// Where the page's names start and end.
const NAMES_FROM: &str = "const kindNames = {";
const NAMES_TO: &str = "};";
const LABEL_MARK: &str = "Label::";
const TEXT_MARK: &str = "T.";

/// A table key from its enum name: `KindUpload` is `kind_upload`.
fn key_of(name: &str) -> String {
    let mut key = String::new();
    let mut before = ' ';
    for letter in name.chars() {
        if letter.is_uppercase() && (before.is_lowercase() || before.is_ascii_digit()) {
            key.push('_');
        }
        key.extend(letter.to_lowercase());
        before = letter;
    }
    key
}

/// The names that follow each `mark`.
fn names<'a>(text: &'a str, mark: &str) -> impl Iterator<Item = &'a str> {
    let ends = |letter: char| !(letter.is_alphanumeric() || letter == '_');
    text.split(mark).skip(1).map(move |rest| rest.split(ends).next().unwrap_or_default())
}

fn console_keys() -> BTreeSet<String> {
    let source = fs::read_to_string(CONSOLE).expect(CONSOLE);
    let from = source.find(LABELS_FROM).expect("the console's kind labels");
    let body = source[from..].split("\n}\n").next().expect("their end");
    names(body, LABEL_MARK).map(key_of).collect()
}

fn page_keys() -> BTreeSet<String> {
    let source = fs::read_to_string(PAGE).expect(PAGE);
    let from = source.find(NAMES_FROM).expect("the page's kind names");
    let body = source[from..].split(NAMES_TO).next().expect("their end");
    names(body, TEXT_MARK).map(String::from).collect()
}

#[test]
fn the_page_names_every_kind_the_console_labels_and_no_other() {
    let (console, page) = (console_keys(), page_keys());
    assert!(console.len() >= 12, "{console:?}");
    let missing: Vec<_> = console.difference(&page).collect();
    let extra: Vec<_> = page.difference(&console).collect();
    assert!(missing.is_empty(), "the page lacks {missing:?}");
    assert!(extra.is_empty(), "the console has no label for {extra:?}");
}

#[test]
fn a_key_reads_from_its_enum_name() {
    assert_eq!(key_of("KindUpload"), "kind_upload");
    assert_eq!(key_of("ControlNewFolder"), "control_new_folder");
    assert_eq!(key_of("ActionDelete"), "action_delete");
}
