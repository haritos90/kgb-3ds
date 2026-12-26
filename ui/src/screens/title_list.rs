//! The title list on the top screen.

use super::bar;
use super::card::icon_frame;
use super::heading;
use super::ink;
use super::measure::{
    COLUMN_GAP, LIST_RIGHT, LIST_ROW_HEIGHT, LIST_TOP, LIST_TRACK, MARGIN, SMALL_RADIUS, STRIP, TIGHT_GAP,
};
use super::parts::{Rect, rect};
use super::search;
use super::select::{self, Band};
use super::thumb::shrink;
use super::title_panel::part_ink;
use super::top_list::{Note, Pill, Pills, backdrop, changed_rows, empty, pill_run, strip};
use super::writing::{clip, middle_baseline, put, put_mid, put_right};
use super::{TITLE_LIST_ROWS, TOP, widest_size};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::{Label, Locale};
use crate::model::{Badge, Focus, Icon, Part, TitleFilter, TitleLine, TitleList, TitleRow, Tone};
use crate::text::Text;

/// A section's name and count sit lower than a row.
pub(super) const SECTION_HEIGHT: i32 = 15;
pub(super) const ICON_SIDE: i32 = 18;
/// The gamepad a row without an icon shows.
const PLACEHOLDER_SIDE: i32 = 14;
const ICON_LEFT: i32 = MARGIN;
/// Where the letters for game, update and DLC sit.
const PARTS_LEFT: i32 = 31;
const PART_PITCH: i32 = 10;
const PART_LETTERS: [Label; 3] = [Label::PartGame, Label::PartUpdate, Label::PartDlc];
/// A homebrew's form starts where the base letter does.
const FORM_LEFT: i32 = 32;
const NAME_LEFT: i32 = 66;
/// Where a name starts without the parts column.
const BARE_NAME_LEFT: i32 = ICON_LEFT + ICON_SIDE + COLUMN_GAP;
/// Room of a section's count, such as "999 items".
const COUNT_WIDTH: i32 = 90;
const DETAIL_WIDTH: i32 = 76;
/// Room of the words before a version not read.
const RECORD_WIDTH: i32 = 80;

/// Where the value columns end, the same on every row.
#[derive(Clone, Copy)]
struct Columns {
    /// Regions, versions and dates end here.
    detail: i32,
    /// The widest size's room, ending at the list's right.
    size: i32,
}

impl Columns {
    /// Sizes keep the widest's room while any row shows one.
    fn of(canvas: &Canvas, shown: &[TitleLine]) -> Columns {
        let has_sizes = shown.iter().any(|line| matches!(line, TitleLine::Title(row) if !row.size.is_empty()));
        let size = widest_size(canvas.locale());
        Columns { detail: if has_sizes { LIST_RIGHT - size - COLUMN_GAP } else { LIST_RIGHT }, size }
    }
}

/// A square icon as a row draws it.
pub fn list_icon(icon: &[u16]) -> Option<Icon> {
    shrink(icon, icon.len().isqrt(), ICON_SIDE as usize).map(Icon::from)
}

/// The icon, a gamepad without one, a frame while read.
pub(super) fn icon(canvas: &mut Canvas, (x, y): (i32, i32), icon: Option<&Icon>, is_selected: bool) {
    let colors = canvas.palette;
    if let Some(pixels) = icon.filter(|pixels| pixels.len() == (ICON_SIDE * ICON_SIDE) as usize) {
        canvas.blit(x, y, ICON_SIDE, pixels);
    } else {
        let fill = if is_selected { colors.selected_tag } else { colors.tag };
        // Its own face keeps its inks on a lit row.
        canvas.own_inks(|canvas| {
            icon_frame(canvas, rect(x, y, ICON_SIDE, ICON_SIDE), SMALL_RADIUS, fill);
            if icon.is_none() {
                let inset = (ICON_SIDE - PLACEHOLDER_SIDE) / 2;
                ink::icon(canvas, ink::PAD, x + inset, y + inset, PLACEHOLDER_SIDE, colors.muted_text);
            }
        });
    }
}

/// B, U and D in colour, or the homebrew's form.
fn badge(canvas: &mut Canvas, y: i32, badge: &Badge) {
    let colors = canvas.palette;
    let parts = match badge {
        Badge::Parts(parts) => parts,
        Badge::Form(form) => {
            let room = NAME_LEFT - COLUMN_GAP - FORM_LEFT;
            put(canvas, Text::Tiny, FORM_LEFT, middle_baseline(Text::Tiny, y, LIST_ROW_HEIGHT), room, form);
            return;
        }
    };
    for (i, (part, letter)) in parts.iter().zip(PART_LETTERS).enumerate() {
        let ink = match part {
            Part::Absent => continue,
            shown => part_ink(colors, *shown),
        };
        put_mid(
            canvas,
            Text::Compact.inked(ink),
            rect(PARTS_LEFT + i as i32 * PART_PITCH, y, PART_PITCH, LIST_ROW_HEIGHT),
            canvas.label(letter),
        );
    }
}

/// How many rows a section holds, such as "35 items".
pub(super) fn items(count: usize, locale: Locale) -> String {
    locale.counted(Label::CountItems, count)
}

/// A section's name, and its count where the sizes end.
pub(super) fn section(canvas: &mut Canvas, y: i32, name: &str, count: usize) {
    let place = rect(ICON_LEFT, y, LIST_RIGHT - ICON_LEFT, SECTION_HEIGHT);
    heading::noted(canvas, (place, COUNT_WIDTH), name, &items(count, canvas.locale()));
}

fn title(canvas: &mut Canvas, y: i32, row: &TitleRow, selected_with: Option<Focus>, at: Columns) {
    let band = selected_with.map(|focus| if focus == Focus::None { Band::Raised } else { Band::Tint });
    select::band(canvas, (y, LIST_ROW_HEIGHT), band, |canvas| title_row(canvas, y, row, selected_with, at));
}

fn title_row(canvas: &mut Canvas, y: i32, row: &TitleRow, selected_with: Option<Focus>, at: Columns) {
    let colors = canvas.palette;
    let icon_top = y + (LIST_ROW_HEIGHT - ICON_SIDE) / 2;
    icon(canvas, (ICON_LEFT, icon_top), row.icon.as_ref(), selected_with.is_some());
    if let Some(shown) = &row.badge {
        badge(canvas, y, shown);
    }
    let base = middle_baseline(Text::Caption, y, LIST_ROW_HEIGHT);
    let left = if row.badge.is_some() { NAME_LEFT } else { BARE_NAME_LEFT };
    if let Some(doing) = &row.doing {
        // Its size and version change: the words take both places.
        let pen = Text::Detail.inked(colors.tone(doing.tone));
        let right = put_right(canvas, pen, LIST_RIGHT, base, DETAIL_WIDTH + COLUMN_GAP + at.size, &doing.text);
        return name(canvas, y, &row.name, (left, right));
    }
    let size_left = put_right(canvas, Text::Caption, LIST_RIGHT, base, at.size, &row.size);
    let detail_ink = Text::Detail.inked(colors.tone(row.tone));
    let mut detail_left = put_right(canvas, detail_ink, at.detail, base, DETAIL_WIDTH, &row.detail);
    if row.is_recorded && !row.detail.is_empty() {
        let mark = canvas.label(Label::ReleaseRecorded);
        detail_left = put_right(canvas, Text::Caption, detail_left - TIGHT_GAP, base, RECORD_WIDTH, mark);
    }
    // The name takes the room up to the nearest value.
    let right = match (row.detail.is_empty(), row.size.is_empty()) {
        (false, _) => detail_left,
        (true, false) => size_left,
        (true, true) => LIST_RIGHT,
    };
    name(canvas, y, &row.name, (left, right));
}

/// A title's name between `left` and the nearest value.
fn name(canvas: &mut Canvas, y: i32, name: &str, (left, right): (i32, i32)) {
    let name = clip(Text::Body, name, right - COLUMN_GAP - left, Cut::Middle);
    canvas.text(Text::Body, left, middle_baseline(Text::Body, y, LIST_ROW_HEIGHT), &name);
}

/// A filter's pill, with how many titles it shows.
pub(super) fn pill_label(filter: TitleFilter) -> Label {
    match filter {
        TitleFilter::All => Label::PillAll,
        TitleFilter::Games => Label::PillGames,
        TitleFilter::DsGames => Label::PillDsGames,
        TitleFilter::GbaGames => Label::PillGbaGames,
        TitleFilter::RetroGames => Label::PillRetroGames,
        TitleFilter::System => Label::PillSystem,
        TitleFilter::Homebrew => Label::PillHomebrew,
    }
}

/// Each filter's pill with how many titles it shows.
fn pill_labels(locale: Locale, counts: &[usize; TitleFilter::ALL.len()]) -> Vec<String> {
    let label = |(filter, count): (TitleFilter, &usize)| {
        locale.language.fill(pill_label(filter), &[&locale.marks.count(*count as u64)])
    };
    TitleFilter::ALL.into_iter().zip(counts).map(label).collect()
}

/// Room at the strip's right for a search or `summary`.
fn note_room(locale: Locale, (search, summary): (&str, &str)) -> i32 {
    search::room(search, widest_size(locale).max(Text::Detail.width(summary)))
}

/// Where the strip's pills rest beside `note`, moved from `shift`.
pub fn title_pills_rest(
    locale: Locale,
    counts: &[usize; TitleFilter::ALL.len()],
    filter: TitleFilter,
    note: (&str, &str),
    shift: i32,
) -> i32 {
    let labels = pill_labels(locale, counts);
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let slot = note_room(locale, note);
    pill_run(locale.language.text(Label::StripTitles), &labels, slot).rest(filter.index(), shift)
}

/// Where each shown line lies: sections are shorter.
fn line_areas(title_list: &TitleList) -> Vec<Rect> {
    let heights = title_list.rows.rows.iter().take(TITLE_LIST_ROWS).map(|line| match line {
        TitleLine::Section { .. } => SECTION_HEIGHT,
        TitleLine::Title(_) => LIST_ROW_HEIGHT,
    });
    let tops = heights.clone().scan(LIST_TOP, |y, h| Some(std::mem::replace(y, *y + h)));
    tops.zip(heights).map(|(y, h)| rect(0, y, TOP.0, h)).collect()
}

/// Lines of `after` drawn alone; none when more changed.
pub(super) fn changed_titles(before: &TitleList, after: &TitleList) -> Option<Vec<Rect>> {
    let is_same_frame = (&before.summary, &before.empty, &before.search, before.filter, before.focus, before.counts)
        == (&after.summary, &after.empty, &after.search, after.filter, after.focus, after.counts);
    // A slide alone draws the strip again.
    if is_same_frame && before.shift != after.shift && before.rows == after.rows {
        return Some(vec![STRIP]);
    }
    let is_section = |line: &TitleLine| matches!(line, TitleLine::Section { .. });
    let is_same_shape = before.rows.rows.iter().map(is_section).eq(after.rows.rows.iter().map(is_section));
    let areas = line_areas(after);
    let lines = || changed_rows(&before.rows, &after.rows, TITLE_LIST_ROWS, |i| areas[i]);
    (is_same_frame && before.shift == after.shift && is_same_shape).then(lines)?
}

pub(super) fn draw(canvas: &mut Canvas, title_list: &TitleList) {
    let labels = pill_labels(canvas.locale(), &title_list.counts);
    let pills: Vec<Pill> = labels
        .iter()
        .zip(TitleFilter::ALL)
        .map(|(label, filter)| Pill { label, is_on: filter == title_list.filter })
        .collect();
    let slot = note_room(canvas.locale(), (&title_list.search, &title_list.summary));
    let note = Note { text: &title_list.summary, tone: Tone::Muted, slot, search: &title_list.search };
    strip(
        canvas,
        ink::TITLES,
        canvas.label(Label::StripTitles),
        &Pills { list: &pills, shift: title_list.shift },
        &note,
        title_list.focus,
    );
    let shown = &title_list.rows.rows[..title_list.rows.rows.len().min(TITLE_LIST_ROWS)];
    backdrop(canvas, LIST_ROW_HEIGHT, TITLE_LIST_ROWS, title_list.focus);
    if shown.is_empty() {
        empty(canvas, LIST_ROW_HEIGHT, TITLE_LIST_ROWS, &title_list.empty);
    }
    let at = Columns::of(canvas, shown);
    let mut y = LIST_TOP;
    for (i, line) in shown.iter().enumerate() {
        y += match line {
            TitleLine::Section { name, count } => {
                section(canvas, y, name, *count);
                SECTION_HEIGHT
            }
            TitleLine::Title(row) => {
                title(canvas, y, row, (title_list.rows.cursor == Some(i)).then_some(title_list.focus), at);
                LIST_ROW_HEIGHT
            }
        };
    }
    bar::list_thumb(canvas, LIST_TRACK, shown.len(), &title_list.rows);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Language;

    #[test]
    fn a_section_counts_its_items_in_words() {
        let locale = Language::DEFAULT.locale();
        assert_eq!(items(35, locale), "35 items");
        assert_eq!(items(1, locale), "1 item");
        assert_eq!(items(0, locale), "0 items");
        assert_eq!(items(1240, locale), "1,240 items");
    }

    #[test]
    fn every_date_format_fits_the_detail_column() {
        for date in crate::every_date::all() {
            assert!(Text::Caption.width(&date) <= DETAIL_WIDTH, "{date}");
        }
    }
}
