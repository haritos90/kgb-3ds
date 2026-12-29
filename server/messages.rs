//! `messages.tsv` as code: the messages and a constructor for each.

#![expect(clippy::panic, reason = "invalid messages table stops the build or test")]

use std::collections::BTreeSet;
use std::fmt::Write;

use crate::{table, tsv};

const MESSAGES: &str = "messages.tsv";
const TRANSLATIONS: &str = "../lang/translations.tsv";
const COLUMNS: [&str; 5] = ["key", "type", "text", "values", "level"];
const TYPES: [&str; 4] = ["info", "success", "warning", "error"];
/// How much a line matters, most first.
const LEVELS: [&str; 3] = ["key", "normal", "verbose"];
/// Joins a value's name and kind, as in `target:path`.
const KIND_MARK: char = ':';
/// Kinds of value: name, parameter type, the value it makes.
const KINDS: [(&str, &str, &str); 16] = [
    ("path", "&str", "Value::Text({}.into())"),
    ("name", "&str", "Value::Text({}.into())"),
    ("text", "&str", "Value::Text({}.into())"),
    ("said", "Option<&str>", "Value::said({})"),
    ("size", "u64", "Value::Size({})"),
    ("count", "u64", "Value::Count({})"),
    ("number", "u64", "Value::Number({})"),
    (PLURAL, "u64", "Value::Count({})"),
    ("duration", "std::time::Duration", "Value::Duration({})"),
    ("figures", "crate::state::Figures", "Value::Figures({})"),
    ("clashes", "crate::storage::Clashes", "Value::Clashes({})"),
    ("cause", "impl Into<crate::failure::Fault>", "Value::Cause({}.into())"),
    ("job", "&crate::state::Job", "Value::Job({}.clone())"),
    ("subject", "crate::state::Subject", "Value::Subject({})"),
    ("word", "Label", "Value::Word({})"),
    ("paths", "&[String]", "Value::paths({})"),
];
/// The verbs a log text starts with.
const VERBS: [&str; 61] = [
    "ANSWER",
    "AUTH",
    "BACKUP",
    "CHANGE",
    "CHECK",
    "Check",
    "CLEAR",
    "CLOSE",
    "CONVERT",
    "COPY",
    "CREATE",
    "DATE",
    "DELETE",
    "EXPORT",
    "EXTRACT",
    "GET",
    "HASH",
    "HTTPS",
    "INSTALL",
    "KEEP",
    "LAUNCH",
    "LEFT",
    "LIST",
    "LISTEN",
    "MAKE",
    "MKCOL",
    "MKDIR",
    "MOVE",
    "NAME",
    "OPEN",
    "PANIC",
    "PAUSED",
    "PLACE",
    "PLAY",
    "POWER",
    "PUT",
    "QUEUE",
    "READ",
    "REBOOT",
    "REMOVE",
    "RENAME",
    "REPLACE",
    "RESTART",
    "RESTORE",
    "SAVE",
    "SET",
    "SHOW",
    "SIZE",
    "SLEEP",
    "START",
    "STAT",
    "STOP",
    "SYNC",
    "TEST",
    "TURN",
    "UNDO",
    "UNINSTALL",
    "UPDATE",
    "USE",
    "VIEW",
    "WIFI",
];
/// Starts a line stating what is on, not an action.
const STATEMENT: &str = "Info: ";
/// Ends a line saying a setting was switched.
const SWITCHED: [&str; 2] = [" enabled", " disabled"];
/// Ends a line saying a device came or went.
const PRESENCE: [&str; 2] = [" connected", " disconnected"];
/// Starts a line saying a device came or went.
const DEVICE: &str = "Device ";
/// Words the type column says instead.
const OUTCOMES: [&str; 3] = ["ok", "failed", "ERROR"];
/// Parts what was done from why it ended so.
const CAUSE_MARK: &str = ": ";
/// A count that picks the form of a counted text.
const PLURAL: &str = "plural";
/// Methods of `Note` a constructor must not shadow.
const NOTE_METHODS: [&str; 13] = [
    "of",
    "plain",
    "of_text",
    "of_cause",
    "of_text_cause",
    "of_texts",
    "of_count",
    "of_text_size",
    "kind",
    "values",
    "text",
    "json",
    "message",
];

/// One value a message takes.
struct Gap {
    name: String,
    /// Its place in `KINDS`.
    kind: usize,
}

/// One row of `messages.tsv`, checked against its text.
struct Message {
    key: String,
    kind: String,
    /// The translation key of its text.
    text: String,
    /// The default language's text.
    english: String,
    /// In the order the table declares them.
    gaps: Vec<Gap>,
    /// Gap names in the text's order, which the values keep.
    order: Vec<String>,
    /// The place in `order` of the count picking the form.
    plural_at: Option<usize>,
    /// Its place in `LEVELS`.
    level: usize,
}

fn kind_of(at: &str, kind: &str) -> usize {
    KINDS.iter().position(|(name, ..)| *name == kind).unwrap_or_else(|| panic!("{at}: unknown value kind `{kind}`"))
}

/// The values cell: `name` or `name:kind`, a space between.
fn gaps(at: &str, cell: &str) -> Vec<Gap> {
    let gap = |word: &str| {
        let (name, kind) = word.split_once(KIND_MARK).unwrap_or((word, word));
        assert!(tsv::is_key(name), "{at}: value `{name}` is not a key");
        Gap { name: name.into(), kind: kind_of(at, kind) }
    };
    let gaps: Vec<Gap> = cell.split(' ').filter(|word| !word.is_empty()).map(gap).collect();
    let names: BTreeSet<&str> = gaps.iter().map(|gap| gap.name.as_str()).collect();
    assert!(names.len() == gaps.len(), "{at}: a value is named twice");
    gaps
}

impl Message {
    fn of(row: tsv::Row, texts: &table::Table) -> Message {
        let tsv::Row { at, cells } = row;
        let [key, kind, text, values, level] = <[String; COLUMNS.len()]>::try_from(cells).unwrap();
        assert!(TYPES.contains(&kind.as_str()), "{at}: unknown type `{kind}`");
        let level = LEVELS.iter().position(|known| *known == level);
        let level = level.unwrap_or_else(|| panic!("{at}: `{key}` has no level; give it one of {LEVELS:?}"));
        let is_trouble = [TYPES[2], TYPES[3]].contains(&kind.as_str());
        assert!(level == 0 || !is_trouble, "{at}: `{key}` is a {kind}, so its level is `{}`", LEVELS[0]);
        assert!(!NOTE_METHODS.contains(&key.as_str()), "{at}: `{key}` is a method of `Note`");
        let found = texts.rows.iter().find(|row| row.key == text);
        let row = found.unwrap_or_else(|| panic!("{at}: `{text}` is not in {TRANSLATIONS}"));
        let english = row.texts[0].clone();
        let order: Vec<String> = row.names().into_iter().map(String::from).collect();
        let named = table::forms(&english)
            .all(|form| table::places(form, &row.names()).map(|places| places.len()) == Some(order.len()));
        assert!(named, "{at}: every gap of `{english}` has a name");
        let gaps = gaps(&at, &values);
        let declared: BTreeSet<&str> = gaps.iter().map(|gap| gap.name.as_str()).collect();
        let used: BTreeSet<&str> = order.iter().map(String::as_str).collect();
        assert!(declared == used, "{at}: `{key}` takes {declared:?}, its text `{english}` names {used:?}");
        let is_plural = |gap: &&Gap| KINDS[gap.kind].0 == PLURAL;
        let plurals: Vec<&str> = gaps.iter().filter(is_plural).map(|gap| gap.name.as_str()).collect();
        let is_counted = english.contains(table::FORM_MARK);
        assert!(
            plurals.len() == usize::from(is_counted),
            "{at}: `{key}` has {} forms and {} `{PLURAL}` values; a counted text takes one",
            table::forms(&english).count(),
            plurals.len()
        );
        let plural_at = plurals.first().and_then(|name| order.iter().position(|gap| gap == name));
        let message = Message { key, kind, text, english, gaps, order, plural_at, level };
        table::forms(&message.english).for_each(|form| message.check_grammar(&at, form));
        message
    }

    /// Stops the build unless `english` reads `VERB object detail: cause`.
    fn check_grammar(&self, at: &str, english: &str) {
        let key = &self.key;
        let is_presence = english.starts_with(DEVICE) && PRESENCE.iter().any(|end| english.ends_with(end));
        if english.starts_with(STATEMENT) || SWITCHED.iter().any(|end| english.ends_with(end)) || is_presence {
            let stating = [TYPES[0], TYPES[2]];
            assert!(
                stating.contains(&self.kind.as_str()),
                "{at}: `{key}` states what is on, so it is one of {stating:?}"
            );
            return;
        }
        let verb = english.split(' ').next().unwrap_or_default();
        assert!(VERBS.contains(&verb), "{at}: `{key}` starts with `{verb}`, not a verb of `VERBS`");
        let bare = table::without_gaps(english);
        let outcome = bare.split(|character: char| !character.is_alphanumeric()).find(|word| OUTCOMES.contains(word));
        assert!(outcome.is_none(), "{at}: `{key}` says `{}`; the type says how it ended", outcome.unwrap_or_default());
        assert!(english.matches(CAUSE_MARK).count() <= 1, "{at}: `{key}` names a cause twice");
        let cause_at = english.find(CAUSE_MARK);
        assert!(cause_at.is_some() || self.kind != "error", "{at}: `{key}` is an error without a cause");
        let is_cause = |gap: &&Gap| KINDS[gap.kind].0 == "cause";
        let before = |gap: &Gap| english.find(&format!("{{{}}}", gap.name)) < cause_at.map(|at| at + 1);
        let early = self.gaps.iter().filter(is_cause).find(|gap| before(gap));
        assert!(early.is_none(), "{at}: `{key}` names its cause before `{CAUSE_MARK}`");
    }

    /// `impl Note` method that makes this message's note.
    fn constructor(&self) -> String {
        let parameter = |gap: &Gap| format!("{}: {}", gap.name, KINDS[gap.kind].1);
        let parameters: Vec<String> = self.gaps.iter().map(parameter).collect();
        let (key, variant) = (&self.key, tsv::camel(&self.key));
        let body = self.body(&variant);
        format!(
            "    /// `{}`\n    #[optimize(size)]\n    pub fn {key}({}) -> Note {{\n        {body}\n    }}\n",
            self.english,
            parameters.join(", "),
        )
    }

    /// Body expression building `Message::{variant}` in text order.
    fn body(&self, variant: &str) -> String {
        let ordered: Vec<(&str, &str)> = self
            .order
            .iter()
            .map(|name| {
                let gap = self.gaps.iter().find(|gap| gap.name == *name).unwrap();
                let shape = match KINDS[gap.kind].0 {
                    "path" | "name" | "text" => "text",
                    "count" | PLURAL => "count",
                    other => other,
                };
                (shape, name.as_str())
            })
            .collect();
        match ordered.as_slice() {
            [] => format!("Note::plain(Message::{variant})"),
            [("text", text)] => format!("Note::of_text(Message::{variant}, {text})"),
            [("cause", cause)] => format!("Note::of_cause(Message::{variant}, {cause}.into())"),
            [("text", text), ("cause", cause)] => {
                format!("Note::of_text_cause(Message::{variant}, {text}, {cause}.into())")
            }
            [("text", first), ("text", second)] => format!("Note::of_texts(Message::{variant}, {first}, {second})"),
            [("count", count)] => format!("Note::of_count(Message::{variant}, {count})"),
            [("text", text), ("size", size)] => format!("Note::of_text_size(Message::{variant}, {text}, {size})"),
            _ => {
                let value = |name: &String| {
                    let gap = self.gaps.iter().find(|gap| gap.name == *name).unwrap();
                    KINDS[gap.kind].2.replace("{}", name)
                };
                let values: Vec<String> = self.order.iter().map(value).collect();
                format!("Note::of(Message::{variant}, Box::new([{}]))", values.join(", "))
            }
        }
    }
}

/// Writes the messages to `out`; a wrong row stops it.
pub fn write(out: &std::path::Path) {
    let texts = table::read(TRANSLATIONS);
    let (columns, rows) = tsv::read(MESSAGES);
    assert!(columns == COLUMNS, "{MESSAGES}: the header is {COLUMNS:?}");
    tsv::check_keys(&rows);
    let messages: Vec<Message> = rows.into_iter().map(|row| Message::of(row, &texts)).collect();
    let cells = |cell: &dyn Fn(&Message) -> String| messages.iter().map(cell).collect::<Vec<_>>();
    let mut code = String::new();
    tsv::write_enum(&mut code, "pub", "Message", &cells(&|message| tsv::camel(&message.key)));
    tsv::write_array(&mut code, "KEYS", "&str", &cells(&|message| format!("{:?}", message.key)));
    tsv::write_array(&mut code, "KINDS", "Kind", &cells(&|message| format!("Kind::{}", tsv::camel(&message.kind))));
    tsv::write_array(&mut code, "LABELS", "Label", &cells(&|message| format!("Label::{}", tsv::camel(&message.text))));
    tsv::write_array(&mut code, "NAMES", "&[&str]", &cells(&|message| format!("&{:?}", message.order)));
    tsv::write_array(
        &mut code,
        "LEVELS",
        "Level",
        &cells(&|message| format!("Level::{}", tsv::camel(LEVELS[message.level]))),
    );
    tsv::write_array(&mut code, "PLURAL_AT", "Option<usize>", &cells(&|message| format!("{:?}", message.plural_at)));
    code.push_str("impl Note {\n");
    messages.iter().for_each(|message| writeln!(code, "{}", message.constructor()).unwrap());
    code.push_str("}\n");
    std::fs::write(out, code).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real row of `kind` whose last cell is `level`.
    fn row(kind: &str, level: &str) -> tsv::Row {
        parsed(&format!("device_connected\t{kind}\tlog_device_connected\tdevice:name\t{level}"))
    }

    fn parsed(line: &str) -> tsv::Row {
        let (_, mut rows) = tsv::parse("test", &format!("{}\n{line}\n", COLUMNS.join("\t")));
        rows.remove(0)
    }

    #[test]
    fn a_counted_text_keeps_the_place_of_its_plural() {
        let counted = parsed(
            "title_uninstall_cancelled\twarning\tlog_title_uninstall_cancelled\ttitle:name removed:count parts:plural\tkey",
        );
        assert_eq!(Message::of(counted, &table::read(TRANSLATIONS)).plural_at, Some(2));
    }

    #[test]
    #[should_panic(expected = "a counted text takes one")]
    fn a_counted_text_without_its_plural_is_refused() {
        Message::of(
            parsed("homebrew_updated\tsuccess\tlog_homebrew_updated\tapps:count\tkey"),
            &table::read(TRANSLATIONS),
        );
    }

    #[test]
    fn a_row_keeps_its_level() {
        let texts = table::read(TRANSLATIONS);
        for (at, level) in LEVELS.iter().enumerate() {
            assert_eq!(Message::of(row("info", level), &texts).level, at);
        }
    }

    #[test]
    #[should_panic(expected = "`device_connected` has no level")]
    fn a_row_without_a_level_is_refused() {
        Message::of(row("info", ""), &table::read(TRANSLATIONS));
    }

    #[test]
    #[should_panic(expected = "`device_connected` has no level")]
    fn an_unknown_level_is_refused() {
        Message::of(row("success", "home"), &table::read(TRANSLATIONS));
    }

    #[test]
    fn a_device_line_is_a_statement() {
        let texts = table::read(TRANSLATIONS);
        for kind in ["info", "warning"] {
            let level = if kind == "info" { "normal" } else { "key" };
            assert!(Message::of(row(kind, level), &texts).english.ends_with(PRESENCE[0]));
        }
    }

    #[test]
    #[should_panic(expected = "states what is on")]
    fn a_device_line_is_never_a_success() {
        Message::of(row("success", "normal"), &table::read(TRANSLATIONS));
    }

    #[test]
    #[should_panic(expected = "is a warning, so its level is `key`")]
    fn a_warning_is_always_key() {
        Message::of(row("warning", "normal"), &table::read(TRANSLATIONS));
    }

    #[test]
    fn constructors_delegate_common_shapes_in_text_order() {
        let texts = table::read(TRANSLATIONS);
        let one_text = Message::of(row("info", "normal"), &texts).constructor();
        assert!(one_text.contains("Note::of_text(Message::DeviceConnected, device)"), "{one_text}");
        let text_cause =
            Message::of(parsed("list_failed\terror\tlog_list_failed\tpath cause\tkey"), &texts).constructor();
        assert!(text_cause.contains("Note::of_text_cause(Message::ListFailed, path, cause.into())"), "{text_cause}");
        let plain = Message::of(parsed("autostart_off\tinfo\tlog_autostart_off\t\tnormal"), &texts).constructor();
        assert!(plain.contains("Note::plain(Message::AutostartOff)"), "{plain}");
        let reordered =
            Message::of(parsed("screenshot_saved\tsuccess\tlog_screenshot_saved\ttook:duration paths\tnormal"), &texts)
                .constructor();
        assert!(reordered.contains("Box::new([Value::paths(paths), Value::Duration(took)])"), "{reordered}");
    }
}
