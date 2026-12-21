//! Writes the labels as code.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a failure here stops the build")]

#[path = "../tools/tsv.rs"]
mod tsv;

#[path = "../tools/keyboard.rs"]
#[expect(dead_code, reason = "the screens' build uses the rest")]
mod keyboard;

#[expect(dead_code, reason = "the tests read crafted tables")]
mod table;

mod pseudo;

#[path = "../ui/themes.rs"]
#[expect(dead_code, reason = "the labels need only the themes' keys")]
mod themes;

use std::path::{Path, PathBuf};
use std::{env, fs};

const TRANSLATIONS: &str = "translations.tsv";
const THEMES: &str = "../ui/themes.tsv";
const KEYBOARDS: &str = "keyboards";
/// A theme is named by this prefix and its key.
const THEME_LABEL: &str = "value_";
/// A second language column that only the tests read.
const PROOF: &str = "tests/second_language.tsv";
/// Set when the tests ask for the pseudo-language.
const PSEUDO_FEATURE: &str = "CARGO_FEATURE_PSEUDO";

/// `file` read, or the build stopped with every fault.
fn checked(file: &str) -> table::Table {
    let table = table::read(file);
    let problems = table.problems();
    assert!(problems.is_empty(), "{file}:\n{}", problems.join("\n"));
    table
}

/// `Theme` by the table's keys, with their keys and labels.
fn themes(labels: &table::Table) -> String {
    let keys = themes::read(THEMES).keys;
    let label = |key: &String| {
        let row = format!("{THEME_LABEL}{key}");
        assert!(labels.rows.iter().any(|label| label.key == row), "{THEMES}: `{key}` has no `{row}` row");
        format!("Label::{}", tsv::camel(&row))
    };
    let mut code = String::new();
    tsv::write_enum(&mut code, "pub", "Theme", &keys.iter().map(|key| tsv::camel(key)).collect::<Vec<_>>());
    tsv::write_array(&mut code, "THEME_KEYS", "&str", &keys.iter().map(|key| format!("{key:?}")).collect::<Vec<_>>());
    tsv::write_array(&mut code, "THEME_LABELS", "Label", &keys.iter().map(label).collect::<Vec<_>>());
    code
}

/// `KeyboardId` by the files' codes, with their codes and names.
fn keyboards() -> String {
    println!("cargo::rerun-if-changed={KEYBOARDS}");
    let keyboards = keyboard::read_all(Path::new(KEYBOARDS)).unwrap_or_else(|why| panic!("{why}"));
    keyboards.iter().for_each(|each| println!("cargo::rerun-if-changed={KEYBOARDS}/{}", each.file()));
    let quoted = |text: &String| format!("{text:?}");
    let mut code = String::new();
    let variants: Vec<String> = keyboards.iter().map(|each| tsv::camel(&each.code)).collect();
    tsv::write_enum(&mut code, "pub", "KeyboardId", &variants);
    let codes: Vec<String> = keyboards.iter().map(|each| quoted(&each.code)).collect();
    tsv::write_array(&mut code, "KEYBOARD_CODES", "&str", &codes);
    let names: Vec<String> = keyboards.iter().map(|each| quoted(&each.name)).collect();
    tsv::write_array(&mut code, "KEYBOARD_NAMES", "&str", &names);
    code
}

fn main() {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(out.join("shared.rs"), table::shared()).unwrap();
    let labels = checked(TRANSLATIONS);
    fs::write(out.join("themes.rs"), themes(&labels)).unwrap();
    fs::write(out.join("keyboards.rs"), keyboards()).unwrap();
    let labels = if env::var_os(PSEUDO_FEATURE).is_some() { pseudo::added(labels) } else { labels };
    fs::write(out.join("labels.rs"), labels.code()).unwrap();
    fs::write(out.join("proof.rs"), checked(PROOF).code()).unwrap();
}
