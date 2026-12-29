//! A log line's values, typed until the line is shown.

use std::time::Duration;

use lang::{Label, Locale};

use crate::failure::Fault;
use crate::json::Object;
use crate::state::{Figures, Job, Subject, human};
use crate::storage::Clashes;
use crate::time;

/// One value of a line, put in words when shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// A path, a name or a system's words, as is.
    Text(Box<str>),
    /// Bytes.
    Size(u64),
    /// How many, grouped by thousands.
    Count(u64),
    /// A figure written as digits only, such as a port.
    Number(u64),
    Duration(Duration),
    Figures(Figures),
    /// Taken names a copy or move met.
    Clashes(Clashes),
    Cause(Fault),
    Job(Job),
    Subject(Subject),
    /// A text of the table.
    Word(Label),
    Paths(Box<[Box<str>]>),
}

impl Value {
    #[optimize(size)]
    pub fn paths(paths: &[String]) -> Value {
        Value::Paths(paths.iter().map(|path| path.as_str().into()).collect())
    }

    /// What was said, or the words for silence.
    #[optimize(size)]
    pub fn said(said: Option<&str>) -> Value {
        said.map_or(Value::Word(Label::SaidNothing), |said| Value::Text(said.into()))
    }

    /// The value in `language`'s words.
    #[optimize(size)]
    pub fn text(&self, locale: Locale) -> String {
        let language = locale.language;
        match self {
            Value::Text(text) => text.to_string(),
            Value::Size(bytes) => human(*bytes, locale),
            Value::Count(n) => locale.marks.count(*n),
            Value::Number(n) => n.to_string(),
            Value::Duration(took) => time::seconds(*took, locale.marks),
            Value::Figures(figures) => figures.text(locale),
            Value::Clashes(clashes) => clashes.text(locale),
            Value::Cause(fault) => fault.record(language),
            Value::Job(job) => job.title(locale),
            Value::Subject(subject) => subject.text(locale),
            Value::Word(label) => language.text(*label).to_string(),
            Value::Paths(paths) => language.join(Label::ListPair, paths),
        }
    }

    /// The bytes it holds besides itself.
    #[optimize(size)]
    pub fn heap_bytes(&self) -> usize {
        match self {
            Value::Text(text) => text.len(),
            Value::Paths(paths) => paths.iter().map(|path| size_of_val(path) + path.len()).sum(),
            Value::Cause(fault) => fault.detail.as_ref().map_or(0, String::capacity),
            Value::Job(Job { subject, .. }) | Value::Subject(subject) => subject_bytes(subject),
            Value::Size(_)
            | Value::Count(_)
            | Value::Number(_)
            | Value::Duration(_)
            | Value::Figures(_)
            | Value::Clashes(_)
            | Value::Word(_) => 0,
        }
    }

    /// `obj` with the value as field `key`: numbers stay numbers.
    #[optimize(size)]
    pub fn json(&self, obj: Object, key: &str, locale: Locale) -> Object {
        match self {
            Value::Size(n) | Value::Count(n) | Value::Number(n) => obj.number(key, *n),
            Value::Duration(took) => obj.number(key, took.as_millis() as u64),
            Value::Figures(figures) => obj.object(key, figures.json()),
            Value::Clashes(clashes) => obj.object(key, clashes.json()),
            Value::Cause(fault) => obj.object(key, fault.json(Object::new(), locale.language)),
            Value::Paths(paths) => obj.strings(key, paths),
            Value::Text(_) | Value::Job(_) | Value::Subject(_) | Value::Word(_) => obj.string(key, &self.text(locale)),
        }
    }
}

/// The bytes a subject's words hold.
fn subject_bytes(subject: &Subject) -> usize {
    match subject {
        Subject::Path(text) | Subject::Name(text) | Subject::Title(text) | Subject::InFolder { folder: text, .. } => {
            text.capacity()
        }
        Subject::Items(_)
        | Subject::PendingTitles
        | Subject::UnusedTickets
        | Subject::UnusedMods
        | Subject::SpeedTest
        | Subject::Check(_)
        | Subject::UndoSpace
        | Subject::None => 0,
    }
}
