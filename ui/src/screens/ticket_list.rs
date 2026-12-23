//! A title's tickets on the top screen.

use super::TICKET_LIST_ROWS;
use super::bar;
use super::ink;
use super::measure::{
    COLUMN_GAP, LIST_RIGHT, LIST_ROW_HEIGHT, LIST_TOP, LIST_TRACK, MARGIN, STRIP_TEXT, STRIP_TITLE_LEFT, TEXT_GAP,
};
use super::parts::{Rect, rect};
use super::select::{self, Band};
use super::title_panel::part_ink;
use super::top_list::{Note, Pills, SUMMARY_WIDTH, changed_rows, empty, row_area, strip};
use super::writing::{clip, middle_baseline, put, put_mid, put_right};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::Label;
use crate::model::{Focus, Slot, TicketList, TicketRow, Tone};
use crate::text::Text;

const LETTER_LEFT: i32 = MARGIN;
const LETTER_WIDTH: i32 = 12;
const NAME_LEFT: i32 = 28;
/// Room of the widest verdict, "Unrestricted".
const CONSOLE_WIDTH: i32 = 72;
/// Room of sixteen hex digits.
const ID_WIDTH: i32 = 130;
const ID_LEFT: i32 = LIST_RIGHT - CONSOLE_WIDTH - COLUMN_GAP - ID_WIDTH;
/// The chevron between Titles and the title's name.
const CRUMB_SIDE: i32 = 10;
const CRUMB_GAP: i32 = TEXT_GAP;

pub(super) fn letter(slot: Slot) -> Label {
    match slot {
        Slot::Game => Label::PartGame,
        Slot::Update => Label::PartUpdate,
        Slot::Dlc => Label::PartDlc,
    }
}

/// A chevron and the title's name, after Titles.
fn crumb(canvas: &mut Canvas, title: &str, summary: &str) {
    let colors = canvas.palette;
    let text = STRIP_TEXT;
    let summary = clip(Text::Detail, summary, SUMMARY_WIDTH, Cut::End);
    let end = if summary.is_empty() { text.right() } else { text.right() - Text::Detail.width(&summary) - CRUMB_GAP };
    let x = text.x + STRIP_TITLE_LEFT + Text::Value.width(canvas.label(Label::StripTitles)) + CRUMB_GAP;
    ink::icon(canvas, ink::NEXT, x, text.y + (text.h - CRUMB_SIDE) / 2, CRUMB_SIDE, colors.muted_text);
    let name = x + CRUMB_SIDE + CRUMB_GAP;
    put(canvas, Text::Body, name, middle_baseline(Text::Body, text.y, text.h), end - name, title);
}

/// Rows of `after` drawn alone; none when more changed.
pub(super) fn changed_tickets(before: &TicketList, after: &TicketList) -> Option<Vec<Rect>> {
    let is_same_strip = (&before.title, &before.summary, &before.empty) == (&after.title, &after.summary, &after.empty);
    let rows = || changed_rows(&before.rows, &after.rows, TICKET_LIST_ROWS, |i| row_area(i, LIST_ROW_HEIGHT));
    is_same_strip.then(rows)?
}

pub(super) fn draw(canvas: &mut Canvas, ticket_list: &TicketList) {
    let note = Note { text: &ticket_list.summary, tone: Tone::Muted, slot: SUMMARY_WIDTH, search: "" };
    let title = canvas.label(Label::StripTitles);
    strip(canvas, ink::TITLES, title, &Pills { list: &[], shift: 0 }, &note, Focus::None);
    crumb(canvas, &ticket_list.title, &ticket_list.summary);
    let shown = &ticket_list.rows.rows[..ticket_list.rows.rows.len().min(TICKET_LIST_ROWS)];
    if shown.is_empty() {
        empty(canvas, LIST_ROW_HEIGHT, TICKET_LIST_ROWS, &ticket_list.empty);
    }
    for (i, row) in shown.iter().enumerate() {
        let y = LIST_TOP + i as i32 * LIST_ROW_HEIGHT;
        let band = (ticket_list.rows.cursor == Some(i)).then_some(Band::Raised);
        select::band(canvas, (y, LIST_ROW_HEIGHT), band, |canvas| ticket(canvas, y, row));
    }
    bar::list_thumb(canvas, LIST_TRACK, shown.len(), &ticket_list.rows);
}

/// One ticket's row: its part, console, id and name.
fn ticket(canvas: &mut Canvas, y: i32, row: &TicketRow) {
    let colors = canvas.palette;
    let ink = part_ink(colors, row.part);
    put_mid(
        canvas,
        Text::Compact.inked(ink),
        rect(LETTER_LEFT, y, LETTER_WIDTH, LIST_ROW_HEIGHT),
        canvas.label(letter(row.slot)),
    );
    let base = middle_baseline(Text::Detail, y, LIST_ROW_HEIGHT);
    put_right(canvas, Text::Detail.inked(colors.tone(row.tone)), LIST_RIGHT, base, CONSOLE_WIDTH, &row.console);
    put(canvas, Text::Caption, ID_LEFT, base, ID_WIDTH, &row.id);
    put(
        canvas,
        Text::Body,
        NAME_LEFT,
        middle_baseline(Text::Body, y, LIST_ROW_HEIGHT),
        ID_LEFT - COLUMN_GAP - NAME_LEFT,
        &row.name,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Language;

    #[test]
    fn a_whole_ticket_id_and_every_verdict_fit_their_columns() {
        let widest = "0123456789ABCDEF".chars().map(|digit| Text::Detail.width(&digit.to_string().repeat(16))).max();
        assert!(widest.is_some_and(|w| w <= ID_WIDTH), "{widest:?}");
        let verdicts = [Label::ConsoleMatches, Label::ConsoleNoMatch, Label::ConsoleUnrestricted];
        for label in verdicts {
            let text = Language::DEFAULT.text(label);
            assert!(Text::Detail.width(text) <= CONSOLE_WIDTH, "{text}: {}", Text::Detail.width(text));
        }
        assert!(Text::Body.width("Update") <= ID_LEFT - COLUMN_GAP - NAME_LEFT);
    }
}
