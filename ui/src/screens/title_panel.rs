//! The selected title: its pills, table card and controls.

use super::BOTTOM;
use super::button::Button;
use super::card::panel;
use super::controls::{self, ROW_TOP};
use super::header::{Fit, Header};
use super::ink;
use super::measure::{
    BODY_TOP, CARD_WIDTH, CHIPS_TOP, COLUMN_GAP, HEADER_LEFT, HEADER_RIGHT, INSET_LEFT, INSET_RIGHT, MARGIN, MARK_SIDE,
    STROKE, TEXT_GAP, TIGHT_GAP,
};
use super::page::{Page, Shape};
use super::parts::{Rect, rect};
use super::pill::{self, CHIP_PADDING, TAG_HEIGHT};
use super::pills::{Strip, chip_run};
use super::search;
use super::writing::{clip, middle_baseline, put, put_right};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::{Label, Language, Locale};
use crate::model::{
    CardPlace, CellValue, Column, Letter, Part, TABLE_ROWS, TableCell, TitleDetail, TitleFilter, TitlePanel, Tone,
    Touch,
};
use crate::palette::Palette;
use crate::text::Text;

/// The pills' strip: under the name, outside the card.
const STRIP_TOP: i32 = BODY_TOP;
/// The table's card: under the strip, above the chips.
const CARD_TOP: i32 = STRIP_TOP + TAG_HEIGHT + TIGHT_GAP;
const CARD: Rect = rect(MARGIN, CARD_TOP, CARD_WIDTH, CHIPS_TOP - TIGHT_GAP - CARD_TOP);
const LINE_HEIGHT: i32 = 15;
const TABLE_TOP: i32 = CARD.y + (CARD.h - TABLE_ROWS * LINE_HEIGHT) / 2;
/// The row the chips slide in, keys and all.
pub(super) const CHIP_BAND: Rect = rect(0, CHIPS_TOP, BOTTOM.0, ROW_TOP - CHIPS_TOP);
const CONTENT_LEFT: i32 = INSET_LEFT;
const CONTENT_RIGHT: i32 = INSET_RIGHT;
const TAG_GAP: i32 = 5;
const PAIR_GAP: i32 = TEXT_GAP;
/// A shortened label keeps two letters and the shortening mark.
const LABEL_LEAST: i32 = 24;
/// Between a part's letter and its label.
const LETTER_GAP: i32 = TIGHT_GAP;
/// Actions after Up and Down.
const ACTION_LIMIT: usize = 3;
/// A part's room: about the widest form's width.
const PART_ROOM: i32 = 72;

/// Whether `text` fits a part's cell whole.
pub fn part_value_fits(text: &str) -> bool {
    Text::Compact.width(text) <= PART_ROOM
}

/// The widest of `values` in the cells' face.
pub fn card_widest(values: Vec<String>) -> String {
    values.into_iter().max_by_key(|value| Text::Compact.width(value)).unwrap_or_default()
}

fn pads(title_panel: &TitlePanel, language: Language) -> Vec<Button<'_>> {
    controls::with_arrows(&title_panel.actions, ACTION_LIMIT, ROW_TOP, language)
}

fn chip_label(filter: TitleFilter) -> Label {
    match filter {
        TitleFilter::All => Label::ChipAll,
        TitleFilter::Games => Label::ChipGames,
        TitleFilter::DsGames => Label::ChipDsGames,
        TitleFilter::GbaGames => Label::ChipGbaGames,
        TitleFilter::RetroGames => Label::ChipRetroGames,
        TitleFilter::System => Label::ChipSystem,
        TitleFilter::Homebrew => Label::ChipHomebrew,
    }
}

/// Each filter's chip, by its place.
fn chip_labels(language: Language) -> Vec<(usize, &'static str)> {
    TitleFilter::ALL.iter().enumerate().map(|(i, filter)| (i, language.text(chip_label(*filter)))).collect()
}

/// The filters' chips, slid `shift` between the arrows.
fn chips(language: Language, shift: i32) -> Strip<'static> {
    Strip::slid((CARD.x, CARD.w), CHIPS_TOP, TIGHT_GAP, CHIP_PADDING, &chip_labels(language), shift)
}

/// Where the chips rest for `filter`, moved from `shift`.
pub fn title_chips_rest(language: Language, filter: TitleFilter, shift: i32) -> i32 {
    chip_run((CARD.x, CARD.w), TIGHT_GAP, CHIP_PADDING, &chip_labels(language)).rest(filter.index(), shift)
}

/// Whether the chips alone slid between the two.
pub(super) fn is_slid(before: &TitlePanel, after: &TitlePanel) -> bool {
    let TitlePanel { item, position, filter, shift, actions, is_searched } = before;
    *shift != after.shift
        && (item, position, filter, actions, is_searched)
            == (&after.item, &after.position, &after.filter, &after.actions, &after.is_searched)
}

/// The tone of a part's letter and value.
pub(super) fn part_tone(part: Part) -> Tone {
    match part {
        Part::Whole => Tone::Good,
        Part::Partial => Tone::Warn,
        Part::Absent | Part::Missing => Tone::Muted,
    }
}

/// The colour of a part's letter and value.
pub(super) fn part_ink(colors: &Palette, part: Part) -> u32 {
    colors.tone(part_tone(part))
}

/// A tick, cross or dash for a part without value.
fn mark(canvas: &mut Canvas, x: i32, y: i32, part: Part, ink: u32) {
    let shape = match part {
        Part::Whole | Part::Partial => ink::CHECK,
        Part::Missing => ink::CROSS,
        Part::Absent => ink::DASH,
    };
    ink::drawn(shape, MARK_SIDE, STROKE).paint(canvas, x, y, ink);
}

/// A label's full width: letter, gap and word.
fn label_width(cell: &TableCell) -> i32 {
    let letter = cell.letter.as_ref().map_or(0, |letter| Text::Compact.width(&letter.text) + LETTER_GAP);
    letter + Text::Caption.width(&cell.label)
}

/// From `x`: the letter, then the word if it fits.
fn label_at(canvas: &mut Canvas, cell: &TableCell, (x, base, room): (i32, i32, i32)) {
    let Some(Letter { text, part }) = &cell.letter else {
        put(canvas, Text::Caption, x, base, room, &cell.label);
        return;
    };
    let ink = part_ink(canvas.palette, *part);
    let after = canvas.text(Text::Compact.inked(ink), x, base, text) + LETTER_GAP;
    if x + room - after >= LABEL_LEAST {
        put(canvas, Text::Caption, after, base, x + room - after, &cell.label);
    }
}

/// A label ending at `right`, shortened to `room`.
fn label_to(canvas: &mut Canvas, cell: &TableCell, (right, base, room): (i32, i32, i32)) {
    let Some(letter) = &cell.letter else {
        put_right(canvas, Text::Caption, right, base, room, &cell.label);
        return;
    };
    let letter_width = Text::Compact.width(&letter.text);
    let word_room = room - letter_width - LETTER_GAP;
    let word = if word_room >= LABEL_LEAST { clip(Text::Caption, &cell.label, word_room, Cut::End) } else { "".into() };
    let word_width = if word.is_empty() { 0 } else { LETTER_GAP + Text::Caption.width(&word) };
    label_at(canvas, cell, (right - letter_width - word_width, base, room));
}

/// A value at `x`, cut with an ellipsis past `room`.
fn cell_value(canvas: &mut Canvas, value: &CellValue, (x, y, room): (i32, i32, i32)) {
    let colors = canvas.palette;
    match value {
        CellValue::Text(text, tone) => {
            let base = middle_baseline(Text::Compact, y, LINE_HEIGHT);
            put(canvas, Text::Compact.inked(colors.tone(*tone)), x, base, room, text);
        }
        CellValue::Mark(part) => mark(canvas, x, y + (LINE_HEIGHT - MARK_SIDE) / 2, *part, part_ink(colors, *part)),
    }
}

/// Year, genres and region at left, its state at right.
fn strip(canvas: &mut Canvas, title_detail: &TitleDetail) {
    let colors = canvas.palette;
    let mut end = HEADER_RIGHT;
    if let Some(state) = &title_detail.state {
        end -= pill::tag_w(&state.text);
        let ink = if state.tone == Tone::Warn { colors.warning } else { colors.on_strip_tag };
        pill::tag(canvas, end, STRIP_TOP, &state.text, ink, colors.strip_tag);
        end -= TAG_GAP;
    }
    let mut kept: Vec<&String> = title_detail.tags.iter().collect();
    let width = |kept: &[&String]| kept.iter().map(|text| pill::tag_w(text) + TAG_GAP).sum::<i32>() - TAG_GAP;
    // Genres give way, the last first.
    while kept.len() > 2 && width(&kept) > end - HEADER_LEFT {
        kept.remove(kept.len() - 2);
    }
    let mut x = HEADER_LEFT;
    for text in kept {
        if x + pill::tag_w(text) > end {
            break;
        }
        x = pill::tag(canvas, x, STRIP_TOP, text, colors.on_strip_tag, colors.strip_tag) + TAG_GAP;
    }
}

/// A type's columns: label rooms and the right values' start.
#[derive(Debug)]
struct Columns {
    left: i32,
    right: i32,
    slot: i32,
}

impl Columns {
    /// Labels shorten, the wider first, until the widest values fit.
    fn of(cells: &[(&CardPlace, &TableCell)]) -> Self {
        let side = |column| cells.iter().filter(move |(place, _)| place.column == column).map(|(_, cell)| *cell);
        let labels = |column| side(column).map(label_width).max().unwrap_or(0);
        let widest = |cell: &TableCell| Text::Compact.width(&cell.widest);
        let right_values = side(Column::Right).map(widest).max().unwrap_or(0);
        let left_values = side(Column::Left).map(widest).max().unwrap_or(0);
        let room = CONTENT_RIGHT - CONTENT_LEFT - COLUMN_GAP - 2 * PAIR_GAP - right_values - left_values;
        let (left, right) = (labels(Column::Left), labels(Column::Right));
        // The longest a label may stay for both to fit.
        let most = (room / 2..=left.max(right)).rev().find(|most| left.min(*most) + right.min(*most) <= room);
        let most = most.unwrap_or(room / 2).max(LABEL_LEAST);
        Self { left: left.min(most), right: right.min(most), slot: CONTENT_RIGHT - right_values }
    }

    fn value_left(&self) -> i32 {
        CONTENT_LEFT + self.left + PAIR_GAP
    }

    /// Where a left value ends, before the right labels.
    fn left_end(&self) -> i32 {
        self.slot - PAIR_GAP - self.right - COLUMN_GAP
    }
}

/// The cells the type's places name, with their places.
fn placed(title_detail: &TitleDetail) -> Vec<(&'static CardPlace, &TableCell)> {
    let cell = |place: &CardPlace| title_detail.cells.iter().find(|cell| cell.attribute == place.attribute);
    title_detail.card.places().filter_map(|place| Some((place, cell(place)?))).collect()
}

/// The table: each placed attribute in its row and column.
fn table(canvas: &mut Canvas, title_detail: &TitleDetail) {
    let cells = placed(title_detail);
    let columns = Columns::of(&cells);
    for (place, cell) in cells {
        let y = TABLE_TOP + (place.row - 1) * LINE_HEIGHT;
        let base = middle_baseline(Text::Compact, y, LINE_HEIGHT);
        match place.column {
            Column::Left => {
                label_at(canvas, cell, (CONTENT_LEFT, base, columns.left));
                let at = columns.value_left();
                cell_value(canvas, &cell.value, (at, y, columns.left_end() - at));
            }
            Column::Right => {
                label_to(canvas, cell, (columns.slot - PAIR_GAP, base, columns.right));
                cell_value(canvas, &cell.value, (columns.slot, y, CONTENT_RIGHT - columns.slot));
            }
        }
    }
}

impl Page for TitlePanel {
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        let name =
            self.item.as_ref().map_or(language.text(Label::HeadTitles), |title_detail| title_detail.name.as_str());
        let position = if self.item.is_some() { self.position.as_str() } else { "" };
        let under = self.item.as_ref().map_or("", |title_detail| title_detail.description.as_str());
        let header = Header::new(name, position).until(search::header_end(true)).fit(Fit::Wrap).under(under);
        Shape::new(header, pads(self, language))
    }

    /// The pills and the title's card, then the filters' chips.
    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        panel(canvas, CARD);
        if let Some(title_detail) = &self.item {
            strip(canvas, title_detail);
            table(canvas, title_detail);
        }
        chips(canvas.language, self.shift).draw(canvas, Some(self.filter.index()));
        search::control(canvas, self.is_searched);
    }

    /// A chip between the card and the controls.
    fn touch(&self, language: Language, x: i32, y: i32) -> Option<Touch> {
        let chip = || chips(language, self.shift).hit((CARD.bottom(), ROW_TOP), x, y);
        search::touch(x, y).or_else(chip)
    }
}

#[cfg(test)]
mod tests;
