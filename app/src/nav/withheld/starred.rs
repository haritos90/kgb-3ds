//! Secrets starred in a picture, where no cover knows them.

use server::config::registry::{ENTRIES, Kind, Line};
use ui::model::{Bottom, Keyboard, ReaderRow, ReaderView, Top};

use super::shows_secret;

/// What an open text may give away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reads {
    Nothing,
    /// A PIN anywhere: its digits are starred.
    Pins,
    /// The settings file: its secrets are starred.
    Settings,
    /// A link being typed: all of it is starred.
    Link,
}

fn star_digits(text: &mut String) {
    *text = text.replace(|character: char| character.is_ascii_digit(), "*");
}

fn star_word(text: &mut String) {
    *text = text.replace(char::is_alphanumeric, "*");
}

/// Stars the typed line; the caret stays, no key shows.
fn star_line(board: &mut Keyboard) {
    if let Some(line) = &mut board.line {
        let (before, after) = line.text.split_at(line.caret);
        let (caret, after) = (before.chars().count(), after.chars().count());
        (line.text, line.caret) = ("*".repeat(caret + after), caret);
        (board.pressed, board.held) = (None, None);
    }
}

/// Whether a row starts a setting without a secret.
fn is_open(row: &str) -> bool {
    let known = Line::parse(row).and_then(|line| ENTRIES.iter().find(|entry| entry.key == line.key));
    known.is_some_and(|entry| !matches!(entry.kind(), Kind::Pin | Kind::Password))
}

/// Stars a setting's word; keyless rows continue one.
fn star_setting(row: &mut String) {
    if !is_open(row) {
        let mut word = row.split_off(row.find('=').map_or(0, |at| at + 1));
        star_word(&mut word);
        row.push_str(&word);
    }
}

fn star_reader(view: &mut ReaderView, star: fn(&mut String)) {
    for row in &mut view.rows.rows {
        match row {
            ReaderRow::Gap => {}
            ReaderRow::Title(text)
            | ReaderRow::Change(text)
            | ReaderRow::Aside(text)
            | ReaderRow::Version(text)
            | ReaderRow::First(text)
            | ReaderRow::More(text)
            | ReaderRow::Line(text)
            | ReaderRow::Logged { text, .. } => star(text),
        }
    }
}

/// Stars secrets outside Home; `reads` tells an open text's.
pub fn star(top: &mut Top, bottom: &mut Bottom, reads: Reads) {
    let star_text: fn(&mut String) = match reads {
        Reads::Nothing | Reads::Link => |_| {},
        Reads::Pins => star_digits,
        Reads::Settings => star_setting,
    };
    match top {
        Top::Setting(card) if shows_secret(card) => star_word(&mut card.preview),
        // The editor opens no settings file.
        Top::Reader(view) => star_reader(view, star_text),
        Top::Text(page) => page.rows.rows.iter_mut().for_each(star_text),
        _ => {}
    }
    match bottom {
        Bottom::Reader(view) => star_reader(view, star_text),
        Bottom::Keyboard(board) if reads != Reads::Nothing => star_line(board),
        _ => {}
    }
}
