//! Secrets starred in a picture, where no cover knows them.

use server::config::registry::{ENTRIES, Kind, Line};
use ui::model::{Bottom, ReaderRow, ReaderView, Top, Unlock};

use super::{SECRET_CARDS, SECRET_ROWS, is_named};

/// What an open text may give away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reads {
    Nothing,
    /// A PIN anywhere: its digits are starred.
    Pins,
    /// The settings file: its secrets are starred.
    Settings,
}

fn star_digits(text: &mut String) {
    *text = text.replace(|character: char| character.is_ascii_digit(), "*");
}

fn star_word(text: &mut String) {
    *text = text.replace(char::is_alphanumeric, "*");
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
        Reads::Nothing => |_| {},
        Reads::Pins => star_digits,
        Reads::Settings => star_setting,
    };
    match top {
        Top::Log(log) => {
            let lines = log.lines.rows.iter_mut().filter(|line| line.is_console_only);
            lines.flat_map(|line| &mut line.values).for_each(star_digits);
        }
        Top::Setting(help) if is_named(&SECRET_CARDS, &help.name) => star_word(&mut help.preview),
        // The editor opens no settings file.
        Top::Reader(view) => star_reader(view, star_text),
        Top::Text(page) => page.rows.rows.iter_mut().for_each(star_text),
        _ => {}
    }
    match bottom {
        Bottom::Menu(menu) => {
            let rows = menu.rows.rows.iter_mut().filter(|row| is_named(&SECRET_ROWS, &row.name));
            rows.for_each(|row| star_digits(&mut row.value));
        }
        Bottom::Reader(view) => star_reader(view, star_text),
        // The ring stands on the digit typed last.
        Bottom::Unlock(Unlock::Pin(pad)) => pad.cursor = usize::MAX,
        _ => {}
    }
}
