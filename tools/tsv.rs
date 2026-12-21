//! Tables the build scripts read; the code they write.

use std::collections::HashSet;
use std::fmt::Write;
use std::fs;

/// One row after the header.
pub struct Row {
    /// The file and line, for errors.
    pub at: String,
    pub cells: Vec<String>,
}

/// The header and rows of `file`; rows are whole.
pub fn read(file: &str) -> (Vec<String>, Vec<Row>) {
    println!("cargo::rerun-if-changed={file}");
    parse(file, &fs::read_to_string(file).unwrap())
}

/// The header and rows of `text`, read from `file`.
pub fn parse(file: &str, text: &str) -> (Vec<String>, Vec<Row>) {
    let mut lines = text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty());
    let (_, first) = lines.next().unwrap_or_else(|| panic!("{file} is empty"));
    let columns: Vec<String> = first.split('\t').map(String::from).collect();
    let row = |(i, line): (usize, &str)| {
        let at = format!("{file} line {}", i + 1);
        let cells: Vec<String> = line.split('\t').map(String::from).collect();
        assert!(cells.len() == columns.len(), "{at}: {} cells, the header has {}", cells.len(), columns.len());
        Row { at, cells }
    };
    let rows = lines.map(row).collect();
    (columns, rows)
}

/// Lower-case words joined by underscores.
pub fn is_key(key: &str) -> bool {
    key.split('_').all(|w| {
        !w.is_empty() && w.chars().all(|character| character.is_ascii_lowercase() || character.is_ascii_digit())
    }) && !key.starts_with(|character: char| character.is_ascii_digit())
}

/// Each row's first cell is a key, each used once.
pub fn check_keys(rows: &[Row]) {
    let mut seen = HashSet::new();
    for Row { at, cells } in rows {
        let key = &cells[0];
        assert!(is_key(key), "{at}: key `{key}` is not lower-case words joined by underscores");
        assert!(seen.insert(key), "{at}: duplicate key `{key}`");
    }
}

/// `snake_case` as `CamelCase`.
pub fn camel(key: &str) -> String {
    key.split('_').map(|w| w[..1].to_uppercase() + &w[1..]).collect()
}

/// An enum of `variants`, with `ALL` in their order.
pub fn write_enum(code: &mut String, visibility: &str, name: &str, variants: &[String]) {
    write_enum_listing(code, visibility, name, variants, variants.len());
}

/// An enum of `variants`, its `ALL` the first `listed` of them.
pub fn write_enum_listing(code: &mut String, visibility: &str, name: &str, variants: &[String], listed: usize) {
    writeln!(code, "#[derive(Clone, Copy, PartialEq, Eq, Debug)]\n{visibility} enum {name} {{").unwrap();
    variants.iter().for_each(|variant| writeln!(code, "    {variant},").unwrap());
    writeln!(code, "}}\n\nimpl {name} {{\n    pub const ALL: [{name}; {listed}] = [").unwrap();
    variants[..listed].iter().for_each(|variant| writeln!(code, "        {name}::{variant},").unwrap());
    code.push_str("    ];\n}\n\n");
}

/// A static array of `items`, each written as Rust.
pub fn write_array(code: &mut String, name: &str, kind: &str, items: &[String]) {
    writeln!(code, "pub(crate) static {name}: [{kind}; {}] = [", items.len()).unwrap();
    items.iter().for_each(|item| writeln!(code, "    {item},").unwrap());
    code.push_str("];\n");
}
