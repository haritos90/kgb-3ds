//! PINs starred in a picture, where no cover knows them.

use ui::model::{Bottom, ReaderRow, ReaderView, Top, Unlock};

use super::{SECRET_ROWS, is_named};

/// Stars every digit of `text`, which keeps its length.
fn star_digits(text: &mut String) {
    *text = text.replace(|character: char| character.is_ascii_digit(), "*");
}

fn star_reader(view: &mut ReaderView) {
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
            | ReaderRow::Logged { text, .. } => star_digits(text),
        }
    }
}

/// Stars the PINs outside Home; `reads_pin` an open text's digits.
pub fn star(top: &mut Top, bottom: &mut Bottom, reads_pin: bool) {
    match top {
        Top::Log(log) => {
            let lines = log.lines.rows.iter_mut().filter(|line| line.is_console_only);
            lines.flat_map(|line| &mut line.values).for_each(star_digits);
        }
        Top::Setting(help) if is_named(&SECRET_ROWS, &help.name) => star_digits(&mut help.preview),
        Top::Reader(view) if reads_pin => star_reader(view),
        // The editor refuses the settings file: only this shows it.
        Top::Text(page) if reads_pin => page.rows.rows.iter_mut().for_each(star_digits),
        _ => {}
    }
    match bottom {
        Bottom::Menu(menu) => {
            let rows = menu.rows.rows.iter_mut().filter(|row| is_named(&SECRET_ROWS, &row.name));
            rows.for_each(|row| star_digits(&mut row.value));
        }
        Bottom::Reader(view) if reads_pin => star_reader(view),
        // The ring stands on the digit typed last.
        Bottom::Unlock(Unlock::Pin(pad)) => pad.cursor = usize::MAX,
        _ => {}
    }
}
