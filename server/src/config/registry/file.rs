//! The settings file's lines, one per saved setting.

use std::fmt;

use super::{ENTRIES, Settings};
use crate::config::Pin;

/// A hand-set PIN's former key; it opens nothing now.
const SET_PIN: &str = "pin_code";

/// A `key=word` line of the settings file.
pub struct Line<'a> {
    pub key: &'a str,
    pub word: &'a str,
}

impl Line<'_> {
    /// None for a comment or a line without `=`.
    pub fn parse(line: &str) -> Option<Line<'_>> {
        let line = line.trim();
        let (key, word) = line.split_once('=').filter(|_| !line.starts_with('#'))?;
        Some(Line { key: key.trim(), word: word.trim() })
    }
}

/// Settings read from `text` over `defaults`; bad words skipped.
pub fn read(text: &str, defaults: Settings) -> Settings {
    let lines: Vec<Line> = text.lines().filter_map(Line::parse).collect();
    ENTRIES.iter().fold(defaults, |mut settings, entry| {
        let words = lines.iter().filter(|line| line.key == entry.key);
        words.filter_map(|line| entry.field.read(line.word)).for_each(|value| entry.set(&mut settings, value));
        settings
    })
}

/// The PIN set by hand that `text` holds, if any.
pub fn set_pin(text: &str) -> Option<Pin> {
    text.lines().filter_map(Line::parse).filter(|line| line.key == SET_PIN).find_map(|line| Pin::parse(line.word))
}

/// The settings file: one line per setting it holds.
pub fn write(settings: &Settings, defaults: &Settings) -> String {
    let saved = || ENTRIES.iter().filter(|entry| entry.is_saved(settings, defaults));
    fmt::from_fn(|formatter| {
        saved().try_for_each(|entry| writeln!(formatter, "{}={}", entry.key, entry.word(settings)))
    })
    .to_string()
}
