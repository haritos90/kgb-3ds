//! The file list on the top screen.

use std::borrow::Cow;

use super::SizeParts;
use super::bar;
use super::card::icon_frame;
use super::ink;
use super::measure::{
    DOT_RADIUS, LIST_RIGHT, LIST_ROW_HEIGHT, LIST_TOP, LIST_TRACK, MARGIN, MARK_SIDE, ROW_ICON, STRIP, STRIP_TEXT,
    STRIP_TITLE_LEFT, STROKE, TEXT_GAP, TIGHT_GAP,
};
use super::parts::{Rect, rect, used};
use super::search;
use super::select::{self, Band};
use super::top_list::{backdrop, changed_rows, empty, row_area};
use super::writing::{clip, middle_baseline, put, put_right};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::{Label, Locale};
use crate::model::{FileEntry, FileKind, FileList, Focus, Tone};
use crate::palette::Palette;
use crate::text::Text;

pub const FILE_LIST_ROWS: usize = 8;

/// The storage line under the strip's text.
const STORAGE_LINE: Rect = rect(MARGIN, 43, STRIP_TEXT.w, bar::RULE);
/// Where a row's icon and name start.
const ICON_LEFT: i32 = 27;
const NAME_LEFT: i32 = 48;
/// A file's name to its size or date.
const ROW_GAP: i32 = 7;
/// The size and date columns, and the gap before dates.
const SIZE_COLUMN_WIDTH: i32 = 60;
/// Right-column room for counts when no date column shows.
const META_COLUMN_WIDE: i32 = 100;
const DATE_COLUMN_WIDTH: i32 = 140;
const DATE_GAP: i32 = 10;
/// Fixed places at the right of the strip.
const FREE_WIDTH: i32 = 76;
const SUMMARY_WIDTH: i32 = 114;
const SUMMARY_BUSY_WIDTH: i32 = 166;
const BUSY_CRUMB_MIN: i32 = 96;
/// Storage rows have no tick, so they start further left.
const STORAGE_ICON_LEFT: i32 = MARGIN;
const STORAGE_NAME_LEFT: i32 = 29;
const STORAGE_ROOM_WIDTH: i32 = 200;
/// Room in the folder trail: the last folder, then others.
const LAST_CRUMB_ROOM: i32 = 200;
const CRUMB_ROOM: i32 = 110;
/// A chevron between folders, with a gap at either side.
const CRUMB_STEP: i32 = TEXT_GAP + MARK_SIDE + TEXT_GAP;
const TICK_RADIUS: i32 = 3;

pub(super) fn file_ink(colors: &Palette, kind: FileKind) -> u32 {
    match kind {
        FileKind::Folder | FileKind::Card | FileKind::Artist => colors.folder_kind,
        FileKind::Several | FileKind::Playing | FileKind::NewPlaylist => colors.accent,
        FileKind::Package => colors.package_kind,
        FileKind::Archive => colors.archive_kind,
        FileKind::GameCard => colors.game_card_kind,
        FileKind::Picture => colors.picture_kind,
        FileKind::Text => colors.text,
        FileKind::Other => colors.muted_text,
        FileKind::Nand => colors.nand,
        FileKind::Audio | FileKind::Album | FileKind::Playlist => colors.audio_kind,
        FileKind::Favorite => colors.warning,
    }
}

/// A kind's icon, `size` pixels square.
pub(super) fn file_icon(canvas: &mut Canvas, x: i32, y: i32, size: i32, kind: FileKind) {
    let shape = match kind {
        FileKind::Folder => ink::FOLDER,
        FileKind::Package => ink::PACKAGE,
        FileKind::Archive => ink::ARCHIVE,
        FileKind::Picture => ink::PICTURE,
        FileKind::Text | FileKind::Other => ink::FILE,
        FileKind::Several => ink::SEVERAL,
        FileKind::Card | FileKind::Nand => ink::CARD,
        FileKind::GameCard => ink::GAME_CARD,
        FileKind::Audio => ink::NOTES,
        FileKind::Playing => ink::PLAYING,
        FileKind::Artist => ink::ARTIST,
        FileKind::Album => ink::ALBUM,
        FileKind::Playlist => ink::PLAYLIST,
        FileKind::Favorite => ink::STAR,
        FileKind::NewPlaylist => ink::PLUS,
    };
    ink::icon(canvas, shape, x, y, size, file_ink(canvas.palette, kind));
}

/// A kind's icon, `size` square, centred in its frame.
pub(super) fn kind_frame(canvas: &mut Canvas, rect: Rect, radius: i32, (size, kind): (i32, FileKind)) {
    icon_frame(canvas, rect, radius, canvas.palette.frame);
    file_icon(canvas, rect.x + (rect.w - size) / 2, rect.y + (rect.h - size) / 2, size, kind);
}

/// A size in three digits.
pub(super) fn short(n: u64, locale: Locale) -> String {
    let parts = SizeParts::of(n);
    parts.text(&if parts.is_wide() { parts.whole(locale.marks) } else { parts.number(locale.marks) }, locale.language)
}

/// The folder trail in `area`; leading folders give way.
pub(super) fn crumbs(canvas: &mut Canvas, all: &[String], area: Rect) {
    let colors = canvas.palette;
    let last = all.len().saturating_sub(1);
    let all: Vec<Cow<str>> = all
        .iter()
        .enumerate()
        .map(|(i, text)| {
            clip(Text::Value, text, if i == last { area.w.min(LAST_CRUMB_ROOM) } else { CRUMB_ROOM }, Cut::End)
        })
        .collect();
    let width = |from: usize| -> i32 {
        let lead = if from > 0 { Text::Value.width("…") + CRUMB_STEP } else { 0 };
        lead + all[from..].iter().map(|text| Text::Value.width(text)).sum::<i32>() + CRUMB_STEP * (last - from) as i32
    };
    let mut from = 0;
    while from < last && area.x + width(from) > area.right() {
        from += 1;
    }
    let base = middle_baseline(Text::Value, area.y, area.h);
    let mut x = area.x;
    let lead = (from > 0).then_some("…");
    for (i, text) in lead.into_iter().chain(all[from..].iter().map(AsRef::as_ref)).enumerate() {
        if i > 0 {
            ink::icon(canvas, ink::NEXT, x + TEXT_GAP, area.y + (area.h - MARK_SIDE) / 2, MARK_SIDE, colors.muted_text);
            x += CRUMB_STEP;
        }
        x = put(canvas, Text::Value, x, base, area.right() - x, text);
    }
}

/// A mark-sized box; ticked in `fill` and `ink` when `is_on`.
pub(super) fn tick_box(canvas: &mut Canvas, x: i32, y: i32, is_on: bool, (fill, ink): (u32, u32)) {
    let colors = canvas.palette;
    if is_on {
        canvas.round_rect(x, y, MARK_SIDE, MARK_SIDE, TICK_RADIUS, fill);
        ink::stamp(canvas, ink::CHECK, MARK_SIDE, STROKE, x, y, ink);
    } else {
        ink::stamp(canvas, ink::BOX, MARK_SIDE, STROKE, x, y, colors.muted_text);
    }
}

/// Where the folder is, what it holds, and the card.
fn strip(canvas: &mut Canvas, file_list: &FileList) {
    let colors = canvas.palette;
    canvas.rect(STRIP.x, STRIP.y, STRIP.w, STRIP.h, colors.bar);
    let text = STRIP_TEXT;
    ink::icon(canvas, ink::FOLDER, text.x, text.y + (text.h - ROW_ICON) / 2, ROW_ICON, colors.accent);
    let base = middle_baseline(Text::Detail, text.y, text.h);
    let slot = search::room(&file_list.search, FREE_WIDTH);
    if let Some(card) = file_list.storage {
        if file_list.search.is_empty() {
            let free = canvas.language.fill(Label::FilesFree, &[&short(card.free, canvas.locale())]);
            put_right(canvas, Text::Detail, text.right(), base, FREE_WIDTH, &free);
        }
        bar::progress(canvas, STORAGE_LINE, used(card.free, card.total), colors.progress);
    }
    if !file_list.search.is_empty() {
        search::chip(canvas, &file_list.search, file_list.focus);
    }
    let summary_right = text.right() - slot - TEXT_GAP;
    // What the touch screen acts on takes the target's colour.
    let is_target =
        file_list.focus == Focus::List || (file_list.focus == Focus::Item && file_list.summary_tone == Tone::Accent);
    let ink = if is_target { colors.target } else { colors.tone(file_list.summary_tone) };
    let left = text.x + STRIP_TITLE_LEFT;
    let summary_max = if file_list.is_busy {
        (summary_right - left - BUSY_CRUMB_MIN).clamp(SUMMARY_WIDTH, SUMMARY_BUSY_WIDTH)
    } else {
        SUMMARY_WIDTH
    };
    let summary_left = put_right(canvas, Text::Detail.inked(ink), summary_right, base, summary_max, &file_list.summary);
    let mut right = summary_right - SUMMARY_WIDTH - TEXT_GAP;
    if file_list.is_busy {
        let side = 2 * DOT_RADIUS;
        let dot_x = summary_left - TIGHT_GAP - side;
        let dot_y = text.y + (text.h - side) / 2;
        canvas.round_rect(dot_x, dot_y, side, side, DOT_RADIUS, colors.accent);
        right = right.min(dot_x - TEXT_GAP);
    }
    crumbs(canvas, &file_list.crumbs, rect(left, text.y, (right - left).max(0), text.h));
}

/// Where the date column starts and ends.
#[derive(Clone, Copy)]
struct Dates {
    left: i32,
    right: i32,
}

/// A storage row has no tick.
fn storage_row(canvas: &mut Canvas, y: i32, entry: &FileEntry) {
    file_icon(canvas, STORAGE_ICON_LEFT, y + (LIST_ROW_HEIGHT - ROW_ICON) / 2, ROW_ICON, entry.kind);
    let base = middle_baseline(Text::Detail, y, LIST_ROW_HEIGHT);
    let left = put_right(canvas, Text::Caption, LIST_RIGHT, base, STORAGE_ROOM_WIDTH, &entry.meta);
    let name = clip(Text::Body, &entry.name, left - ROW_GAP - STORAGE_NAME_LEFT, Cut::Middle);
    canvas.text(Text::Body, STORAGE_NAME_LEFT, middle_baseline(Text::Body, y, LIST_ROW_HEIGHT), &name);
}

/// One row; `tick` colours its box, when it has one.
fn row(canvas: &mut Canvas, y: i32, entry: &FileEntry, dates: Dates, tick: Option<(u32, u32)>) {
    if matches!(entry.kind, FileKind::Card | FileKind::Nand | FileKind::GameCard) {
        return storage_row(canvas, y, entry);
    }
    if let Some(on) = tick {
        tick_box(canvas, MARGIN, y + (LIST_ROW_HEIGHT - MARK_SIDE) / 2, entry.is_marked, on);
    } else if entry.is_marked {
        let star_y = y + (LIST_ROW_HEIGHT - MARK_SIDE) / 2;
        ink::icon(canvas, ink::STAR, MARGIN, star_y, MARK_SIDE, canvas.palette.warning);
    }
    file_icon(canvas, ICON_LEFT, y + (LIST_ROW_HEIGHT - ROW_ICON) / 2, ROW_ICON, entry.kind);
    let base = middle_baseline(Text::Detail, y, LIST_ROW_HEIGHT);
    let mut right = LIST_RIGHT;
    if !entry.meta.is_empty() {
        let meta_width = if dates.left < dates.right { SIZE_COLUMN_WIDTH } else { META_COLUMN_WIDE };
        right = put_right(canvas, Text::Caption, LIST_RIGHT, base, meta_width, &entry.meta) - ROW_GAP;
    }
    if !entry.date.is_empty() {
        put_right(canvas, Text::Caption, dates.right, base, DATE_COLUMN_WIDTH, &entry.date);
        right = dates.left - DATE_GAP;
    }
    let name = clip(Text::Body, &entry.name, right - NAME_LEFT, Cut::Middle);
    canvas.text(Text::Body, NAME_LEFT, middle_baseline(Text::Body, y, LIST_ROW_HEIGHT), &name);
}

/// Marked rows, else the cursor row, take the tint.
fn band(file_list: &FileList, i: usize, entry: &FileEntry) -> Option<Band> {
    let is_cursor = file_list.rows.cursor == Some(i);
    let marked = file_list.has_ticks && file_list.rows.rows.iter().any(|row| row.is_marked);
    match (file_list.focus, marked) {
        (Focus::Item, true) if entry.is_marked => Some(Band::Tint),
        (Focus::Item, false) if is_cursor => Some(Band::Tint),
        (Focus::List, _) => is_cursor.then_some(Band::Tint),
        _ => is_cursor.then_some(Band::Raised),
    }
}

/// Rows of `after` drawn alone; none when more changed.
pub(super) fn changed_files(before: &FileList, after: &FileList) -> Option<Vec<Rect>> {
    let is_marked =
        |file_list: &FileList| file_list.has_ticks && file_list.rows.rows.iter().any(|entry| entry.is_marked);
    let is_same_strip =
        (&before.crumbs, &before.summary, before.summary_tone, before.is_busy, &before.storage, &before.search)
            == (&after.crumbs, &after.summary, after.summary_tone, after.is_busy, &after.storage, &after.search);
    // Dates line up by the widest; sizes move them.
    let is_same_column =
        before.rows.rows.iter().map(|entry| &entry.date).eq(after.rows.rows.iter().map(|entry| &entry.date))
            && before.rows.rows.iter().map(|entry| entry.meta.is_empty()).eq(after
                .rows
                .rows
                .iter()
                .map(|entry| entry.meta.is_empty()));
    let is_empty_busy_change =
        before.rows.rows.is_empty() && after.rows.rows.is_empty() && before.is_busy != after.is_busy;
    let is_same_body = before.focus == after.focus
        && before.has_ticks == after.has_ticks
        && is_marked(before) == is_marked(after)
        && is_same_column
        && !is_empty_busy_change;
    if !is_same_body {
        return None;
    }
    let mut areas = changed_rows(&before.rows, &after.rows, FILE_LIST_ROWS, |i| row_area(i, LIST_ROW_HEIGHT))?;
    if !is_same_strip {
        areas.push(STRIP);
    }
    Some(areas)
}

pub(super) fn list(canvas: &mut Canvas, file_list: &FileList) {
    strip(canvas, file_list);
    let shown = &file_list.rows.rows[..file_list.rows.rows.len().min(FILE_LIST_ROWS)];
    backdrop(canvas, LIST_ROW_HEIGHT, FILE_LIST_ROWS, file_list.focus);
    if shown.is_empty() {
        let message = if !file_list.search.is_empty() {
            Label::EmptyNoMatch
        } else if file_list.is_busy {
            Label::EmptyLoading
        } else {
            Label::EmptyFolder
        };
        empty(canvas, LIST_ROW_HEIGHT, FILE_LIST_ROWS, canvas.label(message));
    }
    // Dates line up beside a column of sizes.
    let has_sizes = shown.iter().any(|entry| !entry.meta.is_empty());
    let right = if has_sizes { LIST_RIGHT - SIZE_COLUMN_WIDTH - DATE_GAP } else { LIST_RIGHT };
    let widest = shown.iter().map(|entry| Text::Detail.width(&entry.date)).max().unwrap_or(0);
    let dates = Dates { left: right - widest.min(DATE_COLUMN_WIDTH), right };
    for (i, entry) in shown.iter().enumerate() {
        let y = LIST_TOP + i as i32 * LIST_ROW_HEIGHT;
        let band = band(file_list, i, entry);
        let colors = canvas.palette;
        let tick = if matches!(band, Some(Band::Tint)) {
            (colors.target, colors.on_target)
        } else {
            (colors.chosen, colors.on_chosen)
        };
        let tick = file_list.has_ticks.then_some(tick);
        select::band(canvas, (y, LIST_ROW_HEIGHT), band, |canvas| row(canvas, y, entry, dates, tick));
    }
    bar::list_thumb(canvas, LIST_TRACK, shown.len(), &file_list.rows);
}
