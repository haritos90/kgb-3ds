//! A prompt with an icon, ticks or a third button.

use super::bar;
use super::button::{self, Button, CHOICE_HEIGHT, Look, STACK_GAP, STACKED_HEIGHT, Tint};
use super::card::{facts_across, icon_frame};
use super::files::tick_box;
use super::measure::{BUTTON_GAP, HAIR_GAP, HAIRLINE, MARK_SIDE, ROW_RADIUS, TITLE_ICON};
use super::parts::{Rect, rect};
use super::prompt::{Flowed, LINE_LEFT, LINE_PITCH, LINE_ROWS, PLAIN_ROWS, draw_flowed, flow, holds, wrap};
use super::rows::Rows;
use super::select::{self, Ring};
use super::sheet::{self, Spacing};
use super::thumb::scaled;
use super::writing::{below, clip, middle_baseline, put};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::model::{Choice, Key, Prompt, Tone, Touch};
use crate::text::Text;

const FACTS_HEIGHT: i32 = 30;
const ICON_SIDE: i32 = 32;
const ICON_SOURCE: usize = TITLE_ICON as usize;
const ICON_RADIUS: i32 = 6;
const ICON_GAP: i32 = 10;
/// What an icon takes from the name's row.
pub(super) const ICON_ROOM: i32 = ICON_SIDE + ICON_GAP;
pub(super) const NAME_HEIGHT: i32 = 15;
pub(super) const TITLE_HEIGHT: i32 = 18;
/// A wrapped title's second row, and a subtitle's rows.
const TITLE_PITCH: i32 = 20;
const SUBTITLE_PITCH: i32 = 14;
pub(super) const ROW_HEIGHT: i32 = 20;
pub(super) const ROW_GAP: i32 = HAIR_GAP;
/// The scroll thumb of a list, in the card's padding.
const THUMB_WIDTH: i32 = 3;
const ROW_PAD: i32 = 8;
const VALUE_WIDTH: i32 = 90;
/// The narrowest a tick row is drawn.
pub(super) const TICK_ROW: i32 = sheet::WIDTH - 2 * sheet::CHOICES_TIGHT.pad;

/// Whether the prompt asks for this layout, or needs it.
pub(super) fn is_wanted(prompt: &Prompt) -> bool {
    let is_plain = prompt.icon.is_none()
        && prompt.choices.is_empty()
        && prompt.alternative.is_none()
        && prompt.hint.is_empty()
        && prompt.lines.iter().all(|line| line.host.is_none());
    !is_plain || (!holds(prompt) && chosen(prompt).1)
}

/// The texts a sheet shows, wrapped once.
struct Texts {
    title: Vec<String>,
    subtitle: Vec<String>,
    lines: Flowed,
}

struct Layout<'a> {
    texts: Texts,
    pad: i32,
    gap: i32,
    card: Rect,
    head: i32,
    /// Tops of the lines, facts, tick rows and hint.
    lines: i32,
    facts: i32,
    /// The tick rows in view, from `first` on.
    rows: Rows,
    first: usize,
    hint: i32,
    pads: Vec<Button<'a>>,
}

/// Where a tall sheet covers the title behind it.
const HEAD_COVER: i32 = 30;
const TALL_HEIGHT: i32 = sheet::TALL_HEIGHT;
/// Rows of lines the tightest sheet holds, buttons only besides.
pub(super) const ROOMY_ROWS: i32 = (TALL_HEIGHT
    - 2 * sheet::CHOICES_CRAMPED.pad
    - (TITLE_HEIGHT + sheet::CHOICES_CRAMPED.gap + NAME_HEIGHT)
    - 2 * sheet::CHOICES_CRAMPED.gap
    - CHOICE_HEIGHT)
    / LINE_PITCH;

/// Where the sheet's card lies.
pub(super) fn card(prompt: &Prompt) -> Rect {
    layout(prompt).card
}

fn layout(prompt: &Prompt) -> Layout<'_> {
    chosen(prompt).0
}

/// The sheet, and whether it fits above the tabs.
fn chosen(prompt: &Prompt) -> (Layout<'_>, bool) {
    let is_alone = prompt.facts.is_empty() && prompt.choices.is_empty() && prompt.hint.is_empty();
    if is_alone {
        let (roomy, fits) = with_rows(prompt, ROOMY_ROWS);
        if fits {
            return (roomy, true);
        }
    }
    with_rows(prompt, LINE_ROWS)
}

/// The sheet for up to `most` rows, and its fit.
fn with_rows(prompt: &Prompt, most: i32) -> (Layout<'_>, bool) {
    let all = buttons(prompt);
    let is_roomy = prompt.ticks().is_empty() && !is_stacked(&all, sheet::WIDTH - 2 * sheet::CHOICES.pad);
    let place = |Spacing { pad, gap }| (sized(prompt, texts(prompt, pad, most), &all, pad, gap), pad, gap);
    let (mut first, mut pad, mut gap) = place(if is_roomy { sheet::CHOICES } else { sheet::CHOICES_TIGHT });
    // A tall card of many rows tightens if that fits.
    if first.texts.lines.rows() > PLAIN_ROWS && first.card.h > TALL_HEIGHT {
        let steps = [sheet::CHOICES_TIGHT, sheet::CHOICES_CRAMPED].into_iter().filter(|step| step.gap < gap);
        if let Some(tighter) = steps.map(place).find(|(layout, ..)| layout.card.h <= TALL_HEIGHT) {
            (first, pad, gap) = tighter;
        }
    }
    // A list too long for the screen is drawn tight.
    if first.rows.shown < prompt.ticks().len() && gap > sheet::CHOICES_CRAMPED.gap {
        (first, pad, gap) = place(sheet::CHOICES_CRAMPED);
    }
    let fits = first.card.h <= TALL_HEIGHT;
    // A sheet cutting the title behind it grows.
    if first.card.y >= HEAD_COVER || first.card.h >= TALL_HEIGHT {
        return (first, fits);
    }
    let blocks = [
        !first.texts.lines.runs.is_empty(),
        !prompt.facts.is_empty(),
        !prompt.ticks().is_empty(),
        !prompt.hint.is_empty(),
    ];
    let blocks = blocks.iter().filter(|is_present| **is_present).count();
    let gap = gap + (TALL_HEIGHT - first.card.h + blocks as i32 + 1) / (blocks as i32 + 2);
    (sized(prompt, first.texts, &all, pad, gap), fits)
}

/// Title and subtitle rows beside any icon, then the lines.
fn texts(prompt: &Prompt, pad: i32, most: i32) -> Texts {
    let icon = if prompt.icon.is_some() { ICON_SIDE + ICON_GAP } else { 0 };
    let room = sheet::WIDTH - 2 * pad - icon;
    let subtitle = if prompt.subtitle.is_empty() { Vec::new() } else { wrap(Text::Caption, &prompt.subtitle, room) };
    Texts { title: wrap(Text::Title, &prompt.title, room), subtitle, lines: flow(&prompt.lines, most) }
}

/// The height of `shown` choices.
pub(super) fn rows_high(shown: usize) -> i32 {
    (shown as i32 * (ROW_HEIGHT + ROW_GAP) - ROW_GAP).max(0)
}

/// The first choice in view, with `cursor`'s amid the rest.
pub(super) fn first(cursor: usize, shown: usize, total: usize) -> usize {
    cursor.saturating_sub(shown / 2).min(total - shown)
}

/// The row of `rows` under a finger.
pub(super) fn tapped(rows: &Rows, (x, y): (i32, i32)) -> Option<usize> {
    (0..rows.shown).find(|at| rows.row(*at, 0).has(x, y))
}

/// The scroll thumb of `total` rows, in the right `pad`.
pub(super) fn thumb(canvas: &mut Canvas, (rows, pad): (&Rows, i32), first: usize, total: usize) {
    let area = rows.area();
    let track = rect(area.right() + (pad - THUMB_WIDTH) / 2, area.y, THUMB_WIDTH, area.h);
    let end = total.saturating_sub(rows.shown) as i64;
    bar::card_thumb(canvas, track, (rows.shown, total), (first as i64, end));
}

/// Rows of `pitch` after a first row `first` high.
fn wrapped_high(rows: usize, first: i32, pitch: i32) -> i32 {
    first + (rows.max(1) as i32 - 1) * pitch
}

fn sized<'a>(prompt: &'a Prompt, texts: Texts, all: &[(Key, &'a str, Tint)], pad: i32, gap: i32) -> Layout<'a> {
    let subtitle = &texts.subtitle;
    let subtitle_high = if subtitle.is_empty() {
        0
    } else {
        gap + wrapped_high(subtitle.len(), Text::Caption.face().line, SUBTITLE_PITCH)
    };
    let name_high = if prompt.name.is_empty() { 0 } else { gap + NAME_HEIGHT };
    let head = wrapped_high(texts.title.len(), TITLE_HEIGHT, TITLE_PITCH) + subtitle_high + name_high;
    let lines = texts.lines.rows() * LINE_PITCH;
    let facts = if prompt.facts.is_empty() { 0 } else { FACTS_HEIGHT };
    let hint = if prompt.hint.is_empty() { 0 } else { Text::Caption.face().line };
    let body = [lines, facts, hint].iter().filter(|h| **h > 0).map(|h| gap + h).sum::<i32>();
    // Choice buttons stack, so they read in their order.
    let stacked = is_stacked(all, sheet::WIDTH - 2 * pad) || !prompt.choice_buttons().is_empty();
    let buttons_high =
        if stacked { all.len() as i32 * (STACKED_HEIGHT + STACK_GAP) - STACK_GAP } else { CHOICE_HEIGHT };
    let head = if prompt.icon.is_some() { head.max(ICON_SIDE) } else { head };
    let high = pad + head + body + gap + buttons_high + pad;
    // The list takes what the rest leaves it.
    let total = prompt.ticks().len();
    let room = (sheet::LIST_HEIGHT - high - gap + ROW_GAP) / (ROW_HEIGHT + ROW_GAP);
    let shown = total.min(room.max(1) as usize);
    let list_high = rows_high(shown);
    let card = sheet::prompting(high + if shown > 0 { gap + list_high } else { 0 });
    // Each block starts a gap below the one before.
    let mut y = card.y + pad + head;
    let mut next = |h: i32| {
        let at = y + gap;
        if h > 0 {
            y = at + h;
        }
        at
    };
    let (lines_y, facts_y, rows_y, hint_y) = (next(lines), next(facts), next(list_high), next(hint));
    let rows = Rows { x: card.x + pad, top: rows_y, h: ROW_HEIGHT, gap: ROW_GAP, shown, w: card.w - 2 * pad };
    let buttons_y = card.bottom() - pad - buttons_high;
    let pads = if stacked {
        stack(all.to_vec(), card.x + pad, card.w - 2 * pad, buttons_y)
    } else {
        pads(all.to_vec(), card.x + pad, card.w - 2 * pad, buttons_y)
    };
    let is_open = |key: Key| prompt.choice_buttons().iter().all(|own| own.key != Some(key) || own.is_enabled);
    let pads = pads
        .into_iter()
        .map(|pad| {
            let is_enabled = is_open(pad.key);
            pad.enabled(is_enabled)
        })
        .collect();
    let first = first(prompt.cursor, shown, total);
    Layout { texts, pad, gap, card, head, lines: lines_y, facts: facts_y, rows, first, hint: hint_y, pads }
}

/// Cancel, a second action, confirm, then choice buttons last first.
pub(super) fn buttons(prompt: &Prompt) -> Vec<(Key, &str, Tint)> {
    let confirm = prompt
        .confirm
        .as_ref()
        .map(|own| (own.key, own.label.as_str(), if prompt.is_dangerous { Tint::Danger } else { Tint::Primary }));
    let alternative = prompt.second().map(|own| (own.key, own.label.as_str(), Tint::Quiet));
    let chosen = prompt.choice_buttons();
    // The pad's choice button stands out; Cancel comes last.
    let tint = |at: usize| if !chosen.is_empty() && at == prompt.cursor { Tint::Primary } else { Tint::Quiet };
    let all = [Some((prompt.cancel.key, prompt.cancel.label.as_str(), tint(chosen.len()))), alternative, confirm];
    let chosen = chosen.iter().enumerate().rev().filter_map(|(at, own)| Some((own.key?, own.label.as_str(), tint(at))));
    all.into_iter().flatten().chain(chosen).collect()
}

/// Whether whole labels need more than one row of `room`.
fn is_stacked(all: &[(Key, &str, Tint)], room: i32) -> bool {
    let natural: i32 = all.iter().map(|(key, label, _)| button::natural(*key, label)).sum();
    natural + BUTTON_GAP * (all.len() as i32 - 1) > room
}

/// One button per row, confirm on top.
fn stack<'a>(all: Vec<(Key, &'a str, Tint)>, x: i32, room: i32, y: i32) -> Vec<Button<'a>> {
    let pitch = STACKED_HEIGHT + STACK_GAP;
    let rows = all.into_iter().rev().zip((y..).step_by(pitch as usize));
    let place = |((key, label, tint), top): ((Key, &'a str, Tint), i32)| {
        Button::new(key, label, Look::Wide(tint), rect(x, top, room, STACKED_HEIGHT))
    };
    rows.map(place).collect()
}

/// Side by side in one row.
pub(super) fn pads(all: Vec<(Key, &str, Tint)>, x: i32, room: i32, y: i32) -> Vec<Button<'_>> {
    let widths = widths(&all, room);
    let mut left = x;
    let mut placed = Vec::new();
    for ((key, label, tint), w) in all.into_iter().zip(widths) {
        placed.push(Button::new(key, label, Look::Wide(tint), rect(left, y, w, CHOICE_HEIGHT)));
        left += w + BUTTON_GAP;
    }
    placed
}

/// Equal widths filling `room`; by content when a label clips.
fn widths(all: &[(Key, &str, Tint)], room: i32) -> Vec<i32> {
    let n = all.len().max(1) as i32;
    let free = room - BUTTON_GAP * (n - 1);
    let natural: Vec<i32> = all.iter().map(|(key, label, _)| button::natural(*key, label)).collect();
    let mut widths: Vec<i32> = if natural.iter().all(|w| *w <= free / n) {
        vec![free / n; all.len()]
    } else {
        let total: i32 = natural.iter().sum();
        natural.iter().map(|w| w * free / total.max(1)).collect()
    };
    let spare = free - widths.iter().sum::<i32>();
    if let Some(last) = widths.last_mut() {
        *last += spare;
    }
    widths
}

/// What stands before a choice's label.
#[derive(Clone, Copy)]
pub(super) enum Mark {
    /// A box, ticked when it is on.
    Tick,
    /// A dot, filled for the row that is on.
    Pick,
}

pub(super) fn row(canvas: &mut Canvas, rect: Rect, (ch, mark): (&Choice, Mark), is_current: bool) {
    let ring = Ring { width: HAIRLINE, is_on: is_current };
    select::target(canvas, (rect, ROW_RADIUS), (ring, canvas.palette.panel), ch.is_enabled, |canvas, _| {
        choice(canvas, rect, (ch, mark));
    });
}

/// A ring of `ink`, filled in when `is_on`.
fn dot(canvas: &mut Canvas, (x, y): (i32, i32), is_on: bool, (ink, inside): (u32, u32)) {
    let radius = MARK_SIDE / 2;
    canvas.circle(x + radius, y + radius, radius - 1, ink);
    canvas.circle(x + radius, y + radius, radius - 2, inside);
    if is_on {
        canvas.circle(x + radius, y + radius, radius - 3, ink);
    }
}

/// What a choice's row of `width` leaves after its `label`.
pub(super) fn value_room(width: i32, label: &str) -> i32 {
    (width - 4 * ROW_PAD - MARK_SIDE - Text::Body.width(label)).max(VALUE_WIDTH)
}

/// A choice's mark, value and label; greyed when closed.
fn choice(canvas: &mut Canvas, rect: Rect, (ch, mark): (&Choice, Mark)) {
    let colors = canvas.palette;
    let at = (rect.x + ROW_PAD, rect.y + (rect.h - MARK_SIDE) / 2);
    match mark {
        Mark::Tick => tick_box(canvas, at.0, at.1, ch.is_on, (colors.chosen, colors.on_chosen)),
        Mark::Pick => {
            let ink = if ch.is_on { colors.chosen } else { colors.muted_text };
            dot(canvas, at, ch.is_on, (ink, colors.panel));
        }
    }
    let ink = colors.tone(ch.tone);
    let mut right = rect.right() - ROW_PAD;
    if !ch.value.is_empty() {
        // A file's name keeps its ending.
        let value = clip(Text::Compact, &ch.value, value_room(rect.w, &ch.label), Cut::Middle);
        let base = middle_baseline(Text::Compact, rect.y, rect.h);
        right = canvas.text_right(Text::Compact.inked(ink), right, base, &value) - ROW_PAD;
    }
    let left = rect.x + ROW_PAD + MARK_SIDE + ROW_PAD;
    canvas.text(
        Text::Body.inked(ink),
        left,
        middle_baseline(Text::Body, rect.y, rect.h),
        &clip(Text::Body, &ch.label, right - left, Cut::End),
    );
    if !ch.is_enabled {
        canvas.shade(rect.x, rect.y, rect.w, rect.h, colors.sheet, colors.disabled_veil_share);
    }
}

fn header(canvas: &mut Canvas, prompt: &Prompt, layout: &Layout) {
    let colors = canvas.palette;
    let (mut x, top) = (layout.card.x + layout.pad, layout.card.y + layout.pad);
    if let Some(icon) = &prompt.icon {
        let y = top + (layout.head - ICON_SIDE) / 2;
        icon_frame(canvas, rect(x, y, ICON_SIDE, ICON_SIDE), ICON_RADIUS, colors.sheet_frame);
        scaled(canvas, (x, y), icon, (ICON_SOURCE, ICON_SIDE as usize));
        x += ICON_ROOM;
    }
    let room = layout.card.right() - layout.pad - x;
    let (title, subtitle) = (&layout.texts.title, &layout.texts.subtitle);
    for (i, row) in title.iter().enumerate() {
        title_row(canvas, (x, below(Text::Title, top + i as i32 * TITLE_PITCH)), row, prompt.title_warning.as_deref());
    }
    let mut y = top + wrapped_high(title.len(), TITLE_HEIGHT, TITLE_PITCH) + layout.gap;
    for (i, row) in subtitle.iter().enumerate() {
        canvas.text(Text::Caption, x, below(Text::Caption, y + i as i32 * SUBTITLE_PITCH), row);
    }
    if !subtitle.is_empty() {
        y += wrapped_high(subtitle.len(), Text::Caption.face().line, SUBTITLE_PITCH) + layout.gap;
    }
    let name = clip(Text::Body, &prompt.name, room, Cut::End);
    canvas.text(Text::Body, x, below(Text::Body, y), &name);
}

/// One title row; its `warning` part takes the warning tone.
fn title_row(canvas: &mut Canvas, (x, base): (i32, i32), row: &str, warning: Option<&str>) {
    let colors = canvas.palette;
    match warning.and_then(|part| Some((part, row.find(part)?))) {
        Some((part, at)) => {
            let after = canvas.text(Text::Title, x, base, &row[..at]);
            let after = canvas.text(Text::Title.inked(colors.tone(Tone::Warn)), after, base, part);
            canvas.text(Text::Title, after, base, &row[at + part.len()..]);
        }
        None => {
            canvas.text(Text::Title, x, base, row);
        }
    }
}

/// The facts side by side, narrowed to fit.
fn facts(canvas: &mut Canvas, prompt: &Prompt, layout: &Layout) {
    facts_across(canvas, &prompt.facts, (layout.card.x + layout.pad, layout.facts, layout.card.w - 2 * layout.pad));
}

pub(super) fn draw(canvas: &mut Canvas, prompt: &Prompt) {
    let layout = layout(prompt);
    sheet::card(canvas, layout.card);

    header(canvas, prompt, &layout);
    // Lines start where the name does.
    let shift = layout.card.x + layout.pad - LINE_LEFT;
    draw_flowed(canvas, &layout.texts.lines, (shift, layout.lines));
    facts(canvas, prompt, &layout);
    let Layout { rows, first, .. } = &layout;
    for (at, ch) in prompt.ticks().iter().enumerate().skip(*first).take(rows.shown) {
        row(canvas, rows.row(at - first, 0), (ch, Mark::Tick), at == prompt.cursor);
    }
    thumb(canvas, (rows, layout.pad), *first, prompt.ticks().len());
    button::draw_all(canvas, &layout.pads);
    if !prompt.hint.is_empty() {
        put(
            canvas,
            Text::Caption,
            layout.card.x + layout.pad,
            below(Text::Caption, layout.hint),
            layout.card.w - 2 * layout.pad,
            &prompt.hint,
        );
    }
}

pub(super) fn hit(prompt: &Prompt, x: i32, y: i32) -> Option<Touch> {
    let layout = layout(prompt);
    let pressed = button::hit(&layout.pads, x, y);
    let at = || tapped(&layout.rows, (x, y)).map(|at| layout.first + at);
    pressed.or_else(|| at().filter(|at| prompt.ticks()[*at].is_enabled).map(Touch::Row))
}
