//! Cards: panels, readings, facts, and icons in their frames.

use super::bar;
use super::ink;
use super::measure::{
    CARD_PADDING, CARD_RADIUS, COLUMN_GAP, GROUP_GAP, ICON_FRAME_RADIUS, TEXT_GAP, TITLE_ICON, TITLE_PLACEHOLDER,
    TOP_CARD,
};
use super::parts::{Rect, blit, rect};
use super::writing::{below, clip, put, put_right, squeeze};
use crate::canvas::{Canvas, Edges};
use crate::font::Cut;
use crate::model::{Fact, Gauge, Icon, Panel, Tone};
use crate::text::Text;

/// A card of readings: its width, rows and padding.
pub(super) const GAUGE_WIDTH: i32 = 188;
const GAUGE_TITLE_TOP: i32 = 6;
const GAUGE_ROWS_TOP: i32 = 22;
const GAUGE_PITCH: i32 = 17;
/// Rows a card may add by closing its pitch.
const GAUGE_EXTRA: usize = 1;
/// Below the last row of readings.
const GAUGE_FOOT: i32 = 5;
const GAUGE_LABEL_ROOM: i32 = 80;
/// Where a reading's bar may start, and its least width.
const GAUGE_BAR_LEFT: i32 = 66;
const GAUGE_BAR_LEAST: i32 = 12;
const GAUGE_BAR_HEIGHT: i32 = bar::SLIM;
/// From a reading's baseline up to its bar.
const GAUGE_BAR_RISE: i32 = 6;
/// Seven-pixel history track: `base - 8` through `base - 2`.
const HISTORY_HEIGHT: i32 = 7;
const HISTORY_RISE: i32 = 8;
/// A fact's label baseline, and its value below the label.
const FACT_LABEL_DROP: i32 = 10;
pub(super) const VALUE_DROP: i32 = 15;
/// The top card's title, then its rows of facts.
pub(super) const FACT_TITLE_TOP: i32 = 34;
pub(super) const FACT_TOP: i32 = 52;
pub(super) const FACT_PITCH: i32 = 16;

/// Facts side by side, `FACTS_GAP` apart.
const FACTS_GAP: i32 = 20;

/// A card, with the rim a theme gives its cards.
pub(super) fn panel(canvas: &mut Canvas, rect: Rect) {
    let colors = canvas.palette;
    canvas.round_rect(rect.x, rect.y, rect.w, rect.h, CARD_RADIUS, colors.panel);
    if colors.card_rim != colors.panel {
        let edges = Edges { light: colors.card_rim, shade: colors.card_rim };
        canvas.rim(rect.x, rect.y, rect.w, rect.h, CARD_RADIUS, edges);
    }
}

/// An icon's frame: its corners and fill.
pub(super) fn icon_frame(canvas: &mut Canvas, rect: Rect, radius: i32, fill: u32) {
    canvas.round_rect(rect.x, rect.y, rect.w, rect.h, radius, fill);
}

/// A titled card of readings with room for `rows`.
pub(super) fn gauges(canvas: &mut Canvas, x: i32, y: i32, gauge_panel: &Panel, rows: usize) {
    let colors = canvas.palette;
    let (left, end) = (x + CARD_PADDING, x + GAUGE_WIDTH - CARD_PADDING);
    panel(canvas, rect(x, y, GAUGE_WIDTH, GAUGE_ROWS_TOP + GAUGE_FOOT + GAUGE_PITCH * rows as i32));
    let head = below(Text::Detail, y + GAUGE_TITLE_TOP);
    let note = Text::Caption.width(&gauge_panel.note);
    put_right(canvas, Text::Caption, end, head, note, &gauge_panel.note);
    let room = if note > 0 { end - left - note - TEXT_GAP } else { end - left };
    put(canvas, Text::Caption, left, head, room, &gauge_panel.title);
    // Where a row's bar could run, between label and value.
    let span = |gauge: &Gauge| {
        let label = left + Text::Caption.width(&gauge.label).min(GAUGE_LABEL_ROOM);
        let value = end - Text::Compact.width(&gauge.value).min(end - TEXT_GAP - label);
        (label.max(x + GAUGE_BAR_LEFT) + TEXT_GAP, value - TEXT_GAP)
    };
    // The bars and history lines share one horizontal span.
    let shown = gauge_panel.rows.len().clamp(rows, rows + GAUGE_EXTRA);
    let pitch = GAUGE_PITCH * rows as i32 / shown as i32;
    let plotted = gauge_panel.rows.iter().take(shown).filter(|gauge| gauge.level.is_some() || gauge.history.is_some());
    let track = plotted.map(span).reduce(|merged, next| (merged.0.max(next.0), merged.1.min(next.1)));
    let track = track.filter(|(from, to)| to - from >= GAUGE_BAR_LEAST);
    for (i, gauge) in gauge_panel.rows.iter().take(shown).enumerate() {
        let base = below(Text::Value, y + GAUGE_ROWS_TOP + i as i32 * pitch);
        let label = put(canvas, Text::Caption, left, base, GAUGE_LABEL_ROOM, &gauge.label);
        put_right(
            canvas,
            Text::Compact.inked(colors.tone(gauge.tone)),
            end,
            base,
            end - TEXT_GAP - label,
            &gauge.value,
        );
        let fill = match gauge.tone {
            Tone::Plain | Tone::Muted | Tone::Heading => colors.progress,
            tone => colors.tone(tone),
        };
        if let (Some(points), Some((from, to))) = (&gauge.history, track) {
            let area = rect(from, base - HISTORY_RISE, to - from, HISTORY_HEIGHT);
            canvas.rect(area.x, area.y, area.w, area.h, colors.inset);
            super::diag::plot_history(canvas, area, points, fill);
        } else if let (Some(level), Some((from, to))) = (gauge.level, track) {
            let area = rect(from, base - GAUGE_BAR_RISE, to - from, GAUGE_BAR_HEIGHT);
            bar::progress(canvas, area, f32::from(level.min(100)) / 100.0, fill);
        }
    }
}

/// A small label over a bold value `drop` pixels lower.
pub(super) fn fact(canvas: &mut Canvas, (x, y, w): (i32, i32, i32), drop: i32, pair: (&str, &str), ink: u32) {
    put(canvas, Text::Caption, x, y + FACT_LABEL_DROP, w, pair.0);
    put(canvas, Text::Value.inked(ink), x, y + FACT_LABEL_DROP + drop, w, pair.1);
}

/// Where values start: past the widest label, keeping half.
pub(super) fn label_column<'a>((left, right): (i32, i32), labels: impl IntoIterator<Item = &'a str>) -> i32 {
    let widest = labels.into_iter().map(|label| Text::Detail.width(label)).max().unwrap_or(0);
    (left + widest + GROUP_GAP).min(left + (right - left) / 2)
}

/// The top screen's card of labels and values.
pub(super) fn fact_card<'a>(
    canvas: &mut Canvas,
    title: &str,
    rows: impl Iterator<Item = (&'a str, &'a str, u32)> + Clone,
    cut: Cut,
) {
    let (left, right) = (TOP_CARD.x + CARD_PADDING, TOP_CARD.right() - CARD_PADDING);
    let room = label_column((left, right), rows.clone().map(|row| row.0)) - GROUP_GAP - left;
    panel(canvas, TOP_CARD);
    canvas.text(Text::Caption, left, below(Text::Detail, FACT_TITLE_TOP), title);
    for (i, (label, value, ink)) in rows.enumerate() {
        let base = below(Text::Value, FACT_TOP + i as i32 * FACT_PITCH);
        let x = put(canvas, Text::Caption, left, base, room, label);
        canvas.text_right(Text::Value.inked(ink), right, base, &clip(Text::Value, value, right - COLUMN_GAP - x, cut));
    }
}

/// A label over a bold value.
pub(super) fn fact_at(canvas: &mut Canvas, (x, y, w): (i32, i32, i32), pair: (&str, &str), ink: u32) {
    put(canvas, Text::Caption, x, below(Text::Detail, y), w, pair.0);
    put(canvas, Text::Value.inked(ink), x, below(Text::Value, y + VALUE_DROP), w, pair.1);
}

/// Facts side by side from `x`, narrowed to fit `room`.
pub(super) fn facts_across(canvas: &mut Canvas, facts: &[Fact], (x, y, room): (i32, i32, i32)) {
    let colors = canvas.palette;
    let mut widths: Vec<i32> =
        facts.iter().map(|fact| Text::Caption.width(&fact.label).max(Text::Value.width(&fact.value))).collect();
    squeeze(&mut widths, room - FACTS_GAP * facts.len().saturating_sub(1) as i32);
    let mut x = x;
    for (fact, w) in facts.iter().zip(&widths) {
        fact_at(canvas, (x, y, *w), (&fact.label, &fact.value), colors.tone(fact.tone));
        x += w + FACTS_GAP;
    }
}

/// A title's icon in its frame, or the placeholder.
pub(super) fn title_thumb(canvas: &mut Canvas, rect: Rect, icon: Option<&Icon>) {
    let (colors, glyph) = (canvas.palette, TITLE_PLACEHOLDER);
    icon_frame(canvas, rect, ICON_FRAME_RADIUS, colors.frame);
    let (x, y) = (rect.x + (rect.w - TITLE_ICON) / 2, rect.y + (rect.h - TITLE_ICON) / 2);
    if !icon.is_some_and(|pixels| blit(canvas, x, y, TITLE_ICON, pixels)) {
        ink::icon(
            canvas,
            ink::PAD,
            rect.x + (rect.w - glyph) / 2,
            rect.y + (rect.h - glyph) / 2,
            glyph,
            colors.muted_text,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::DARK;

    fn packed(rgb: u32) -> u16 {
        let mut dot = Canvas::new(1, 1);
        dot.clear(rgb);
        dot.pixel(0, 0)
    }

    #[test]
    fn memory_history_starts_empty_and_draws_after_two_samples() {
        let panel_model = Panel::new(
            "Memory",
            vec![
                Gauge::new("Application", "64 / 124 MB").with_history(Vec::new()),
                Gauge::new("System", "70 / 100 MB").with_history(vec![50]),
                Gauge::new("Base", "26 / 32 MB").with_history(vec![0, 200]),
            ],
        );
        let mut canvas = Canvas::new(GAUGE_WIDTH + 16, 100);
        canvas.set_palette(&DARK);
        gauges(&mut canvas, 8, 8, &panel_model, 3);
        let (inset, line, card) = (packed(DARK.inset), packed(DARK.progress), packed(DARK.panel));
        let count = |row: usize, ink: u16| {
            let base = below(Text::Value, 8 + GAUGE_ROWS_TOP + row as i32 * GAUGE_PITCH);
            let mut found = 0;
            for y in base - HISTORY_RISE..base - HISTORY_RISE + HISTORY_HEIGHT {
                for x in 8 + GAUGE_BAR_LEFT..8 + GAUGE_WIDTH - CARD_PADDING {
                    if canvas.pixel(x, y) == ink {
                        found += 1;
                    }
                }
            }
            found
        };
        assert!(count(0, inset) > 0 && count(0, line) == 0, "zero points draw only the inset track");
        assert!(count(1, inset) > 0 && count(1, line) == 1, "one point draws a single tick");
        assert!(count(2, line) >= 20, "two points draw across the span");
        // Top and bottom boundaries stay inside the seven-pixel track.
        let base = below(Text::Value, 8 + GAUGE_ROWS_TOP + 2 * GAUGE_PITCH);
        let top_y = base - HISTORY_RISE;
        for x in 8 + GAUGE_BAR_LEFT..8 + GAUGE_WIDTH - CARD_PADDING {
            assert_ne!(canvas.pixel(x, top_y - 1), line);
            assert_ne!(canvas.pixel(x, top_y + HISTORY_HEIGHT), line);
            assert!(canvas.pixel(x, top_y - 1) != inset || canvas.pixel(x, base) == card);
        }
        // Out-of-range endpoints clamp before interpolation.
        let span: Vec<i32> = (8 + GAUGE_BAR_LEFT..8 + GAUGE_WIDTH - CARD_PADDING)
            .filter(|&x| (top_y..top_y + HISTORY_HEIGHT).any(|y| canvas.pixel(x, y) == line))
            .collect();
        let mid_x = span[span.len() / 2];
        assert_eq!(canvas.pixel(mid_x, top_y), inset, "midpoint must not saturate early");
        assert_eq!(canvas.pixel(mid_x, top_y + HISTORY_HEIGHT / 2), line);
    }

    #[test]
    fn gauge_tone_tints_value_text_and_progress_bar() {
        let toned = Panel::new(
            "Storage and power",
            vec![
                Gauge::new("HOME titles", "290 of 300").with_level(97).with_tone(Tone::Warn),
                Gauge::new("DSiWare", "40 of 40").with_level(100).with_tone(Tone::Bad),
                Gauge::new("SD card", "76.4 GB free").with_level(36),
                Gauge::new("NAND", "--").with_tone(Tone::Muted),
            ],
        );
        let plain = Panel::new(
            "Storage and power",
            vec![
                Gauge::new("HOME titles", "290 of 300").with_level(97),
                Gauge::new("DSiWare", "40 of 40").with_level(100),
                Gauge::new("SD card", "76.4 GB free").with_level(36),
                Gauge::new("NAND", "--"),
            ],
        );
        let mut canvas = Canvas::new(GAUGE_WIDTH + 16, 110);
        canvas.set_palette(&DARK);
        gauges(&mut canvas, 8, 8, &toned, 4);
        let mut plain_canvas = Canvas::new(GAUGE_WIDTH + 16, 110);
        plain_canvas.set_palette(&DARK);
        gauges(&mut plain_canvas, 8, 8, &plain, 4);

        let count_row = |row: usize, x_range: std::ops::Range<i32>, ink: u16| {
            let top = 8 + GAUGE_ROWS_TOP + row as i32 * GAUGE_PITCH;
            let mut found = 0;
            for y in top..top + GAUGE_PITCH {
                for x in x_range.clone() {
                    if canvas.pixel(x, y) == ink {
                        found += 1;
                    }
                }
            }
            found
        };
        let row_diff = |row: usize, x_range: std::ops::Range<i32>| {
            let top = 8 + GAUGE_ROWS_TOP + row as i32 * GAUGE_PITCH;
            let mut diffs = 0;
            for y in top..top + GAUGE_PITCH {
                for x in x_range.clone() {
                    if canvas.pixel(x, y) != plain_canvas.pixel(x, y) {
                        diffs += 1;
                    }
                }
            }
            diffs
        };
        let (warn, bad, prog) = (packed(DARK.warning), packed(DARK.error), packed(DARK.progress));
        let bar_and_val = 8 + GAUGE_BAR_LEFT..8 + GAUGE_WIDTH - CARD_PADDING;
        assert!(count_row(0, bar_and_val.clone(), warn) > 20);
        assert_eq!(count_row(0, bar_and_val.clone(), prog), 0);
        assert!(count_row(1, bar_and_val.clone(), bad) > 20);
        assert_eq!(count_row(1, bar_and_val.clone(), prog), 0);
        assert!(count_row(2, bar_and_val.clone(), prog) > 10);
        assert_eq!(row_diff(2, bar_and_val), 0);
        assert!(row_diff(3, 8 + 120..8 + GAUGE_WIDTH - CARD_PADDING) > 0);
    }
}
