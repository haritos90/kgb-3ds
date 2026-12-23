//! Rows read on the top screen; where they stand, below.

use super::BOTTOM;
use super::bar;
use super::button::{Button, Look, STACKED_HEIGHT, Tint};
use super::card::{label_column, panel, title_thumb};
use super::controls::{self, ROW_TOP};
use super::files::kind_frame;
use super::header::{self, Header};
use super::heading;
use super::measure::GROUP_GAP;
use super::measure::{
    BODY_TOP, CARD_INSET, CARD_PADDING, CARD_TEXT_LEFT, CARD_TEXT_RIGHT, CARD_TRACK, CARD_WIDTH, ICON_FRAME_RADIUS,
    INSET_LEFT, INSET_RIGHT, KIND_ICON, MARGIN, TIGHT_GAP, TITLE_ICON, TOP_CARD,
};
use super::page::{Head, Page, Shape};
use super::parts::{Rect, rect};
use super::properties::name_lines;
use super::rows::Scroller;
use super::writing::{below, clip, middle_baseline, put, put_mid, put_right};
use crate::canvas::Canvas;
use crate::font::{Cut, stays_with_previous};
use crate::lang::{Label, Language, Locale};
use crate::model::controls::arrows;
use crate::model::{DumpPage, DumpRow, FactGroup, FactPage, FactRow, Pager, Pair, TextPage, Window};
use crate::text::Text;

/// Rows of text and of facts on the top screen.
pub const TEXT_ROWS: usize = 14;
pub const PROPERTY_ROWS: usize = 11;
/// How the rows scroll, in pixels.
pub const TEXT_WINDOW: Window = Window { rows: TEXT_ROWS, pitch: TEXT_PITCH };
pub const PROPERTY_WINDOW: Window = Window { rows: PROPERTY_ROWS, pitch: FACT_PITCH };

const TEXT_LEFT: i32 = CARD_TEXT_LEFT;
const TEXT_RIGHT: i32 = CARD_TEXT_RIGHT;
const TEXT_TOP: i32 = 30;
const TEXT_PITCH: i32 = 13;
/// Where a fact's label starts and its value ends.
const LABEL_LEFT: i32 = TOP_CARD.x + CARD_PADDING;
const VALUE_RIGHT: i32 = CARD_TEXT_RIGHT;
const FACT_TOP: i32 = 30;
const FACT_PITCH: i32 = 16;
/// Words per dump row; each word's room and value column.
pub const DUMP_WORDS: usize = 3;
const WORD_ROOM: i32 = (VALUE_RIGHT - LABEL_LEFT) / DUMP_WORDS as i32;
const WORD_VALUE: i32 = 44;
const WORD_GAP: i32 = TIGHT_GAP;
/// Glyph advances count sixteenths of a pixel.
const SIXTEENTHS: i32 = 16;

const CARD: Rect = rect(MARGIN, BODY_TOP, CARD_WIDTH, 92);
const ICON: Rect = rect(INSET_LEFT, 40, TITLE_ICON, TITLE_ICON);
const NAME_LEFT: i32 = ICON.right() + CARD_INSET;
const NAME_RIGHT: i32 = INSET_RIGHT;
const NAME_PITCH: i32 = 17;
/// Between the name's last line and the detail.
const DETAIL_GAP: i32 = 2;
/// The range over the bar's end beside a header button.
const RANGE_TOP: i32 = 88;
const RANGE_ROOM: i32 = 110;
/// The position bar, and where a press takes it.
const TRACK: Rect = rect(18, 102, 284, 12);
const TRACK_REACH: Rect = rect(0, 90, BOTTOM.0, 42);
/// The wide button between the card and the controls.
const MORE: Rect = rect((BOTTOM.0 - MORE_WIDTH) / 2, 133, MORE_WIDTH, STACKED_HEIGHT);
const MORE_WIDTH: i32 = 160;
/// The rows' area on the page.
const TEXT_AREA: Rect = rect(TOP_CARD.x, TEXT_TOP, TOP_CARD.w, TEXT_ROWS as i32 * TEXT_PITCH);
const FACT_AREA: Rect = rect(TOP_CARD.x, FACT_TOP, TOP_CARD.w, PROPERTY_ROWS as i32 * FACT_PITCH);

/// Where a row starts and ends in the whole text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextRow {
    pub start: u32,
    pub end: u32,
}

/// Rows of `line` in `room` pixels; spaces break first.
pub(super) fn wrap(line: &str, text: Text, room: i32) -> Vec<(usize, usize)> {
    let advances = text.face().advances(line).map(|placed| placed.advance);
    let mut rows = Vec::new();
    wrap_widths(line.char_indices().zip(advances), line.len(), room, &mut |start, end| rows.push((start, end)));
    rows
}

/// Rows of a line from its characters' widths in sixteenths.
pub(crate) fn wrap_widths(
    widths: impl Iterator<Item = ((usize, char), i32)>,
    length: usize,
    room: i32,
    row: &mut dyn FnMut(usize, usize),
) {
    let room = room * SIXTEENTHS;
    let (mut start, mut used) = (0, 0);
    // The row's last space, and the width up to it.
    let mut space: Option<(usize, i32)> = None;
    // The character before, and the width before it.
    let mut previous: Option<(usize, i32)> = None;
    for ((i, character), w) in widths {
        if used + w > room && character == ' ' {
            row(start, i);
            (start, used, space) = (i + 1, 0, None);
            continue;
        }
        while used + w > room && i > start {
            // A closing mark takes the character before it along.
            let carried = previous.filter(|(at, _)| *at > start && stays_with_previous(character));
            let (end, next, kept) = match (space, carried) {
                (Some((at, width)), _) => (at, at + 1, used - width),
                (None, Some((at, width))) => (at, at, used - width),
                (None, None) => (i, i, 0),
            };
            row(start, end);
            (start, used, space) = (next, kept, None);
        }
        if character == ' ' {
            space = Some((i, used + w));
        }
        previous = Some((i, used));
        used += w;
    }
    row(start, length);
}

/// Every row of `text`, wrapped to the page.
pub fn text_rows(text: &str) -> Vec<TextRow> {
    wrapped_rows(text, Text::Detail, TEXT_RIGHT - TEXT_LEFT)
}

/// Every row of `text` in `face`, wrapped to `room` pixels.
pub(super) fn wrapped_rows(text: &str, face: Text, room: i32) -> Vec<TextRow> {
    let mut rows = Vec::new();
    let mut at = 0;
    for line in text.split('\n') {
        let placed = wrap(line, face, room).into_iter();
        rows.extend(placed.map(|(start, end)| TextRow { start: (at + start) as u32, end: (at + end) as u32 }));
        at += line.len() + 1;
    }
    rows
}

/// The row of `rows` holding byte `at` of the text.
pub fn row_holding(rows: &[TextRow], at: u32) -> usize {
    rows.partition_point(|row| row.start <= at).saturating_sub(1)
}

/// Whether the value face has every character of `text`.
pub fn is_drawable(text: &str) -> bool {
    text.chars().all(|character| u32::from(Text::Value.face().glyph(character).ch) == u32::from(character))
}

/// Where a fact page's values start, past its widest label.
pub fn fact_column<'a>(labels: impl IntoIterator<Item = &'a str>) -> i32 {
    label_column((LABEL_LEFT, VALUE_RIGHT), labels)
}

/// Headings and facts; long values continue under their label.
pub fn property_rows(groups: &[FactGroup]) -> Vec<FactRow> {
    let facts = || groups.iter().flat_map(|group| &group.facts);
    let value_left = fact_column(facts().map(|fact| fact.label.as_str()));
    let fact_rows = |group: &FactGroup, (at, Pair { label, value }): (usize, &Pair)| {
        let parts = wrap(value, Text::Value, VALUE_RIGHT - value_left).into_iter();
        let labels = std::iter::once(label.clone()).chain(std::iter::repeat(String::new()));
        let values = parts.map(|(start, end)| value[start..end].to_string());
        let is_ahead = group.ahead.contains(&at);
        labels.zip(values).map(|(label, value)| FactRow::Fact { label, value, is_ahead }).collect::<Vec<_>>()
    };
    let group_rows = |group: &FactGroup| {
        let heading = FactRow::Heading(group.heading.clone());
        let note = (!group.ahead.is_empty()).then(|| FactRow::Note(group.note.clone()));
        let part = |line: &str, (start, end)| FactRow::Line(line[start..end].to_string());
        let lines = group.lines.iter().flat_map(|line| {
            wrap(line, Text::Detail, VALUE_RIGHT - LABEL_LEFT).into_iter().map(move |at| part(line, at))
        });
        let facts = group.facts.iter().enumerate().flat_map(|fact| fact_rows(group, fact));
        std::iter::once(heading).chain(facts).chain(lines).chain(note).collect::<Vec<_>>()
    };
    let is_filled = |group: &&FactGroup| !group.facts.is_empty() || !group.lines.is_empty();
    groups.iter().filter(is_filled).flat_map(group_rows).collect()
}

/// The scroll thumb beside the page, in pixels.
fn page_thumb(canvas: &mut Canvas, window: Window, first: usize, shift: i32, total: usize) {
    let along = first as i64 * i64::from(window.pitch) + i64::from(shift);
    bar::card_thumb(canvas, CARD_TRACK, (window.rows, total), (along, i64::from(window.end(total))));
}

pub(super) fn text(canvas: &mut Canvas, text_page: &TextPage) {
    panel(canvas, TOP_CARD);
    if text_page.rows.rows.is_empty() {
        put_mid(canvas, Text::Empty, TOP_CARD, &text_page.empty);
    }
    canvas.clipped(TEXT_AREA.x, TEXT_AREA.y, TEXT_AREA.w, TEXT_AREA.h, |canvas| {
        for (i, row) in text_page.rows.rows.iter().take(TEXT_ROWS + 1).enumerate() {
            let base = middle_baseline(Text::Detail, TEXT_TOP + i as i32 * TEXT_PITCH - text_page.shift, TEXT_PITCH);
            put(canvas, Text::Detail, TEXT_LEFT, base, TEXT_RIGHT - TEXT_LEFT, row);
        }
    });
    page_thumb(canvas, TEXT_WINDOW, text_page.rows.first, text_page.shift, text_page.rows.total);
}

/// A label and its value, which starts at `value_left`.
fn fact_row(canvas: &mut Canvas, (top, value_left): (i32, i32), label: &str, value: &str, ink: u32) {
    put(
        canvas,
        Text::Caption,
        LABEL_LEFT,
        middle_baseline(Text::Detail, top, FACT_PITCH),
        value_left - GROUP_GAP - LABEL_LEFT,
        label,
    );
    let value = clip(Text::Value, value, VALUE_RIGHT - value_left, Cut::Middle);
    canvas.text(Text::Value.inked(ink), value_left, middle_baseline(Text::Value, top, FACT_PITCH), &value);
}

/// A line across the page in `face`.
fn line_row(canvas: &mut Canvas, top: i32, face: Text, text: &str) {
    put(canvas, face, LABEL_LEFT, middle_baseline(Text::Detail, top, FACT_PITCH), VALUE_RIGHT - LABEL_LEFT, text);
}

/// A group's name, then a rule across the row.
fn heading_row(canvas: &mut Canvas, top: i32, name: &str) {
    heading::ruled(canvas, rect(LABEL_LEFT, top, VALUE_RIGHT - LABEL_LEFT, FACT_PITCH), Text::Heading, name);
}

/// Each fact page row's top, scrolled by `shift`.
fn fact_tops<T>(rows: &[T], shift: i32) -> impl Iterator<Item = (i32, &T)> {
    let top = move |(i, row)| (FACT_TOP + i as i32 * FACT_PITCH - shift, row);
    rows.iter().take(PROPERTY_ROWS + 1).enumerate().map(top)
}

pub(super) fn properties(canvas: &mut Canvas, page: &FactPage) {
    panel(canvas, TOP_CARD);
    canvas.clipped(FACT_AREA.x, FACT_AREA.y, FACT_AREA.w, FACT_AREA.h, |canvas| {
        for (top, row) in fact_tops(&page.rows.rows, page.shift) {
            match row {
                FactRow::Heading(name) => heading_row(canvas, top, name),
                FactRow::Fact { label, value, is_ahead } => {
                    let ink = if *is_ahead { canvas.palette.warning } else { canvas.palette.text };
                    fact_row(canvas, (top, page.value_left), label, value, ink);
                }
                FactRow::Line(text) => line_row(canvas, top, Text::Detail, text),
                FactRow::Note(text) => line_row(canvas, top, Text::Caption, text),
            }
        }
    });
    page_thumb(canvas, PROPERTY_WINDOW, page.rows.first, page.shift, page.rows.total);
}

pub(super) fn dump(canvas: &mut Canvas, page: &DumpPage) {
    let colors = canvas.palette;
    panel(canvas, TOP_CARD);
    if page.rows.rows.is_empty() {
        put_mid(canvas, Text::Empty, TOP_CARD, &page.empty);
    }
    canvas.clipped(FACT_AREA.x, FACT_AREA.y, FACT_AREA.w, FACT_AREA.h, |canvas| {
        for (top, row) in fact_tops(&page.rows.rows, page.shift) {
            let words = match row {
                DumpRow::Fact { label, value } => {
                    fact_row(canvas, (top, page.value_left), label, value, colors.text);
                    continue;
                }
                DumpRow::Words(words) => words.iter().take(DUMP_WORDS),
            };
            for (i, word) in words.enumerate() {
                let left = LABEL_LEFT + i as i32 * WORD_ROOM;
                put(
                    canvas,
                    Text::Caption,
                    left,
                    middle_baseline(Text::Detail, top, FACT_PITCH),
                    WORD_VALUE - WORD_GAP,
                    &word.name,
                );
                let base = middle_baseline(Text::Value, top, FACT_PITCH);
                put(canvas, Text::Value, left + WORD_VALUE, base, WORD_ROOM - WORD_VALUE - WORD_GAP, &word.value);
            }
        }
    });
    page_thumb(canvas, PROPERTY_WINDOW, page.rows.first, page.shift, page.rows.total);
}

/// Line and page, each also a button.
fn pads(language: Language) -> Vec<Button<'static>> {
    controls::plain(&arrows::PAGER, ROW_TOP, language)
}

/// The bar along the track.
fn scroller(pager: &Pager) -> Option<Scroller> {
    let offset = pager.first as i32 * pager.window.pitch + pager.shift;
    Scroller::sideways(pager.window, offset, pager.total, TRACK, TRACK_REACH)
}

/// The rows shown and in all; empty without rows.
fn range(pager: &Pager, Locale { language, marks }: Locale) -> String {
    let count = |n: usize| marks.count(n as u64);
    match pager.total {
        0 => String::new(),
        total => language
            .fill(Label::LogpageRange, &[&count(pager.first + 1), &count(pager.first + pager.shown), &count(total)]),
    }
}

impl Page for Pager {
    /// The range in the header, unless a button is there.
    fn shape(&self, locale: Locale) -> Shape<'_> {
        let head = match &self.header {
            Some(own) => Head::with(Header::new(&self.head, "").back(true), header::button(own.key, &own.label)),
            None => Header::new(&self.head, range(self, locale)).back(true).into(),
        };
        let more = self.more.iter().map(|own| Button::new(own.key, own.label.as_str(), Look::Wide(Tint::Plain), MORE));
        Shape::new(head, pads(locale.language).into_iter().chain(more).collect())
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        draw(canvas, self);
    }

    fn scroller(&self) -> Option<Scroller> {
        scroller(self)
    }
}

/// The item's card and the bar along its track.
fn draw(canvas: &mut Canvas, pager: &Pager) {
    panel(canvas, CARD);
    if pager.header.is_some() {
        let range = range(pager, canvas.locale());
        put_right(canvas, Text::Caption, NAME_RIGHT, below(Text::Caption, RANGE_TOP), RANGE_ROOM, &range);
    }
    if pager.icon.is_some() {
        title_thumb(canvas, ICON, pager.icon.as_ref());
    } else {
        kind_frame(canvas, ICON, ICON_FRAME_RADIUS, (KIND_ICON, pager.kind));
    }
    let lines = name_lines(&pager.name, NAME_RIGHT - NAME_LEFT);
    for (i, line) in lines.iter().enumerate() {
        canvas.text(
            Text::Value,
            NAME_LEFT,
            middle_baseline(Text::Value, ICON.y + i as i32 * NAME_PITCH, NAME_PITCH),
            line,
        );
    }
    let detail_top = ICON.y + lines.len() as i32 * NAME_PITCH + DETAIL_GAP;
    put(canvas, Text::Caption, NAME_LEFT, below(Text::Detail, detail_top), NAME_RIGHT - NAME_LEFT, &pager.detail);
    match scroller(pager) {
        Some(bar) => bar.draw(canvas),
        None => bar::track(canvas, TRACK, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str) -> Vec<&str> {
        text_rows(text).iter().map(|row| &text[row.start as usize..row.end as usize]).collect()
    }

    #[test]
    fn lines_wrap_at_spaces_then_anywhere() {
        assert_eq!(rows("one\n\ntwo"), ["one", "", "two"]);
        let words = "word ".repeat(40);
        let wrapped = rows(&words);
        assert!(wrapped.len() > 1 && wrapped.iter().all(|row| Text::Detail.width(row) <= TEXT_RIGHT - TEXT_LEFT));
        assert!(wrapped[..wrapped.len() - 1].iter().all(|row| row.ends_with("word")));
        let solid = "x".repeat(200);
        let cut = rows(&solid);
        assert_eq!(cut.concat(), solid);
        assert!(cut.iter().all(|row| Text::Detail.width(row) <= TEXT_RIGHT - TEXT_LEFT));
        assert_eq!(rows(""), [""]);
    }

    /// `line` in rows three of its characters wide.
    fn threes(line: &str) -> Vec<&str> {
        let room = Text::Detail.width("あいう") + 1;
        wrap(line, Text::Detail, room).into_iter().map(|(start, end)| &line[start..end]).collect()
    }

    #[test]
    fn a_closing_mark_never_starts_a_row() {
        assert_eq!(threes("あいうえおか"), ["あいう", "えおか"]);
        assert_eq!(threes("あいう。えお"), ["あい", "う。え", "お"]);
        assert_eq!(threes("あいう」。"), ["あい", "う」。"]);
    }

    fn fact(label: &str, value: &str) -> FactRow {
        FactRow::Fact { label: label.into(), value: value.into(), is_ahead: false }
    }

    #[test]
    fn long_values_take_rows_under_their_label() {
        let facts = vec![Pair::new("Flags", "HOME Menu, 3D, ".repeat(10)), Pair::new("Size", "2.7 GB")];
        let placed = property_rows(&[FactGroup { heading: "Title".into(), facts, ..FactGroup::default() }]);
        assert!(placed.len() > 4);
        assert_eq!(placed[..2].iter().map(FactRow::label).collect::<Vec<_>>(), [None, Some("Flags")]);
        assert!(placed[2..placed.len() - 1].iter().all(|row| row.label() == Some("")));
        assert_eq!(placed.last().unwrap(), &fact("Size", "2.7 GB"));
        let room = VALUE_RIGHT - fact_column(["Flags", "Size"]);
        let values = placed.iter().filter_map(|row| match row {
            FactRow::Fact { value, .. } => Some(value),
            FactRow::Heading(_) | FactRow::Line(_) | FactRow::Note(_) => None,
        });
        assert!(values.into_iter().all(|value| Text::Value.width(value) <= room));
    }

    #[test]
    fn groups_without_facts_leave_no_heading() {
        let group = |heading: &str, facts: &[(&str, &str)]| FactGroup {
            heading: heading.into(),
            facts: facts.iter().map(|(label, value)| Pair::new(*label, *value)).collect(),
            ..FactGroup::default()
        };
        let groups =
            [group("Title", &[("Name", "Cloud Archer")]), group("Store data", &[]), group("Play", &[("Last", "—")])];
        let expected = [FactRow::Heading("Title".into()), fact("Name", "Cloud Archer")];
        let expected = expected.into_iter().chain([FactRow::Heading("Play".into()), fact("Last", "—")]);
        assert_eq!(property_rows(&groups), expected.collect::<Vec<_>>());
    }

    #[test]
    fn running_text_takes_the_whole_width_and_needs_no_facts() {
        let lines = vec!["• Short".to_string(), "word ".repeat(40).trim_end().to_string()];
        let rows = property_rows(&[FactGroup { heading: "New".into(), lines, ..FactGroup::default() }]);
        assert_eq!(rows[..2], [FactRow::Heading("New".into()), FactRow::Line("• Short".into())]);
        let wrapped = rows[2..].iter().map(|row| if let FactRow::Line(text) = row { text.as_str() } else { "" });
        let wrapped: Vec<&str> = wrapped.collect();
        assert!(wrapped.len() > 1 && wrapped.iter().all(|row| Text::Detail.width(row) <= VALUE_RIGHT - LABEL_LEFT));
        assert_eq!(wrapped.join(" "), "word ".repeat(40).trim_end());
    }

    #[test]
    fn dates_past_the_clock_warn_and_a_note_follows() {
        let facts = vec![Pair::new("Size", "1 MB"), Pair::new("Last", "2052-05-27")];
        let group =
            FactGroup { heading: "Play".into(), facts, ahead: vec![1], note: "Ahead".into(), ..FactGroup::default() };
        let rows = property_rows(&[group]);
        let warned = FactRow::Fact { label: "Last".into(), value: "2052-05-27".into(), is_ahead: true };
        assert_eq!(rows[1..], [fact("Size", "1 MB"), warned, FactRow::Note("Ahead".into())]);
    }
}
