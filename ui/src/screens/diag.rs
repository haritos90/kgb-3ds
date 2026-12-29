//! Debug screens.

use super::BOTTOM;
use super::bar;
use super::button::{self, Button, HEADER_BUTTON_HEIGHT, Look, Tint};
use super::card::{FACT_PITCH, FACT_TOP, GAUGE_WIDTH, fact_card, gauges, panel};
use super::measure::{
    BODY_TEXT_LEFT, BODY_TEXT_RIGHT, BODY_TOP, CARD_PADDING, CARD_WIDTH, HAIRLINE, HEADER_BUTTON_TOP, HEADER_HEIGHT,
    HEADER_LEFT, MARGIN, SMALL_RADIUS, TEXT_GAP, THUMB_RADIUS, TOP_CARD,
};
use super::motion::{self, UNKNOWN};
use super::page::{Frame, Page, Shape};
use super::parts::{Rect, rect};
use super::pill;
use super::writing::{below, clip, middle_baseline, put, put_mid};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::{Label, Language, Locale};
use crate::model::{Facts, Key, Monitor, Pad, Pair, Table, Touch};
use crate::text::Text;

/// Rows a facts page shows.
pub const FACT_ROWS: usize = 10;

// Key bits as the console reports them.
#[expect(clippy::min_ident_chars, reason = "the console's button name")]
const A: u32 = 1;
#[expect(clippy::min_ident_chars, reason = "the console's button name")]
const B: u32 = 1 << 1;
const SELECT: u32 = 1 << 2;
const START: u32 = 1 << 3;
const RIGHT: u32 = 1 << 4;
const LEFT: u32 = 1 << 5;
const UP: u32 = 1 << 6;
const DOWN: u32 = 1 << 7;
#[expect(clippy::min_ident_chars, reason = "the console's button name")]
const R: u32 = 1 << 8;
#[expect(clippy::min_ident_chars, reason = "the console's button name")]
const L: u32 = 1 << 9;
#[expect(clippy::min_ident_chars, reason = "the console's button name")]
const X: u32 = 1 << 10;
#[expect(clippy::min_ident_chars, reason = "the console's button name")]
const Y: u32 = 1 << 11;
const ZL: u32 = 1 << 14;
const ZR: u32 = 1 << 15;
const STICK: u32 = 0xF << 24;
const CIRCLE: u32 = 0xF << 28;

/// Under the card's title, where fact rows start.
const TABLE_TOP: i32 = FACT_TOP + TEXT_GAP;
const LINE: i32 = FACT_PITCH;
const NAME_LEFT: i32 = TOP_CARD.x + CARD_PADDING;
const NAME_WIDTH: i32 = 100;
const TABLE_RIGHT: i32 = TOP_CARD.right() - CARD_PADDING;
const COLUMN_WIDTH: i32 = 90;
const COLUMN_GAP: i32 = TEXT_GAP;

/// The only way out by touch, showing L and R.
const EXIT: Rect = rect(214, HEADER_BUTTON_TOP, 98, HEADER_BUTTON_HEIGHT);
const EXIT_KEYS: [Key; 2] = [Key::L, Key::R];
/// A graph's card, its plot, and the plot's inset.
const GRAPH_HEIGHT: i32 = 107;
const GRAPH_TITLE_TOP: i32 = 30;
const GRAPH_TITLE_ROOM: i32 = 120;
const PLOT_TOP: i32 = 48;
const PLOT_HEIGHT: i32 = 56;
const PLOT_INSET: i32 = 2;
/// The legend under a plot: its baseline, swatch and gaps.
const LEGEND_TOP: i32 = 109;
/// Past this many entries the legend takes two lines.
const LEGEND_ONE_LINE: usize = 3;
const LEGEND_PITCH: i32 = 11;
const SWATCH: (i32, i32) = (6, 3);
const SWATCH_RISE: i32 = 5;
const SWATCH_GAP: i32 = 8;
const LEGEND_GAP: i32 = 2;
const LEGEND_END_GAP: i32 = 5;
/// A legend entry is left out with less room.
const LEGEND_LEAST: i32 = 20;
const LEGEND_SPARE: i32 = 11;
/// The panels of readings under the graphs.
const MONITOR_PANELS_TOP: i32 = 137;
const MONITOR_ROWS: usize = 3;
/// The touch screen's card of readings, and its rows.
pub(super) const PAD_CARD: Rect = rect(MARGIN, BODY_TOP, CARD_WIDTH, 76);
const PAD_ROWS_TOP: i32 = 42;
pub(super) const PAD_ROW_PITCH: i32 = 21;
pub(super) const PAD_LEFT: i32 = BODY_TEXT_LEFT;
pub(super) const PAD_RIGHT: i32 = BODY_TEXT_RIGHT;
/// The mark where the screen is touched.
const TOUCH_RADIUS: i32 = 5;
/// A slider: its left, right and bar below the value.
const SLIDER_LEFT: i32 = 140;
const SLIDER_RIGHT: i32 = 260;
const SLIDER_BAR_TOP: i32 = 20;
const SLIDER_BAR_HEIGHT: i32 = bar::NORMAL;
/// A button of the pad: arrows square, letters round.
const ARROW_SIDE: i32 = 18;
const LETTER_RADIUS: i32 = 11;

pub(super) fn facts(canvas: &mut Canvas, facts: &Facts) {
    let ink = canvas.palette.text;
    let rows = facts.rows.iter().take(FACT_ROWS).map(|Pair { label, value }| (label.as_str(), value.as_str(), ink));
    // Cut in the middle: identifiers keep both ends.
    fact_card(canvas, &facts.title, rows, Cut::Middle);
    if let Some(table) = &facts.table {
        let top = TABLE_TOP + facts.rows.len().min(FACT_ROWS) as i32 * LINE;
        columns(canvas, table, top);
    }
}

/// A heading line and a line per row, values right-aligned.
fn columns(canvas: &mut Canvas, table: &Table, top: i32) {
    let right = |column: usize| TABLE_RIGHT - (table.head.len() - 1 - column) as i32 * COLUMN_WIDTH;
    for (column, head) in table.head.iter().enumerate() {
        canvas.text_right(Text::Caption, right(column), below(Text::Caption, top), head);
    }
    for (i, row) in table.rows.iter().enumerate() {
        let y = top + (i as i32 + 1) * LINE;
        put(canvas, Text::Caption, NAME_LEFT, below(Text::Value, y), NAME_WIDTH, &row.name);
        for (column, cell) in row.cells.iter().enumerate() {
            let shown = clip(Text::Value, cell, COLUMN_WIDTH - COLUMN_GAP, Cut::End);
            canvas.text_right(Text::Value, right(column), below(Text::Value, y), &shown);
        }
    }
}

/// Two graphs of the last minute over two panels.
pub(super) fn monitor(canvas: &mut Canvas, monitor: &Monitor) {
    let colors = canvas.palette;
    for (i, graph) in monitor.graphs.iter().take(2).enumerate() {
        let x = MARGIN + i as i32 * (GAUGE_WIDTH + MARGIN);
        let (left, right) = (x + CARD_PADDING, x + GAUGE_WIDTH - CARD_PADDING);
        panel(canvas, rect(x, TOP_CARD.y, GAUGE_WIDTH, GRAPH_HEIGHT));
        put(canvas, Text::Caption, left, below(Text::Caption, GRAPH_TITLE_TOP), GRAPH_TITLE_ROOM, &graph.title);
        canvas.text_right(
            Text::Caption,
            right,
            below(Text::Caption, GRAPH_TITLE_TOP),
            canvas.label(Label::GraphMinute),
        );
        let per_line = if graph.traces.len() > LEGEND_ONE_LINE {
            graph.traces.len().div_ceil(2)
        } else {
            graph.traces.len().max(1)
        };
        // A second legend line takes its height from the plot.
        let rise = if per_line < graph.traces.len() { LEGEND_PITCH } else { 0 };
        let area = rect(left, PLOT_TOP, right - left, PLOT_HEIGHT - rise);
        canvas.round_rect(area.x, area.y, area.w, area.h, SMALL_RADIUS, colors.inset);
        let mut base = below(Text::Value, LEGEND_TOP - rise);
        let mut at = left;
        let inside = rect(area.x + PLOT_INSET, area.y + PLOT_INSET, area.w - 2 * PLOT_INSET, area.h - 2 * PLOT_INSET);
        for (i, trace) in graph.traces.iter().enumerate() {
            if i > 0 && i % per_line == 0 {
                (at, base) = (left, base + LEGEND_PITCH);
            }
            let ink = colors.tone(trace.tone);
            plot(canvas, inside, &trace.points, ink);
            // The legend stops where the card does.
            let room = right - at - LEGEND_SPARE;
            if room < LEGEND_LEAST {
                continue;
            }
            canvas.round_rect(at, base - SWATCH_RISE, SWATCH.0, SWATCH.1, THUMB_RADIUS, ink);
            at = put(canvas, Text::Tiny, at + SWATCH_GAP, base, room / 2, &trace.label) + LEGEND_GAP;
            at = put(canvas, Text::Tiny.inked(colors.text), at, base, right - at, &trace.value) + LEGEND_END_GAP;
        }
    }
    for (i, panel) in monitor.panels.iter().take(2).enumerate() {
        gauges(canvas, MARGIN + i as i32 * (GAUGE_WIDTH + MARGIN), MONITOR_PANELS_TOP, panel, MONITOR_ROWS);
    }
}

/// Joins `points` (percent of height, oldest first) across `rect`.
pub(super) fn plot(canvas: &mut Canvas, rect: Rect, points: &[u8], ink: u32) {
    if points.len() < 2 || rect.w < 2 {
        return;
    }
    let row = |value: f32| rect.bottom() - 1 - ((rect.h - 1) as f32 * value.min(100.0) / 100.0).round() as i32;
    let mut last = row(f32::from(points[0]));
    for column in 0..rect.w {
        let at = column as f32 * (points.len() - 1) as f32 / (rect.w - 1) as f32;
        let i = (at as usize).min(points.len() - 2);
        let (from, to) = (f32::from(points[i]).min(100.0), f32::from(points[i + 1]).min(100.0));
        let y = row(from + (to - from) * (at - i as f32));
        // A span to the last row keeps steep parts joined.
        canvas.rect(rect.x + column, y.min(last), 1, (y - last).abs() + 1, ink);
        last = y;
    }
}

/// Plots a fixed 0..100 history line, or one right-edge tick.
pub(super) fn plot_history(canvas: &mut Canvas, rect: Rect, points: &[u8], ink: u32) {
    if rect.w < 1 || rect.h < 1 || points.is_empty() {
        return;
    }
    if points.len() == 1 || rect.w < 2 {
        let value = f32::from(points[points.len() - 1]).min(100.0);
        let y = rect.bottom() - 1 - ((rect.h - 1) as f32 * value / 100.0).round() as i32;
        canvas.rect(rect.right() - 1, y, 1, 1, ink);
        return;
    }
    plot(canvas, rect, points, ink);
}

pub(super) fn pad_top(canvas: &mut Canvas, pad: &Pad) {
    let colors = canvas.palette;
    panel(canvas, TOP_CARD);
    let on = |bits: u32| pad.held & bits != 0;
    let chip = |canvas: &mut Canvas, rect: Rect, label: &str, is_on: bool| {
        pill::draw(canvas, rect, label, pill::chip(colors, is_on, colors.inset));
    };
    chip(canvas, rect(18, 32, 44, 18), "L", on(L));
    chip(canvas, rect(66, 32, 44, 18), "ZL", on(ZL));
    chip(canvas, rect(290, 32, 44, 18), "ZR", on(ZR));
    chip(canvas, rect(338, 32, 44, 18), "R", on(R));

    stick(canvas, (64, 92), 26, pad.circle, on(CIRCLE));
    for (x, y, bit, arrow) in [(55, 136, UP, "↑"), (55, 176, DOWN, "↓"), (35, 156, LEFT, "←"), (75, 156, RIGHT, "→")]
    {
        let (fill, ink) = if on(bit) { (colors.chosen, colors.on_chosen) } else { (colors.inset, colors.muted_text) };
        canvas.round_rect(x, y, ARROW_SIDE, ARROW_SIDE, SMALL_RADIUS, fill);
        put_mid(canvas, Text::Compact.inked(ink), rect(x, y, ARROW_SIDE, ARROW_SIDE), arrow);
    }

    stick(canvas, (300, 74), 12, pad.stick, on(STICK));
    for (x, y, bit, label) in [(346, 80, X, "X"), (346, 124, B, "B"), (324, 102, Y, "Y"), (368, 102, A, "A")] {
        let (fill, ink) = if on(bit) { (colors.chosen, colors.on_chosen) } else { (colors.inset, colors.muted_text) };
        canvas.circle(x, y, LETTER_RADIUS, fill);
        let side = 2 * LETTER_RADIUS;
        put_mid(canvas, Text::Compact.inked(ink), rect(x - LETTER_RADIUS, y - LETTER_RADIUS, side, side), label);
    }
    chip(canvas, rect(300, 156, 82, 18), "START", on(START));
    chip(canvas, rect(300, 180, 82, 18), "SELECT", on(SELECT));
    chip(canvas, rect(159, 180, 82, 18), "HOME", pad.is_home_held);

    slider(canvas, 66, Label::PadDepth, pad.slider);
    slider(canvas, 108, Label::PadVolume, pad.volume);
}

/// A stick's ring, and the knob where the stick is.
fn stick(canvas: &mut Canvas, (centre_x, centre_y): (i32, i32), radius: i32, at: (i16, i16), is_lit: bool) {
    let colors = canvas.palette;
    canvas.circle(centre_x, centre_y, radius, colors.outline);
    canvas.circle(centre_x, centre_y, radius - 2, colors.panel);
    let reach = radius * 6 / 10;
    let x = centre_x + i32::from(at.0).clamp(-160, 160) * reach / 160;
    let y = centre_y - i32::from(at.1).clamp(-160, 160) * reach / 160;
    canvas.circle(x, y, radius * 4 / 10, if is_lit { colors.chosen } else { colors.muted_text });
}

fn slider(canvas: &mut Canvas, y: i32, label: Label, percent: u8) {
    let colors = canvas.palette;
    canvas.text(Text::Caption, SLIDER_LEFT, below(Text::Value, y), canvas.label(label));
    let value = canvas.language.fill(Label::PercentBold, &[&percent.to_string()]);
    canvas.text_right(Text::Value, SLIDER_RIGHT, below(Text::Value, y), &value);
    let track = rect(SLIDER_LEFT, y + SLIDER_BAR_TOP, SLIDER_RIGHT - SLIDER_LEFT, SLIDER_BAR_HEIGHT);
    bar::progress(canvas, track, f32::from(percent) / 100.0, colors.progress);
}

/// The button test: its mark lies over everything.
impl Page for Pad {
    fn shape(&self, _: Locale) -> Shape<'_> {
        Shape::bare()
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        pad_bottom(canvas, self);
    }

    fn frame(&self) -> Frame {
        Frame::Whole
    }

    fn touch(&self, _: Language, x: i32, y: i32) -> Option<Touch> {
        button::hit(&[exit("")], x, y)
    }
}

#[optimize(size)]
fn pad_bottom(canvas: &mut Canvas, pad: &Pad) {
    let colors = canvas.palette;
    canvas.text(
        Text::Title,
        HEADER_LEFT,
        middle_baseline(Text::Title, 0, HEADER_HEIGHT),
        canvas.label(Label::HeadButtonTest),
    );
    button::draw(canvas, &exit(canvas.label(Label::ButtonExit)));

    panel(canvas, PAD_CARD);
    let pair = |(x, y): (i16, i16)| format!("{x:+04} {y:+04}");
    let touch = pad.touch.map_or_else(|| UNKNOWN.to_string(), |(x, y)| format!("{x:03} {y:03}"));
    let rows = [
        (canvas.label(Label::PadCircle), pair(pad.circle)),
        (canvas.label(Label::PadStick), pair(pad.stick)),
        (canvas.label(Label::PadTouch), touch),
    ];
    for (i, (label, value)) in rows.iter().enumerate() {
        let base = below(Text::Value, PAD_ROWS_TOP + i as i32 * PAD_ROW_PITCH);
        canvas.text(Text::Caption, PAD_LEFT, base, label);
        canvas.text_right(Text::Value, PAD_RIGHT, base, value);
    }
    motion::card(canvas, &pad.motion);
    // Drawn last: the mark shows over everything.
    if let Some((x, y)) = pad.touch {
        let (x, y) = (i32::from(x), i32::from(y));
        canvas.rect(0, y, BOTTOM.0, HAIRLINE, colors.accent);
        canvas.rect(x, 0, HAIRLINE, BOTTOM.1, colors.accent);
        canvas.circle(x, y, TOUCH_RADIUS, colors.accent);
    }
}

/// The exit button; it answers as B.
fn exit(label: &str) -> Button<'_> {
    Button::new(Key::B, label, Look::Chord(Tint::Plain, &EXIT_KEYS), EXIT)
}
