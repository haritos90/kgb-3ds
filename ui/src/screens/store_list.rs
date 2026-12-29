//! A Store section's rows on the top screen.

use std::borrow::Cow;

use super::STORE_LIST_ROWS;
use super::bar;
use super::ink;
use super::measure::{
    COLUMN_GAP, DOT_RADIUS, LIST_RIGHT, LIST_ROW_HEIGHT, LIST_TOP, LIST_TRACK, MARGIN, MARK_SIDE, STRIP, STROKE,
    TIGHT_GAP,
};
use super::parts::Rect;
use super::pill::{self, TAG_HEIGHT};
use super::search;
use super::select::{self, Band};
use super::store_card::standing_tone;
use super::store_panel::chip_label;
use super::title_list::{self, ICON_SIDE};
use super::top_list::{Note, Pill, Pills, backdrop, changed_rows, empty, pill_run, row_area, strip};
use super::writing::{clip, middle_baseline, path_ending, put_right};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::{Label, Locale};
use crate::model::{AddedList, Focus, Standing, StoreCheck, StoreFilter, StoreList, StoreRow, StoreSection, Tone};
use crate::text::Text;

const NAME_LEFT: i32 = MARGIN + MARK_SIDE + COLUMN_GAP;
/// The most room a game's publisher takes.
const DETAIL_ROOM: i32 = 150;
/// An app's day or stars, one column on every row.
const FACT_ROOM: i32 = 72;
/// Its version, left of them.
const VERSION_ROOM: i32 = 64;
/// A game's region, right of its detail.
const REGION_ROOM: i32 = 26;
/// The strip's note, wide enough for the sort.
const NOTE_ROOM: i32 = 76;
/// The most room an added store's name takes.
const STORE_ROOM: i32 = 110;

fn pill_label(filter: StoreFilter) -> Label {
    match filter {
        StoreFilter::All => Label::PillAll,
        StoreFilter::Installed => Label::PillInstalled,
        StoreFilter::Updates => Label::PillUpdates,
        StoreFilter::New => Label::PillNew,
        StoreFilter::Essentials => Label::PillEssentials,
        StoreFilter::NotInstalled => Label::PillNotInstalled,
        StoreFilter::PlayLater => Label::PillPlayLater,
    }
}

/// Each filter's pill: its name, and its rows once counted.
#[optimize(size)]
fn pill_labels(locale: Locale, filters: &[StoreFilter], counts: &[usize]) -> Vec<String> {
    let label = |(i, filter): (usize, &StoreFilter)| match counts.get(i) {
        Some(count) => locale.language.fill(pill_label(*filter), &[&locale.marks.count(*count as u64)]),
        None => locale.language.text(chip_label(*filter)).to_string(),
    };
    filters.iter().enumerate().map(label).collect()
}

/// Each dynamic shelf's pill: its name, and rows once counted.
#[optimize(size)]
fn shelf_pill_labels(locale: Locale, shelves: &[String], counts: &[usize]) -> Vec<String> {
    shelves
        .iter()
        .enumerate()
        .map(|(i, name)| match counts.get(i) {
            Some(count) => locale.language.fill(Label::PillNamed, &[name, &locale.marks.count(*count as u64)]),
            None => name.clone(),
        })
        .collect()
}

/// The note's slot: a search's chip, or the sort.
fn note_slot(search: &str) -> i32 {
    search::room(search, NOTE_ROOM)
}

/// Where the strip's pills rest for `filter`, moved from `shift`.
pub fn store_pills_rest(
    locale: Locale,
    (section, filter): (StoreSection, StoreFilter),
    counts: &[usize],
    search: &str,
    shift: i32,
) -> i32 {
    let title = locale.language.text(section.label());
    rest(locale, (title, StoreFilter::of(section), filter), counts, search, shift)
}

/// Where the strip's pills rest under custom `title`.
pub fn store_titled_pills_rest(
    locale: Locale,
    title: &str,
    filter: StoreFilter,
    counts: &[usize],
    search: &str,
    shift: i32,
) -> i32 {
    rest(locale, (&store_title(title), StoreFilter::of(StoreSection::Games), filter), counts, search, shift)
}

/// Where dynamic shelf pills rest for shelf `at`.
#[optimize(size)]
pub fn store_shelf_pills_rest(
    locale: Locale,
    title: &str,
    shelves: &[String],
    at: usize,
    counts: &[usize],
    search: &str,
    shift: i32,
) -> i32 {
    let labels = shelf_pill_labels(locale, shelves, counts);
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    pill_run(&store_title(title), &labels, note_slot(search)).rest(at, shift)
}

/// Where the pills under the name `store` rest.
pub fn added_pills_rest(
    locale: Locale,
    (store, filter): (&str, StoreFilter),
    counts: &[usize],
    search: &str,
    shift: i32,
) -> i32 {
    rest(locale, (&store_title(store), StoreFilter::ADDED, filter), counts, search, shift)
}

fn rest(
    locale: Locale,
    (title, filters, filter): (&str, &[StoreFilter], StoreFilter),
    counts: &[usize],
    search: &str,
    shift: i32,
) -> i32 {
    let labels = pill_labels(locale, filters, counts);
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let at = filters.iter().position(|each| *each == filter).unwrap_or_default();
    pill_run(title, &labels, note_slot(search)).rest(at, shift)
}

/// An added store's name as the strip shows it.
fn store_title(name: &str) -> Cow<'_, str> {
    clip(Text::Value, name, STORE_ROOM, Cut::End)
}

/// The check's state over kept rows, else search or sort.
fn note<'a>(canvas: &Canvas, list: &'a StoreList) -> Note<'a> {
    let slot = note_slot(&list.search);
    let state = |label, tone| Note { text: canvas.label(label), tone, slot, search: "" };
    // Native Play later keeps its games without a table.
    let is_kept = list.has_table || (list.filter == StoreFilter::PlayLater && list.shelves.is_empty());
    match list.check {
        StoreCheck::Checking if is_kept => state(Label::StoreChecking, Tone::Muted),
        StoreCheck::Failed if is_kept => state(Label::StoreCheckFailed, Tone::Warn),
        StoreCheck::Offline if is_kept => state(Label::StoreOffline, Tone::Warn),
        StoreCheck::Unread if is_kept => state(Label::StoreReadFailed, Tone::Warn),
        _ => Note { text: &list.summary, tone: Tone::Muted, slot, search: &list.search },
    }
}

/// What an empty list says: no match, else why.
fn empty_label(list: &StoreList) -> Label {
    let is_whole = list.filter == StoreFilter::All && list.search.is_empty() && !list.is_narrowed;
    let is_later = list.filter == StoreFilter::PlayLater;
    let no_match = match list.section {
        StoreSection::Homebrew if is_whole => Label::EmptyAddedStore,
        StoreSection::Homebrew => Label::EmptyNoApps,
        StoreSection::Games => Label::EmptyNoMatch,
    };
    let has_later_source = list.has_table || list.shelves.is_empty();
    match list.check {
        StoreCheck::Reading => Label::EmptyLoading,
        StoreCheck::Unread => Label::EmptyStoreUnread,
        StoreCheck::Unlisted => Label::StoreStandingUnknown,
        _ if is_later && has_later_source && list.search.is_empty() && !list.is_narrowed => Label::EmptyPlayLater,
        _ if (is_later && has_later_source) || list.has_table => no_match,
        StoreCheck::Current => no_match,
        StoreCheck::Never => Label::EmptyStoreNever,
        StoreCheck::NotDownloaded => Label::EmptyStoreNotDownloaded,
        StoreCheck::Offline => Label::EmptyStoreOffline,
        StoreCheck::Checking => Label::EmptyStoreChecking,
        StoreCheck::Failed => Label::EmptyStoreFailed,
    }
}

/// A standing's mark by shape and colour; installs, an arrow.
fn standing(canvas: &mut Canvas, x: i32, y: i32, row: &StoreRow) {
    let colors = canvas.palette;
    let (shape, ink) = match row.standing {
        _ if row.doing.is_some() => (ink::ARROW_DOWN, colors.accent),
        Standing::Absent | Standing::Unknown => return,
        Standing::New => return canvas.circle(x + MARK_SIDE / 2, y + MARK_SIDE / 2, DOT_RADIUS, colors.accent),
        Standing::Installed => (ink::CHECK, colors.tone(Tone::Good)),
        Standing::NoTitle | Standing::NoFiles => (ink::CROSS, colors.tone(Tone::Warn)),
        Standing::Update => (ink::UPDATE, colors.tone(Tone::Warn)),
        Standing::Listed | Standing::Missing => (ink::LATER, colors.accent),
    };
    ink::drawn(shape, MARK_SIDE, STROKE).paint(canvas, x, y, ink);
}

/// Which columns a list's rows have.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Columns {
    /// Icon, name, version and a fact.
    Apps,
    /// The same without icons: an added store has none.
    AddedApps,
    /// Name, platform, a fact and the region.
    Games,
}

/// A row's right columns; where the last of them starts.
#[optimize(size)]
fn facts(canvas: &mut Canvas, y: i32, columns: Columns, row: &StoreRow) -> i32 {
    let standing = || (canvas.label(row.standing.label()), standing_tone(row.standing));
    let doing = row.doing.as_ref().map(|doing| (doing.text.as_str(), doing.tone));
    if let Some((text, tone)) = doing.or_else(|| row.standing.is_told().then(standing)) {
        let pen = Text::Detail.inked(canvas.palette.tone(tone));
        let room = VERSION_ROOM + COLUMN_GAP + FACT_ROOM;
        return put_right(canvas, pen, LIST_RIGHT, middle_baseline(pen, y, LIST_ROW_HEIGHT), room, text) - COLUMN_GAP;
    }
    let base = middle_baseline(Text::Caption, y, LIST_ROW_HEIGHT);
    // A version to update to stands out, with its day.
    let is_newer = columns != Columns::Games && row.standing == Standing::Update;
    let pen = Text::Caption.inked(canvas.palette.tone(if is_newer { Tone::Good } else { Tone::Muted }));
    let put = |canvas: &mut Canvas, right, room, text: &str| match text {
        "" => right,
        text => put_right(canvas, pen, right, base, room, text) - COLUMN_GAP,
    };
    if columns == Columns::Games {
        put(canvas, LIST_RIGHT, REGION_ROOM, &row.region);
        let detail_right = LIST_RIGHT - REGION_ROOM - COLUMN_GAP;
        if row.is_starred && !row.detail.is_empty() {
            let room = DETAIL_ROOM - MARK_SIDE - TIGHT_GAP;
            let shown = clip(Text::Caption, &row.detail, room, Cut::End);
            let left = detail_right - Text::Caption.width(&shown) - TIGHT_GAP - MARK_SIDE;
            let muted = canvas.palette.muted_text;
            ink::icon(canvas, ink::STAR, left, y + (LIST_ROW_HEIGHT - MARK_SIDE) / 2, MARK_SIDE, muted);
            put_right(canvas, Text::Caption, detail_right, base, room, &shown);
            return left - COLUMN_GAP;
        }
        return put(canvas, detail_right, DETAIL_ROOM, &row.detail);
    }
    let left = LIST_RIGHT - Text::Caption.width(&row.detail).min(FACT_ROOM) - TIGHT_GAP - MARK_SIDE;
    if row.is_starred {
        let muted = canvas.palette.muted_text;
        ink::icon(canvas, ink::STAR, left, y + (LIST_ROW_HEIGHT - MARK_SIDE) / 2, MARK_SIDE, muted);
        put_right(canvas, Text::Caption, LIST_RIGHT, base, FACT_ROOM, &row.detail);
    } else {
        put(canvas, LIST_RIGHT, FACT_ROOM, &row.detail);
    }
    // Cut from its start: the number is at the end.
    let version = path_ending(pen, &row.version, VERSION_ROOM);
    put(canvas, LIST_RIGHT - FACT_ROOM - COLUMN_GAP, VERSION_ROOM, &version)
}

#[optimize(size)]
fn row(canvas: &mut Canvas, y: i32, (columns, row): (Columns, &StoreRow), selected_with: Option<Focus>) {
    let band = selected_with.map(|focus| if focus == Focus::None { Band::Raised } else { Band::Tint });
    select::band(canvas, (y, LIST_ROW_HEIGHT), band, |canvas| {
        standing(canvas, MARGIN, y + (LIST_ROW_HEIGHT - MARK_SIDE) / 2, row);
        let mut left = NAME_LEFT;
        if columns == Columns::Apps {
            let top = y + (LIST_ROW_HEIGHT - ICON_SIDE) / 2;
            title_list::icon(canvas, (left, top), row.icon.as_ref(), selected_with.is_some());
            left += ICON_SIDE + COLUMN_GAP;
        }
        let right = facts(canvas, y, columns, row);
        let tag = if columns == Columns::Games { &row.platform } else { &row.region };
        let tagged = if tag.is_empty() { 0 } else { pill::tag_w(tag) + COLUMN_GAP };
        let name = clip(Text::Body, &row.name, right - tagged - left, Cut::Middle);
        let end = canvas.text(Text::Body, left, middle_baseline(Text::Body, y, LIST_ROW_HEIGHT), &name);
        if tagged > 0 {
            let colors = canvas.palette;
            let fill = if selected_with.is_some() { colors.selected_tag } else { colors.tag };
            let top = y + (LIST_ROW_HEIGHT - TAG_HEIGHT) / 2;
            pill::tag(canvas, end + COLUMN_GAP, top, tag, colors.muted_text, fill);
        }
    });
}

/// Whether the strip and the backdrop show the same.
fn is_same_frame(before: &StoreList, after: &StoreList) -> bool {
    let frame = |list: &StoreList| {
        (list.section, list.check, list.has_table, list.is_narrowed, list.filter, list.shelf_at, list.focus)
    };
    frame(before) == frame(after)
        && (&before.title, &before.shelves, &before.summary, &before.search, &before.counts)
            == (&after.title, &after.shelves, &after.summary, &after.search, &after.counts)
}

/// Lines of `after` drawn alone; none when more changed.
pub(super) fn changed_store(before: &StoreList, after: &StoreList) -> Option<Vec<Rect>> {
    if !is_same_frame(before, after) {
        return None;
    }
    if before.shift == after.shift {
        return changed_rows(&before.rows, &after.rows, STORE_LIST_ROWS, |i| row_area(i, LIST_ROW_HEIGHT));
    }
    // A slide alone draws the strip again.
    (before.rows == after.rows).then(|| vec![STRIP])
}

pub(super) fn draw(canvas: &mut Canvas, list: &StoreList) {
    let columns = if list.section == StoreSection::Games { Columns::Games } else { Columns::Apps };
    let title = if list.title.is_empty() {
        Cow::Borrowed(canvas.label(list.section.label()))
    } else {
        store_title(&list.title)
    };
    drawn(canvas, (list, columns), &title, StoreFilter::of(list.section));
}

pub(super) fn added(canvas: &mut Canvas, AddedList { store, list }: &AddedList) {
    drawn(canvas, (list, Columns::AddedApps), &store_title(store), StoreFilter::ADDED);
}

#[optimize(size)]
fn drawn(canvas: &mut Canvas, (list, columns): (&StoreList, Columns), title: &str, filters: &[StoreFilter]) {
    let labels = if list.shelves.is_empty() {
        pill_labels(canvas.locale(), filters, &list.counts)
    } else {
        shelf_pill_labels(canvas.locale(), &list.shelves, &list.counts)
    };
    let pills: Vec<Pill> = if list.shelves.is_empty() {
        labels.iter().zip(filters).map(|(label, filter)| Pill { label, is_on: *filter == list.filter }).collect()
    } else {
        labels.iter().enumerate().map(|(i, label)| Pill { label, is_on: i == list.shelf_at }).collect()
    };
    let note = note(canvas, list);
    let icon = if columns == Columns::Games { ink::STORE } else { ink::HOMEBREW };
    strip(canvas, icon, title, &Pills { list: &pills, shift: list.shift }, &note, list.focus);
    let shown = &list.rows.rows[..list.rows.rows.len().min(STORE_LIST_ROWS)];
    backdrop(canvas, LIST_ROW_HEIGHT, STORE_LIST_ROWS, list.focus);
    if shown.is_empty() {
        empty(canvas, LIST_ROW_HEIGHT, STORE_LIST_ROWS, canvas.label(empty_label(list)));
    }
    for (i, each) in shown.iter().enumerate() {
        let selected_with = (list.rows.cursor == Some(i)).then_some(list.focus);
        row(canvas, LIST_TOP + i as i32 * LIST_ROW_HEIGHT, (columns, each), selected_with);
    }
    bar::list_thumb(canvas, LIST_TRACK, shown.len(), &list.rows);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::List;

    #[test]
    fn an_unread_list_says_so_before_any_empty_one() {
        for section in StoreSection::ALL {
            for filter in StoreFilter::of(section) {
                for (search, has_table) in [("", false), ("", true), ("em", false), ("em", true)] {
                    let list = StoreList {
                        section,
                        title: String::new(),
                        summary: String::new(),
                        search: search.into(),
                        check: StoreCheck::Unread,
                        is_narrowed: false,
                        has_table,
                        filter: *filter,
                        shelves: Vec::new(),
                        shelf_at: 0,
                        shift: 0,
                        focus: Focus::None,
                        counts: Vec::new(),
                        rows: List { rows: Vec::new(), cursor: None, first: 0, total: 0 },
                    };
                    assert_eq!(empty_label(&list), Label::EmptyStoreUnread, "{section:?} {filter:?} {search:?}");
                }
            }
        }
    }

    #[test]
    fn retro_play_later_shows_empty_when_loaded_and_load_state_when_uncached() {
        let base = |has_table, check, shelves: Vec<String>, search: &str| StoreList {
            section: StoreSection::Games,
            title: "GBA".into(),
            summary: String::new(),
            search: search.into(),
            check,
            is_narrowed: false,
            has_table,
            filter: StoreFilter::PlayLater,
            shelves,
            shelf_at: 1,
            shift: 0,
            focus: Focus::None,
            counts: Vec::new(),
            rows: List { rows: Vec::new(), cursor: None, first: 0, total: 0 },
        };
        let retro_shelves = vec!["All".into(), "Play later".into()];
        assert_eq!(empty_label(&base(true, StoreCheck::Current, retro_shelves.clone(), "")), Label::EmptyPlayLater);
        assert_eq!(empty_label(&base(true, StoreCheck::Current, retro_shelves.clone(), "abc")), Label::EmptyNoMatch);
        assert_eq!(
            empty_label(&base(false, StoreCheck::NotDownloaded, retro_shelves.clone(), "")),
            Label::EmptyStoreNotDownloaded
        );
        assert_eq!(empty_label(&base(false, StoreCheck::Offline, retro_shelves.clone(), "")), Label::EmptyStoreOffline);
        assert_eq!(empty_label(&base(false, StoreCheck::Failed, retro_shelves, "")), Label::EmptyStoreFailed);
        assert_eq!(empty_label(&base(false, StoreCheck::Never, Vec::new(), "")), Label::EmptyPlayLater);
    }
}
