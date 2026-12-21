//! The log: its lines, and where the view stands.

use super::{List, Tone};
use crate::lang::{Label, Language};

/// A log line: a translation, its values and a tone.
#[derive(Clone, PartialEq, Debug)]
pub struct LogLine {
    /// Such as `14:21:48`.
    pub time: String,
    pub label: Label,
    pub values: Vec<String>,
    /// The count that picks a counted text's form.
    pub count: Option<usize>,
    pub tone: Tone,
    /// True when the line stays on the console alone.
    pub is_console_only: bool,
}

impl LogLine {
    /// The text with its values, in `language`.
    pub fn text(&self, language: Language) -> String {
        let values: Vec<&str> = self.values.iter().map(String::as_str).collect();
        match self.count {
            Some(n) => language.counted_with(self.label, n, &values),
            None => language.fill(self.label, &values),
        }
    }
}

/// The log lines in view, oldest first.
#[derive(Clone, PartialEq, Debug)]
pub struct LogLines {
    pub lines: List<LogLine>,
    /// Pixels of the first line scrolled out of view.
    pub shift: i32,
}

/// Where the log view stands.
#[derive(Clone, PartialEq, Debug)]
pub struct LogPage {
    /// First line shown, lines shown, lines in all.
    pub first: usize,
    pub shown: usize,
    pub total: usize,
    /// Pixels of the first line scrolled out of view.
    pub shift: i32,
    /// The file last saved to, or a dash.
    pub saved: String,
}
