//! The lines of a question that deletes listed files.

use super::choose::ROOMY_ROWS;
use super::names::listed;
use super::prompt::{ROOM, wrap_rows};
use crate::lang::{Label, Locale};
use crate::model::{Line, Tone};
use crate::text::Text;

/// Rows that always name files: a path, then a count.
const FILE_ROWS: usize = 2;
/// Rows the sheet holds.
const ROWS: usize = ROOMY_ROWS as usize;

/// The files that stay, under a heading of their own.
pub fn staying(left: &[&str], locale: Locale) -> Vec<Line> {
    let named = match left {
        [] => return Vec::new(),
        [only] => Line::path(*only),
        many => Line::alone(listed(many, locale), Tone::Plain),
    };
    vec![Line::alone(locale.language.text(Label::PromptStays), Tone::Muted), named]
}

/// `warnings` while files keep room, `files`, then what stays.
pub fn leaving(warnings: Vec<Line>, files: &[&str], left: &[&str], locale: Locale) -> Vec<Line> {
    let stays = staying(left, locale);
    let mut room = ROWS - stays.len();
    let mut lines = Vec::new();
    for warning in warnings {
        let rows = wrap_rows(Text::Body, &warning.text, ROOM, ROWS).len();
        if rows + FILE_ROWS <= room {
            room -= rows;
            lines.push(Line { is_alone: true, ..warning });
        }
    }
    let shown = if files.len() <= room { files.len() } else { room - 1 };
    lines.extend(files[..shown].iter().map(|path| Line::path(*path)));
    let more = files.len() - shown;
    if more > 0 {
        let count = locale.marks.count(more as u64);
        lines.push(Line::alone(locale.language.fill(Label::HomeAndMore, &[&count]), Tone::Muted));
    }
    lines.extend(stays);
    lines
}
