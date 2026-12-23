//! Optional CPU and RAM gauges in the top status bar.

use crate::canvas::Canvas;
use crate::model::{MarkBand, MarkGauge, StatusMarks};
use crate::palette::Palette;

/// Mark size, gap between marks, and pair width.
pub(super) const MARK_SIDE: i32 = 12;
pub(super) const MARKS_GAP: i32 = 4;
pub(super) const MARKS_WIDTH: i32 = 2 * MARK_SIDE + MARKS_GAP;
/// Top edge in the bar: rows 3 through 14.
pub(super) const MARK_TOP: i32 = 3;

/// Five-by-seven letter at the left of each mark.
const LETTER_W: i32 = 5;
const LETTER_H: i32 = 7;
const LETTER_TOP: i32 = (MARK_SIDE - LETTER_H) / 2;
/// Five-by-twelve vertical gauge at the right of each mark.
const GAUGE_OFFSET: i32 = 7;
const GAUGE_W: i32 = 5;
const FILL_W: i32 = 3;
const FILL_ROWS: i32 = 10;

/// One-pixel stroked 5x7 letter bitmaps, bit 4 on the left.
const LETTER_C: [u8; 7] = [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110];
const LETTER_R: [u8; 7] = [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001];

/// Draws CPU first, then RAM, four pixels apart from `x`.
pub(super) fn draw(canvas: &mut Canvas, x: i32, marks: StatusMarks) {
    draw_one(canvas, x, LETTER_C, marks.cpu);
    draw_one(canvas, x + MARK_SIDE + MARKS_GAP, LETTER_R, marks.ram);
}

/// Colour of a known gauge band.
pub(super) fn band_ink(colors: &Palette, band: MarkBand) -> u32 {
    match band {
        MarkBand::Normal => colors.accent,
        MarkBand::Warning => colors.warning,
        MarkBand::Error => colors.error,
    }
}

fn draw_one(canvas: &mut Canvas, x: i32, glyph: [u8; 7], gauge: Option<MarkGauge>) {
    let colors = canvas.palette;
    let (ink, outline) = match gauge {
        Some(value) => (band_ink(colors, value.band), colors.track),
        None => (colors.muted_text, colors.muted_text),
    };
    draw_letter(canvas, x, MARK_TOP + LETTER_TOP, glyph, ink);
    let (gx, gy) = (x + GAUGE_OFFSET, MARK_TOP);
    canvas.rect(gx, gy, GAUGE_W, 1, outline);
    canvas.rect(gx, gy + MARK_SIDE - 1, GAUGE_W, 1, outline);
    canvas.rect(gx, gy, 1, MARK_SIDE, outline);
    canvas.rect(gx + GAUGE_W - 1, gy, 1, MARK_SIDE, outline);
    if let Some(value) = gauge {
        let fill = i32::from(value.rows.min(FILL_ROWS as u8));
        if fill > 0 {
            canvas.rect(gx + 1, gy + 1 + FILL_ROWS - fill, FILL_W, fill, ink);
        }
    }
}

fn draw_letter(canvas: &mut Canvas, x: i32, y: i32, glyph: [u8; 7], ink: u32) {
    for (row, &bits) in glyph.iter().enumerate() {
        for col in 0..LETTER_W {
            if bits & (1 << (LETTER_W - 1 - col)) != 0 {
                canvas.rect(x + col, y + row as i32, 1, 1, ink);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::TOP;
    use super::super::super::measure::{COLUMN_GAP, STATUS_HEIGHT};
    use super::super::{BATTERY, CLOCK_RIGHT, GAP, draw as draw_bar, fit_marks_and_tags, places, status_marks_fit};
    use super::*;
    use crate::lang::{Label, Language};
    use crate::model::{Status, WebAccess};
    use crate::palette::{DARK, Theme, ThemePalette};

    fn packed(rgb: u32) -> u16 {
        let mut dot = Canvas::new(1, 1);
        dot.clear(rgb);
        dot.pixel(0, 0)
    }

    fn bar(date: &str, clock: &str) -> Status {
        Status {
            version: "0.25.25".into(),
            date: date.into(),
            clock: clock.into(),
            battery: Some(100),
            is_charging: false,
            wifi: 3,
            is_debug: true,
            has_nand_access: true,
            web: WebAccess::Pin,
            marks: None,
        }
    }

    fn render(status: &Status, palette: &'static Palette) -> Canvas {
        let mut canvas = Canvas::new(TOP.0, STATUS_HEIGHT);
        canvas.set_palette(palette);
        draw_bar(&mut canvas, status);
        canvas
    }

    #[test]
    fn status_marks_default_off_preserves_the_existing_bar() {
        assert_eq!(Status::default().marks, None);
        let plain = bar("2026-11-27", "15:07");
        let at = places(&plain, &DARK, Language::DEFAULT);
        assert_eq!(at.marks, None);
        let first = render(&plain, &DARK);
        let second = render(&Status { marks: None, ..plain }, &DARK);
        assert_eq!(first.pixels(), second.pixels());
    }

    #[test]
    fn status_marks_replace_date_without_moving_clock_wifi_or_battery() {
        let date = crate::every_date::all().into_iter().next().unwrap();
        let clock = "11:59:59 PM";
        let off = bar(&date, clock);
        let on = Status { marks: Some(StatusMarks::from_percents(Some(42), Some(63))), ..off.clone() };
        let at_off = places(&off, &DARK, Language::DEFAULT);
        let at_on = places(&on, &DARK, Language::DEFAULT);
        assert_eq!(at_off.date, at_on.date);
        assert_eq!(at_on.marks, Some(at_on.date - MARKS_WIDTH));
        assert_eq!(MARKS_WIDTH, 28);
        let (before, after) = (render(&off, &DARK), render(&on, &DARK));
        // Clock, Wi-Fi and battery pixels remain identical.
        let clock_left = at_on.date + GAP;
        for y in 0..STATUS_HEIGHT {
            for x in clock_left..TOP.0 {
                assert_eq!(before.pixel(x, y), after.pixel(x, y), "right side moved at {x},{y}");
            }
        }
        // Date region before marks stays bar background.
        let marks_x = at_on.marks.unwrap();
        for y in 0..STATUS_HEIGHT {
            for x in at_on.left + 1..marks_x {
                assert_eq!(after.pixel(x, y), packed(DARK.bar), "stale pixel at {x},{y}");
            }
        }
        assert_eq!(BATTERY.right() + 2, TOP.0 - 8);
        assert_eq!(CLOCK_RIGHT, 349);
    }

    #[test]
    fn status_marks_fit_the_tightest_real_formats_with_both_pills() {
        let widest = crate::every_date::all().into_iter().max_by_key(|date| crate::font::SMALL.width(date)).unwrap();
        let clock = "11:59:59 PM";
        let status = Status { marks: Some(StatusMarks::from_percents(Some(50), Some(62))), ..bar(&widest, clock) };
        let at = places(&status, &DARK, Language::DEFAULT);
        let labels = at.tags.map(|tag| tag.map(|tag| tag.label));
        assert_eq!(labels, [None, Some(Label::NandPill), Some(Label::StatusDebug)]);
        let marks_x = at.marks.expect("marks fit");
        assert_eq!(marks_x - at.left, 52);
    }

    #[test]
    fn status_marks_survive_the_synthetic_long_date_and_long_version() {
        let status = Status {
            version: "99.99.99-extra-long-build".into(),
            marks: Some(StatusMarks::from_percents(Some(40), Some(75))),
            ..bar("Wednesday, September 30, 2026", "12:59:59 PM")
        };
        let at = places(&status, &DARK, Language::DEFAULT);
        let marks_x = at.marks.expect("marks fit without the synthetic date");
        assert!(at.left + GAP <= marks_x, "left {} overlaps marks {marks_x}", at.left);
        let canvas = render(&status, &DARK);
        // Bar background separates pills, marks and clock.
        for y in 0..STATUS_HEIGHT {
            assert_eq!(canvas.pixel(marks_x - 1, y), packed(DARK.bar));
            assert_eq!(canvas.pixel(marks_x + MARKS_WIDTH, y), packed(DARK.bar));
        }
    }

    #[test]
    fn access_pills_outrank_optional_status_marks() {
        let open = Status {
            web: WebAccess::Open,
            marks: Some(StatusMarks::from_percents(Some(55), Some(80))),
            ..bar("2026-11-27", "12:59:59 PM")
        };
        let at = places(&open, &DARK, Language::DEFAULT);
        let labels = at.tags.map(|tag| tag.map(|tag| tag.label));
        // Wide NAND narrows before marks; safety pills stay whole.
        assert_eq!(labels, [Some(Label::StatusNoPin), Some(Label::NandPillShort), Some(Label::StatusDebug)]);
        let marks_x = at.marks.expect("marks still fit beside narrowed NAND");
        assert_eq!(marks_x - at.left, 39);
        assert!(status_marks_fit(&open, Language::DEFAULT));
        // Short clock keeps all three wide pills and marks.
        let short_clock = Status { clock: "14:05".into(), ..open.clone() };
        let at_short = places(&short_clock, &DARK, Language::DEFAULT);
        assert_eq!(
            at_short.tags.map(|tag| tag.map(|tag| tag.label)),
            [Some(Label::StatusNoPin), Some(Label::NandPill), Some(Label::StatusDebug)]
        );
        assert!(at_short.marks.is_some());
        // Maximum version and long clock keep pills clear.
        let max_version = Status { version: "63.63.15".into(), ..open };
        let at_max = places(&max_version, &DARK, Language::DEFAULT);
        assert_eq!(
            at_max.tags.map(|tag| tag.map(|tag| tag.label)),
            [Some(Label::StatusNoPin), Some(Label::NandPillShort), Some(Label::StatusDebug)]
        );
        assert_eq!(at_max.marks.unwrap() - at_max.left, 32);
        // Negative room after safety pills drops the pair.
        let (picked, fitted) = fit_marks_and_tags([260, 250, 245], 248);
        assert_eq!((picked, fitted), (2, None));
        let (picked, fitted) = fit_marks_and_tags([250, 244, 244], 248);
        assert_eq!((picked, fitted), (2, Some(248)));
        let (picked, fitted) = fit_marks_and_tags([239, 210, 170], 248);
        assert_eq!((picked, fitted), (0, Some(248)));
        let (picked, fitted) = fit_marks_and_tags([241, 208, 164], 248);
        assert_eq!((picked, fitted), (1, Some(248)));
        assert_eq!(COLUMN_GAP, 8);
    }

    #[test]
    fn mark_thresholds_use_accent_warning_and_error_at_70_and_90() {
        let cases = [
            (69, MarkBand::Normal, 7),
            (70, MarkBand::Warning, 7),
            (89, MarkBand::Warning, 9),
            (90, MarkBand::Error, 9),
        ];
        for (percent, band, rows) in cases {
            let gauge = MarkGauge::from_percent(percent);
            assert_eq!((gauge.band, gauge.rows), (band, rows), "{percent}%");
        }
        for theme in Theme::ALL {
            let colors = theme.palette();
            for (percent, expected) in
                [(69, colors.accent), (70, colors.warning), (89, colors.warning), (90, colors.error)]
            {
                let status = Status {
                    marks: Some(StatusMarks::from_percents(Some(percent), Some(percent))),
                    ..bar("2026-11-27", "14:05")
                };
                let at = places(&status, colors, Language::DEFAULT);
                let x = at.marks.unwrap();
                let canvas = render(&status, colors);
                // Bottom fill row uses the threshold colour role.
                assert_eq!(
                    canvas.pixel(x + GAUGE_OFFSET + 1, MARK_TOP + FILL_ROWS),
                    packed(expected),
                    "{theme:?} {percent}"
                );
                assert_eq!(
                    canvas.pixel(x + MARK_SIDE + MARKS_GAP + GAUGE_OFFSET + 1, MARK_TOP + FILL_ROWS),
                    packed(expected),
                    "{theme:?} {percent}"
                );
            }
        }
    }

    #[test]
    fn mark_fill_has_ten_rows_and_clamps_at_both_ends() {
        assert_eq!(MarkGauge::from_percent(0).rows, 0);
        for percent in 1..=10 {
            assert_eq!(MarkGauge::from_percent(percent).rows, 1, "{percent}%");
        }
        assert_eq!(MarkGauge::from_percent(100).rows, 10);
        assert_eq!(MarkGauge::from_percent(255), MarkGauge { rows: 10, band: MarkBand::Error });
        // Hand-built out-of-range row count stays inside the 12x12 cell.
        let status = Status {
            marks: Some(StatusMarks {
                cpu: Some(MarkGauge { rows: 0, band: MarkBand::Normal }),
                ram: Some(MarkGauge { rows: 99, band: MarkBand::Error }),
            }),
            ..bar("2026-11-27", "14:05")
        };
        let at = places(&status, &DARK, Language::DEFAULT);
        let x = at.marks.unwrap();
        let canvas = render(&status, &DARK);
        let (bar_ink, err_ink, track_ink) = (packed(DARK.bar), packed(DARK.error), packed(DARK.track));
        // CPU at 0% has empty interior and track outline.
        for row in 0..FILL_ROWS {
            assert_eq!(canvas.pixel(x + GAUGE_OFFSET + 2, MARK_TOP + 1 + row), bar_ink);
        }
        assert_eq!(canvas.pixel(x + GAUGE_OFFSET, MARK_TOP), track_ink);
        // Clamped RAM fills ten rows inside the 12x12 cell.
        let ram_x = x + MARK_SIDE + MARKS_GAP;
        for row in 0..FILL_ROWS {
            assert_eq!(canvas.pixel(ram_x + GAUGE_OFFSET + 2, MARK_TOP + 1 + row), err_ink);
        }
        for dx in 0..MARKS_WIDTH {
            assert_eq!(canvas.pixel(x + dx, MARK_TOP - 1), bar_ink);
            assert_eq!(canvas.pixel(x + dx, MARK_TOP + MARK_SIDE), bar_ink);
        }
    }

    #[test]
    fn unknown_marks_use_muted_text_without_a_fill() {
        let status = Status { marks: Some(StatusMarks::default()), ..bar("2026-11-27", "14:05") };
        let at = places(&status, &DARK, Language::DEFAULT);
        let x = at.marks.unwrap();
        let canvas = render(&status, &DARK);
        let (muted, bg) = (packed(DARK.muted_text), packed(DARK.bar));
        for origin in [x, x + MARK_SIDE + MARKS_GAP] {
            assert_eq!(canvas.pixel(origin + GAUGE_OFFSET, MARK_TOP), muted);
            assert_eq!(canvas.pixel(origin + GAUGE_OFFSET + GAUGE_W - 1, MARK_TOP + MARK_SIDE - 1), muted);
            for row in 0..FILL_ROWS {
                for col in 0..FILL_W {
                    assert_eq!(canvas.pixel(origin + GAUGE_OFFSET + 1 + col, MARK_TOP + 1 + row), bg);
                }
            }
        }
    }

    #[test]
    fn status_marks_stay_clear_of_pills_in_pseudo_language() {
        let cases = [
            Status {
                version: "63.63.15".into(),
                web: WebAccess::Open,
                marks: Some(StatusMarks::from_percents(Some(62), Some(94))),
                ..bar("2026-11-27", "12:59:59 PM")
            },
            Status {
                version: "99.99.99-extra-long".into(),
                web: WebAccess::Open,
                marks: Some(StatusMarks::from_percents(Some(62), Some(94))),
                ..bar("2026-11-27", "12:59:59 PM extra")
            },
        ];
        let bg = packed(DARK.bar);
        for status in cases {
            assert!(status_marks_fit(&status, Language::PSEUDO));
            let at = places(&status, &DARK, Language::PSEUDO);
            let marks_x = at.marks.expect("marks fit in pseudo");
            assert!(at.left + GAP <= marks_x, "left {} overlaps marks {marks_x}", at.left);
            let mut canvas = Canvas::new(TOP.0, STATUS_HEIGHT);
            canvas.set_palette(&DARK);
            canvas.set_language(Language::PSEUDO);
            draw_bar(&mut canvas, &status);
            for y in 0..STATUS_HEIGHT {
                for x in at.left..marks_x {
                    assert_eq!(canvas.pixel(x, y), bg, "pill overlaps marks at {x},{y}");
                }
                for x in marks_x + MARKS_WIDTH..marks_x + MARKS_WIDTH + GAP {
                    assert_eq!(canvas.pixel(x, y), bg, "marks overlap clock at {x},{y}");
                }
            }
        }
    }
}
