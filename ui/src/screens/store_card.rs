//! The selected app's card, and the grid a game's shares.

use super::card::{panel, title_thumb};
use super::header::wrapped;
use super::ink;
use super::measure::{
    BODY_TOP, BUTTON_RADIUS, CARD_WIDTH, INSET_LEFT, INSET_RIGHT, MARGIN, MARK_SIDE, TEXT_GAP, TIGHT_GAP, TITLE_ICON,
};
use super::parts::{Rect, rect};
use super::pill::{self, TAG_HEIGHT};
use super::writing::{clip, middle_baseline, path_ending, path_tail, put, put_right};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::Label;
use crate::model::{AddedStore, Found, Standing, StoreCheck, StoreDetail, Tone};
use crate::text::Text;

pub(super) const CARD: Rect = rect(MARGIN, BODY_TOP, CARD_WIDTH, 106);
/// The box at the card's right.
const BOX: Rect = rect(190, 39, 112, 48);
const BOX_ROW: i32 = 16;
const BOX_PAD: i32 = 6;
/// The left column's rows: maker, kind and tags.
pub(super) const ROW_TOPS: [i32; 3] = [39, 56, 73];
pub(super) const LEFT_END: i32 = BOX.x - 2 * TIGHT_GAP;
/// An app's icon, before those rows.
const ICON: Rect = rect(INSET_LEFT, BOX.y, TITLE_ICON, TITLE_ICON);
const TAG_WIDTH: i32 = 90;
const STATUS_TOP: i32 = 91;
const STATUS_HEIGHT: i32 = 14;
/// The lines at the card's foot, and where each starts.
pub(super) const ABOUT_TOPS: [i32; 2] = [106, 119];
pub(super) const ABOUT_LINE: i32 = 13;
/// A fact's label keeps this room in the status line.
const FACT_LABEL: i32 = 50;
/// Stands for what no title list has told yet.
const UNTOLD: &str = "—";

/// One row of the box; its label may be empty.
pub(super) struct BoxRow<'a> {
    pub label: &'a str,
    pub value: &'a str,
    pub tone: Tone,
}

/// A standing's colour.
pub(super) fn standing_tone(standing: Standing) -> Tone {
    match standing {
        Standing::Absent | Standing::Unknown => Tone::Muted,
        Standing::New | Standing::Listed => Tone::Accent,
        Standing::Installed => Tone::Good,
        Standing::Update | Standing::Missing | Standing::NoTitle | Standing::NoFiles => Tone::Warn,
    }
}

/// The box's rows: labels at left, values at right.
pub(super) fn boxed(canvas: &mut Canvas, rows: &[BoxRow]) {
    let colors = canvas.palette;
    canvas.round_rect(BOX.x, BOX.y, BOX.w, BOX.h, BUTTON_RADIUS, colors.inset);
    let (left, right) = (BOX.x + BOX_PAD, BOX.right() - BOX_PAD);
    for (i, BoxRow { label, value, tone }) in rows.iter().enumerate() {
        let y = BOX.y + i as i32 * BOX_ROW;
        let end = put(canvas, Text::Caption, left, middle_baseline(Text::Caption, y, BOX_ROW), right - left, label);
        let room = if label.is_empty() { right - left } else { right - end - TIGHT_GAP };
        let pen = Text::Compact.inked(colors.tone(*tone));
        // A long version keeps its number, at its end.
        let value = path_ending(pen, value, room);
        put_right(canvas, pen, right, middle_baseline(pen, y, BOX_ROW), room, &value);
    }
}

/// The left column's first row, muted.
pub(super) fn maker(canvas: &mut Canvas, left: i32, name: &str) {
    let base = middle_baseline(Text::Caption, ROW_TOPS[0], TAG_HEIGHT);
    put(canvas, Text::Caption, left, base, LEFT_END - left, name);
}

/// The left column's row `at`: the tags that fit.
pub(super) fn tags<'a>(canvas: &mut Canvas, (left, at): (i32, usize), names: impl IntoIterator<Item = &'a String>) {
    let colors = canvas.palette;
    let mut x = left;
    for name in names {
        let name = clip(Text::Detail, name, TAG_WIDTH, Cut::End);
        if x + pill::tag_w(&name) > LEFT_END {
            continue;
        }
        x = pill::tag(canvas, x, ROW_TOPS[at], &name, colors.muted_text, colors.tag) + TIGHT_GAP;
    }
}

/// The standing in words, then `label`; where its value goes.
pub(super) fn status(canvas: &mut Canvas, standing: Standing, label: Option<Label>) -> (i32, i32) {
    let base = middle_baseline(Text::Compact, STATUS_TOP, STATUS_HEIGHT);
    let pen = Text::Compact.inked(canvas.palette.tone(standing_tone(standing)));
    let end = put(canvas, pen, INSET_LEFT, base, INSET_RIGHT - INSET_LEFT, canvas.label(standing.label()));
    let Some(label) = label else { return (end, base) };
    let caption = middle_baseline(Text::Caption, STATUS_TOP, STATUS_HEIGHT);
    let left = end + TEXT_GAP * 2;
    (put(canvas, Text::Caption, left, caption, FACT_LABEL, canvas.label(label)) + TEXT_GAP, base)
}

/// What is installed, the latest beside it, then the day.
fn versions(canvas: &mut Canvas, app: &StoreDetail) {
    let (value, tone) = match app.standing {
        Standing::Update => (app.installed.as_str(), Tone::Warn),
        Standing::Installed if app.installed.is_empty() && app.is_newest => (app.version.as_str(), Tone::Good),
        Standing::Installed => (app.installed.as_str(), Tone::Good),
        Standing::NoFiles => (app.installed.as_str(), Tone::Plain),
        Standing::Absent | Standing::New | Standing::NoTitle => (canvas.label(Label::ReleaseHereNo), Tone::Muted),
        Standing::Listed | Standing::Missing | Standing::Unknown => (UNTOLD, Tone::Muted),
    };
    // Here, though nothing tells its version.
    let value = if value.is_empty() { canvas.label(Label::ReleaseHereYes) } else { value };
    let installed = BoxRow { label: canvas.label(Label::ReleaseInstalled), value, tone };
    let latest = if app.is_newest {
        BoxRow { label: "", value: canvas.label(Label::ReleaseUpToDate), tone: Tone::Good }
    } else {
        let tone = if app.standing == Standing::Update { Tone::Good } else { Tone::Plain };
        BoxRow { label: canvas.label(Label::ReleaseLatest), value: &app.version, tone }
    };
    boxed(canvas, &[installed, latest, BoxRow { label: "", value: &app.day, tone: Tone::Muted }]);
}

/// A star, then how many the app has.
fn stars(canvas: &mut Canvas, left: i32, count: &str) {
    let y = ROW_TOPS[1];
    ink::icon(canvas, ink::STAR, left, y + (TAG_HEIGHT - MARK_SIDE) / 2, MARK_SIDE, canvas.palette.text);
    let left = left + MARK_SIDE + TIGHT_GAP;
    put(canvas, Text::Value, left, middle_baseline(Text::Value, y, TAG_HEIGHT), LEFT_END - left, count);
}

/// Its standing, and what of it KGB's record alone tells.
fn recorded(canvas: &mut Canvas, app: &StoreDetail) {
    let (end, _) = status(canvas, app.standing, None);
    let record = canvas.label(Label::ReleaseRecorded);
    // Missing files are read; the version alone is recorded.
    let mark = if app.standing == Standing::NoFiles {
        canvas.language.fill(Label::DetailPair, &[canvas.label(Label::FactVersion), record])
    } else {
        record.to_string()
    };
    let left = end + TEXT_GAP * 2;
    put(
        canvas,
        Text::Caption,
        left,
        middle_baseline(Text::Caption, STATUS_TOP, STATUS_HEIGHT),
        INSET_RIGHT - left,
        &mark,
    );
}

/// Its install, else its standing and what proves it.
fn found(canvas: &mut Canvas, app: &StoreDetail) {
    if let Some(doing) = &app.doing {
        let pen = Text::Compact.inked(canvas.palette.tone(doing.tone));
        let base = middle_baseline(pen, STATUS_TOP, STATUS_HEIGHT);
        put(canvas, pen, INSET_LEFT, base, INSET_RIGHT - INSET_LEFT, &doing.text);
        return;
    }
    // Without its title nothing shows a version.
    if app.is_recorded && app.standing != Standing::NoTitle {
        return recorded(canvas, app);
    }
    let (label, place) = match &app.found {
        None => {
            status(canvas, app.standing, None);
            return;
        }
        Some(Found::Title(id)) => (Label::FactTitleId, id.as_str()),
        Some(Found::File(path)) => (Label::FactFile, path.as_str()),
    };
    let (left, base) = status(canvas, app.standing, Some(label));
    let (folders, name) = place.split_at(place.rfind('/').map_or(0, |at| at + 1));
    let shown = path_tail(Text::Compact, folders, name, INSET_RIGHT - left);
    let muted = canvas.palette.muted_text;
    let x = canvas.text(Text::Compact.inked(muted), left, base, &shown.folders);
    canvas.text(Text::Compact, x, base, &shown.name);
}

/// A line of the card's foot, at `top`.
fn foot(canvas: &mut Canvas, top: i32, text: &str, tone: Tone) {
    let pen = Text::Detail.inked(canvas.palette.tone(tone));
    put(canvas, pen, INSET_LEFT, middle_baseline(Text::Detail, top, ABOUT_LINE), INSET_RIGHT - INSET_LEFT, text);
}

/// The `twin`, then the description, cut at a word.
fn about(canvas: &mut Canvas, app: &StoreDetail, twin: &str) {
    let tops = if twin.is_empty() { &ABOUT_TOPS[..] } else { &ABOUT_TOPS[1..] };
    if !twin.is_empty() {
        let line = canvas.language.fill(Label::PlanTwin, &[twin]);
        foot(canvas, ABOUT_TOPS[0], &line, Tone::Warn);
    }
    let lines = wrapped(Text::Detail, &app.description, INSET_RIGHT - INSET_LEFT, tops.len());
    for (line, top) in lines.iter().zip(tops) {
        canvas.text(Text::Detail, INSET_LEFT, middle_baseline(Text::Detail, *top, ABOUT_LINE), line);
    }
}

/// An added store: its address, author and last look.
pub(super) fn store(canvas: &mut Canvas, store: &AddedStore) {
    panel(canvas, CARD);
    let room = INSET_RIGHT - INSET_LEFT;
    let base = |i: usize, style| middle_baseline(style, ROW_TOPS[i], TAG_HEIGHT);
    let address = path_ending(Text::Value, &store.address, room);
    canvas.text(Text::Value, INSET_LEFT, base(0, Text::Value), &address);
    put(canvas, Text::Caption, INSET_LEFT, base(1, Text::Caption), room, &store.author);
    put(canvas, Text::Caption, INSET_LEFT, base(2, Text::Caption), room, &store.checked);
    let state = match store.check {
        StoreCheck::Checking => Some((Label::StoreChecking, Tone::Muted)),
        StoreCheck::Failed => Some((Label::StoreCheckFailed, Tone::Warn)),
        StoreCheck::Unread => Some((Label::StoreReadFailed, Tone::Warn)),
        _ => None,
    };
    if let Some((label, tone)) = state {
        let base = middle_baseline(Text::Compact, STATUS_TOP, STATUS_HEIGHT);
        put(canvas, Text::Compact.inked(canvas.palette.tone(tone)), INSET_LEFT, base, room, canvas.label(label));
    }
    foot(canvas, ABOUT_TOPS[0], &store.cause, Tone::Plain);
    foot(canvas, ABOUT_TOPS[1], &store.advice, Tone::Muted);
}

pub(super) fn draw(canvas: &mut Canvas, app: &StoreDetail, twin: &str) {
    panel(canvas, CARD);
    let mut left = INSET_LEFT;
    if app.icon.is_some() {
        title_thumb(canvas, ICON, app.icon.as_ref());
        left = ICON.right() + 2 * TIGHT_GAP;
    }
    maker(canvas, left, &app.author);
    // Without stars the pills move up.
    let at = if app.stars.is_empty() { 1 } else { 2 };
    if !app.stars.is_empty() {
        stars(canvas, left, &app.stars);
    }
    let licence = Some(&app.licence).filter(|licence| !licence.is_empty());
    tags(canvas, (left, at), app.categories.iter().chain(licence));
    versions(canvas, app);
    found(canvas, app);
    about(canvas, app, twin);
}
