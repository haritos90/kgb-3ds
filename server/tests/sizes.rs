//! Sizes reach a person with their unit, never bare.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

#[expect(dead_code, reason = "the rule tests use the rest")]
mod source;
#[path = "../../tools/tsv.rs"]
#[expect(dead_code, clippy::panic, clippy::print_stdout, reason = "build table helper")]
mod tsv;

use std::fs;

use source::{Source, arguments, calls, sources};

const MESSAGES: &str = "messages.tsv";
const TRANSLATIONS: &str = "../lang/translations.tsv";
/// Joins a value's name and kind in the messages table.
const KIND_MARK: char = ':';
/// The kind of value the size formatter writes.
const SIZE_KIND: &str = "size";
/// Words that name a unit after a figure.
const UNIT_WORDS: [&str; 9] = ["byte", "bytes", "kb", "mb", "gb", "tb", "kib", "mib", "gib"];
/// The formatters a size passes through.
const FORMATTERS: [&str; 2] = ["detail_size(", "human("];
/// Calls that pass a failure's detail along.
const DETAIL_CALLS: [&str; 2] = ["io_with(", "detail: Some("];
/// Starts a log line's maker.
const NOTE_CALL: &str = "Note::";
/// Marks an argument built as text.
const TEXT_MAKERS: [&str; 3] = [".to_string()", "format!(", ".to_owned()"];

/// Whether an identifier names a size.
fn is_size_word(word: &str) -> bool {
    word == "size" || word == "bytes" || word.ends_with("_size") || word.ends_with("_bytes")
}

/// Whether `expression` writes a size by hand, outside the formatters.
fn has_bare_size(expression: &str) -> bool {
    if FORMATTERS.iter().any(|formatter| expression.contains(formatter)) {
        return false;
    }
    expression.split(|letter: char| !(letter.is_ascii_alphanumeric() || letter == '_')).any(is_size_word)
}

/// A call's arguments, split at commas outside brackets.
fn split_arguments(arguments: &str) -> Vec<&str> {
    let (mut depth, mut is_quoted, mut start, mut before) = (0usize, false, 0, ' ');
    let mut found = Vec::new();
    for (at, letter) in arguments.char_indices() {
        match letter {
            '"' if before != '\\' => is_quoted = !is_quoted,
            '(' | '[' | '{' if !is_quoted => depth += 1,
            ')' | ']' | '}' if !is_quoted => depth = depth.saturating_sub(1),
            ',' if !is_quoted && depth == 0 => {
                found.push(arguments[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
        before = letter;
    }
    found.push(arguments[start..].trim());
    found
}

/// Whether the text starts with a unit word.
fn starts_with_unit(after: &str) -> bool {
    let word: String = after.trim_start().chars().take_while(char::is_ascii_alphabetic).collect();
    UNIT_WORDS.contains(&word.to_ascii_lowercase().as_str())
}

/// A message's values as name and kind.
fn values(cell: &str) -> Vec<(&str, &str)> {
    cell.split(' ')
        .filter(|word| !word.is_empty())
        .map(|word| word.split_once(KIND_MARK).unwrap_or((word, word)))
        .collect()
}

/// A message's key, values and texts.
struct Message {
    key: String,
    values: Vec<(String, String)>,
    texts: Vec<String>,
}

#[expect(clippy::panic, reason = "test helper fails the test")]
fn messages() -> Vec<Message> {
    let (_, texts) = tsv::parse(TRANSLATIONS, &fs::read_to_string(TRANSLATIONS).unwrap());
    let (_, rows) = tsv::parse(MESSAGES, &fs::read_to_string(MESSAGES).unwrap());
    let english = |key: &str| texts.iter().find(|row| row.cells[0] == key).map(|row| row.cells[4].clone());
    rows.into_iter()
        .map(|row| {
            let words = english(&row.cells[2]).unwrap_or_else(|| panic!("{}: no text `{}`", row.at, row.cells[2]));
            let given = values(&row.cells[3]).into_iter().map(|(name, kind)| (name.to_string(), kind.to_string()));
            Message {
                key: row.cells[0].clone(),
                values: given.collect(),
                texts: words.split('|').map(String::from).collect(),
            }
        })
        .collect()
}

/// What is wrong with a message's values and texts.
fn faults(key: &str, values: &[(String, String)], texts: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    for (name, kind) in values {
        let is_size = kind == SIZE_KIND;
        if !is_size && is_size_word(name) {
            found.push(format!("{key}: `{name}` is a {kind}, a size goes through the size formatter"));
        }
        let gap = format!("{{{name}}}");
        let by_hand = texts.iter().any(|text| text.split(&gap).skip(1).any(starts_with_unit));
        if !is_size && by_hand {
            found.push(format!("{key}: a {kind} `{name}` is followed by a unit, so it is a size written by hand"));
        }
    }
    found
}

#[test]
fn log_texts_take_their_sizes_as_sizes() {
    let faults: Vec<String> =
        messages().iter().flat_map(|message| faults(&message.key, &message.values, &message.texts)).collect();
    assert!(faults.is_empty(), "sizes in log lines without the size formatter: {faults:#?}");
}

#[test]
fn the_message_rule_sees_a_size_written_by_hand() {
    let value = |name: &str, kind: &str| vec![(name.to_string(), kind.to_string())];
    let texts = |text: &str| vec![text.to_string()];
    let cut = faults("cut", &value("need", "number"), &texts("has {have} of {need} bytes"));
    assert_eq!(cut.len(), 1, "{cut:?}");
    assert_eq!(faults("cut", &value("need", "size"), &texts("has {have} of {need}")), Vec::<String>::new());
    assert_eq!(faults("stored", &value("size", "count"), &texts("kept {size}")).len(), 1);
    assert!(faults("moved", &value("moved", "count"), &texts("{moved} of {total} moved")).is_empty());
    assert_eq!(faults("big", &value("n", "count"), &texts("{n} MB used")).len(), 1);
}

/// Shipped code that writes a size by hand.
fn by_hand(source: &Source) -> Vec<String> {
    let text = source.shipped();
    let details = DETAIL_CALLS.iter().flat_map(|call| calls(text, call)).filter(|arguments| has_bare_size(arguments));
    let notes = text.match_indices(NOTE_CALL).filter_map(|(at, _)| {
        let rest = &text[at + NOTE_CALL.len()..];
        let open =
            rest.find('(').filter(|open| rest[..*open].chars().all(|letter| letter.is_alphanumeric() || letter == '_'));
        open.map(|open| arguments(&rest[open + 1..]))
    });
    let is_text = |argument: &&str| TEXT_MAKERS.iter().any(|maker| argument.contains(maker));
    let made = notes.flat_map(split_arguments).filter(is_text).filter(|argument| has_bare_size(argument));
    details.chain(made).map(|found| format!("{}: {found}", source.path)).collect()
}

#[test]
fn no_detail_or_log_line_writes_a_size_by_hand() {
    let faults: Vec<String> = sources().iter().filter(|source| !source.is_test()).flat_map(by_hand).collect();
    assert!(faults.is_empty(), "sizes written without `detail_size` or `human`: {faults:#?}");
}

#[test]
fn the_code_rule_sees_a_size_written_by_hand() {
    assert!(has_bare_size(r#"format!("{} {}", over.planned.part.name(), over.file.size())"#));
    assert!(has_bare_size("folders_size.to_string()"));
    assert!(!has_bare_size(r#"format!("{} {}", part.name(), detail_size(file.size()))"#));
    assert!(!has_bare_size("format!(\"{at:#x}\")"));
    assert!(!has_bare_size("resized.to_string()"));
    assert_eq!(
        split_arguments(r#"path, format!("{a}, {b}", x, y), size"#),
        ["path", r#"format!("{a}, {b}", x, y)"#, "size"]
    );
    assert!(starts_with_unit(" bytes, then"));
    assert!(!starts_with_unit(" of the total"));
}
