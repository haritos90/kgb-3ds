//! The bar across the top screen: name, version, clock, battery.

mod marks;

use super::TOP;
use super::measure::{COLUMN_GAP, HAIRLINE, MARGIN, STATUS_HEIGHT, TIGHT_GAP};
use super::parts::{Rect, rect};
use super::pill::{self, Look, TAG_PADDING};
use super::writing::{clip, middle_baseline, put, put_right};
use crate::canvas::{Canvas, mix};
use crate::font::{Cut, Extent};
use crate::lang::app::NAME;
use crate::lang::{Label, Language};
use crate::model::{Status, WebAccess};
use crate::palette::{DARK, Palette};
use crate::text::Text;

/// Between the parts of the bar.
const GAP: i32 = TIGHT_GAP;
/// The version's room, and the pill's top and height.
const VERSION_ROOM: i32 = 56;
const PILL_TOP: i32 = 2;
const PILL_HEIGHT: i32 = 14;
/// The battery, its level inside: frame, corners, inset, tip.
const BATTERY: Rect = rect(368, 2, 22, 13);
const BATTERY_RADIUS: i32 = 2;
const BATTERY_INSET: i32 = 2;
/// Rows of ink in a digit.
const DIGIT_INK: i32 = 7;
const BATTERY_TIP: (i32, i32) = (2, 4);
/// Levels at or under these show as error or warning.
const BATTERY_EMPTY: i32 = 15;
const BATTERY_LOW: i32 = 30;
/// Wi-Fi bars: count, width, pitch, the lowest and each rise.
const WIFI_BARS: i32 = 3;
const WIFI_BAR_WIDTH: i32 = 3;
const WIFI_PITCH: i32 = 4;
const WIFI_LOWEST: i32 = 3;
const WIFI_RISE: i32 = 3;
const WIFI_BOTTOM: i32 = 14;
const WIFI_WIDTH: i32 = WIFI_PITCH * (WIFI_BARS - 1) + WIFI_BAR_WIDTH;
const CLOCK_ROOM: i32 = 76;
/// The clock ends left of the Wi-Fi bars.
const CLOCK_RIGHT: i32 = BATTERY.x - GAP - WIFI_WIDTH - GAP;

/// A tag after the version: its label, ink and fill.
#[derive(Clone, Copy)]
struct Tag {
    label: Label,
    ink: u32,
    fill: u32,
}
/// A bar's tags: no PIN, NAND access, then debug.
type Tags = [Option<Tag>; 3];

/// The tags to try, each narrower; NAND access implies debug.
fn choices(status: &Status, colors: &Palette) -> [Tags; 3] {
    // Anyone on the network gets in: filled, as a warning.
    let open = (status.web == WebAccess::Open).then_some(Tag {
        label: Label::StatusNoPin,
        ink: colors.on_warning,
        fill: colors.warning,
    });
    // NAND access fills its pill; it is the dangerous mode.
    let nand = |label| status.has_nand_access.then_some(Tag { label, ink: colors.on_nand, fill: colors.nand });
    let debug = status.is_debug.then_some(Tag { label: Label::StatusDebug, ink: colors.warning, fill: colors.tag });
    let alone = debug.filter(|_| !status.has_nand_access);
    [
        [open, nand(Label::NandPill), debug],
        [open, nand(Label::NandPillShort), debug],
        [open, nand(Label::NandPillShort), alone],
    ]
}

fn pill_w(text: &str) -> i32 {
    Text::Tiny.face().extent(text).map_or(0, Extent::width) + TAG_PADDING
}

/// Where texts go; the tags narrow before the date clips.
struct Places {
    version: i32,
    tags: Tags,
    /// Where the left part ends and the date ends.
    left: i32,
    date: i32,
    /// Left edge of the optional CPU and RAM pair.
    marks: Option<i32>,
}

/// Picks pill width choice and whether marks fit before `marks_x`.
fn fit_marks_and_tags(ends: [i32; 3], marks_x: i32) -> (usize, Option<i32>) {
    let picked = (0..2).find(|&i| ends[i] <= marks_x - COLUMN_GAP).unwrap_or(2);
    let placed = (ends[picked] + GAP <= marks_x).then_some(marks_x);
    (picked, placed)
}

fn places(status: &Status, colors: &Palette, language: Language) -> Places {
    places_for(status, status.marks.is_some(), colors, language)
}

fn places_for(status: &Status, has_marks: bool, colors: &Palette, language: Language) -> Places {
    let version = MARGIN + Text::Compact.width(NAME) + GAP;
    let version_end = version + Text::Fine.width(&clip(Text::Fine, &status.version, VERSION_ROOM, Cut::End));
    let date = CLOCK_RIGHT - Text::Caption.width(&clip(Text::Caption, &status.clock, CLOCK_ROOM, Cut::End)) - GAP;
    let end =
        |tags: &Tags| tags.iter().flatten().fold(version_end, |end, tag| end + GAP + pill_w(language.text(tag.label)));
    let choices = choices(status, colors);
    if has_marks {
        let ends = [end(&choices[0]), end(&choices[1]), end(&choices[2])];
        let (picked, marks) = fit_marks_and_tags(ends, date - marks::MARKS_WIDTH);
        return Places { version, tags: choices[picked], left: ends[picked], date, marks };
    }
    let date_left = date - Text::Caption.width(&status.date) - COLUMN_GAP;
    let [wide, shorter, narrowest] = choices;
    let tags = [wide, shorter].into_iter().find(|tags| end(tags) <= date_left).unwrap_or(narrowest);
    Places { version, tags, left: end(&tags), date, marks: None }
}

/// Whether the bar fits the CPU and RAM marks.
pub fn status_marks_fit(status: &Status, language: Language) -> bool {
    places_for(status, true, &DARK, language).marks.is_some()
}

pub(super) fn draw(canvas: &mut Canvas, status: &Status) {
    let colors = canvas.palette;
    canvas.rect(0, 0, TOP.0, STATUS_HEIGHT, colors.bar);
    let (fine, small, label) = (
        middle_baseline(Text::Fine, 0, STATUS_HEIGHT),
        middle_baseline(Text::Caption, 0, STATUS_HEIGHT),
        middle_baseline(Text::Compact, 0, STATUS_HEIGHT),
    );
    let at = places(status, colors, canvas.language);
    canvas.text(Text::Compact, MARGIN, label, NAME);
    let end = put(canvas, Text::Fine, at.version, fine, VERSION_ROOM, &status.version);
    let mut left = end + GAP;
    for Tag { label, ink, fill } in at.tags.into_iter().flatten() {
        let rect = rect(left, PILL_TOP, pill_w(canvas.label(label)), PILL_HEIGHT);
        pill::draw(canvas, rect, canvas.label(label), Look::small(Text::Tiny.inked(ink), fill).ink_centred());
        left = rect.right() + GAP;
    }
    match (status.marks, at.marks) {
        (Some(pair), Some(x)) => marks::draw(canvas, x, pair),
        (Some(_), None) => {}
        (None, _) => {
            put_right(canvas, Text::Caption, at.date, small, at.date - at.left - COLUMN_GAP, &status.date);
        }
    }
    put_right(canvas, Text::Detail, CLOCK_RIGHT, small, CLOCK_ROOM, &status.clock);
    wifi(canvas, status.wifi);
    battery(canvas, status);
}

fn wifi(canvas: &mut Canvas, bars: u8) {
    let colors = canvas.palette;
    let right = BATTERY.x - GAP;
    for i in 0..WIFI_BARS {
        let h = WIFI_LOWEST + WIFI_RISE * i;
        let ink = if (i as u8) < bars { colors.text } else { colors.track };
        canvas.rect(right - WIFI_WIDTH + WIFI_PITCH * i, WIFI_BOTTOM - h, WIFI_BAR_WIDTH, h, ink);
    }
}

/// The level tints the cell; its number stays whole.
fn battery(canvas: &mut Canvas, status: &Status) {
    let colors = canvas.palette;
    let cell = BATTERY;
    let level = status.battery.map(|level| i32::from(level.min(100)));
    // Charging and low levels colour the frame too.
    let ink = match level {
        Some(_) if status.is_charging => colors.success,
        Some(level) if level <= BATTERY_EMPTY => colors.error,
        Some(level) if level <= BATTERY_LOW => colors.warning,
        _ => colors.text,
    };
    let rim = 2 * HAIRLINE;
    canvas.round_rect(cell.x, cell.y, cell.w, cell.h, BATTERY_RADIUS, ink);
    let inside = rect(cell.x + HAIRLINE, cell.y + HAIRLINE, cell.w - rim, cell.h - rim);
    canvas.round_rect(inside.x, inside.y, inside.w, inside.h, BATTERY_RADIUS - HAIRLINE, colors.bar);
    let (tip_w, tip_h) = BATTERY_TIP;
    canvas.rect(cell.right(), cell.y + (cell.h - tip_h) / 2, tip_w, tip_h, ink);
    let Some(level) = level else { return };
    let inset = BATTERY_INSET;
    let inner = rect(cell.x + inset, cell.y + inset, cell.w - 2 * inset, cell.h - 2 * inset);
    let fill = ((inner.w * level + 50) / 100).max(1);
    canvas.rect(inner.x, inner.y, fill, inner.h, mix(colors.bar, ink, colors.level_share));
    let number = level.to_string();
    let digit = Text::Tiny.face().glyph('8');
    let base = inner.y + (inner.h - DIGIT_INK) / 2 + i32::from(digit.top);
    let x = cell.x + (cell.w - Text::Tiny.width(&number) + 1) / 2;
    canvas.text(Text::Tiny.inked(colors.text), x, base, &number);
}

#[cfg(test)]
mod tests {
    use super::super::pill::ink_centre;
    use super::*;
    use crate::palette::DARK;

    fn bar(date: &str, clock: &str) -> Status {
        let (date, clock, version) = (date.into(), clock.into(), "0.25.25".into());
        Status {
            version,
            date,
            clock,
            battery: Some(100),
            is_charging: false,
            wifi: 3,
            is_debug: true,
            has_nand_access: true,
            web: WebAccess::Pin,
            marks: None,
        }
    }

    #[test]
    fn every_date_and_time_fits_beside_the_nand_pill() {
        let times = crate::every_date::times();
        for date in crate::every_date::all() {
            for (clock, web) in times.iter().flat_map(|clock| [(clock, WebAccess::Pin), (clock, WebAccess::Open)]) {
                let at = places(&Status { web, ..bar(&date, clock) }, &DARK, Language::DEFAULT);
                let room = at.date - at.left - COLUMN_GAP;
                assert!(Text::Caption.width(&date) <= room, "{date} {clock}: {} of {room}", Text::Caption.width(&date));
                assert!(Text::Caption.width(clock) <= CLOCK_ROOM, "{clock}");
            }
        }
    }

    #[test]
    fn the_tags_narrow_only_when_the_date_needs_it() {
        let labels =
            |status: &Status| places(status, &DARK, Language::DEFAULT).tags.map(|tag| tag.map(|tag| tag.label));
        let tags = |date: &str, clock: &str| labels(&bar(date, clock));
        assert_eq!(tags("2026-11-27", "15:07:34"), [None, Some(Label::NandPill), Some(Label::StatusDebug)]);
        assert_eq!(tags("Wednesday, September 30, 2026", "12:59:59 PM"), [None, Some(Label::NandPillShort), None]);
        let debug = Status { has_nand_access: false, ..bar("Wednesday, September 30, 2026", "12:59:59 PM") };
        assert_eq!(labels(&debug), [None, None, Some(Label::StatusDebug)]);
        let nand = Status { is_debug: false, ..bar("2026-11-27", "15:07:34") };
        assert_eq!(labels(&nand), [None, Some(Label::NandPill), None]);
        // No PIN stays, whatever narrows.
        let open = Status { web: WebAccess::Open, ..bar("Wednesday, September 30, 2026", "12:59:59 PM") };
        assert_eq!(labels(&open), [Some(Label::StatusNoPin), Some(Label::NandPillShort), None]);
    }

    #[test]
    fn a_pill_holds_its_text_in_the_middle() {
        for label in [Label::StatusNoPin, Label::NandPill, Label::NandPillShort, Label::StatusDebug] {
            let text = Language::DEFAULT.text(label);
            let (rect, extent) =
                (rect(0, PILL_TOP, pill_w(text), PILL_HEIGHT), Text::Tiny.face().extent(text).unwrap());
            let (x, base) = ink_centre(Text::Tiny.face(), rect, text).unwrap();
            let (left, right) = (x + extent.left - rect.x, rect.right() - x - extent.right);
            let (top, bottom) = (base + extent.top - rect.y, rect.y + rect.h - base - extent.bottom);
            assert!(left == right && (top - bottom).abs() <= 1, "{text}: {left} {right} {top} {bottom}");
        }
        let base = |label| {
            let text = Language::DEFAULT.text(label);
            ink_centre(Text::Tiny.face(), rect(0, PILL_TOP, pill_w(text), PILL_HEIGHT), text).map(|at| at.1)
        };
        assert_eq!([Label::StatusNoPin, Label::NandPill, Label::StatusDebug].map(base), [Some(12); 3]);
    }

    #[test]
    fn nand_access_and_no_pin_fill_their_pills_and_debug_does_not() {
        let at = places(&bar("2026-11-27", "15:07"), &DARK, Language::DEFAULT);
        let fills = at.tags.map(|tag| tag.map(|tag| (tag.fill, tag.ink)));
        assert_eq!(fills, [None, Some((DARK.nand, DARK.on_nand)), Some((DARK.tag, DARK.warning))]);
        let open = places(&Status { web: WebAccess::Open, ..bar("2026-11-27", "15:07") }, &DARK, Language::DEFAULT);
        assert_eq!(open.tags[0].map(|tag| (tag.fill, tag.ink)), Some((DARK.warning, DARK.on_warning)));
        let mut canvas = Canvas::new(TOP.0, STATUS_HEIGHT);
        canvas.set_palette(&DARK);
        draw(&mut canvas, &bar("2026-11-27", "15:07"));
        let mut dot = Canvas::new(1, 1);
        dot.clear(DARK.nand);
        // Just inside the first pill, past the version.
        let first = at.version + Text::Fine.width("0.25.25") + GAP;
        assert_eq!(canvas.pixel(first + 2, PILL_TOP + PILL_HEIGHT / 2), dot.pixel(0, 0));
    }

    #[test]
    fn the_level_tints_the_cell_under_a_whole_number() {
        let packed = |ink: u32| {
            let mut dot = Canvas::new(1, 1);
            dot.clear(ink);
            dot.pixel(0, 0)
        };
        let mut canvas = Canvas::new(TOP.0, STATUS_HEIGHT);
        draw(&mut canvas, &Status { battery: Some(50), ..bar("2026-11-27", "15:07") });
        let (left, right) = (BATTERY.x + BATTERY_INSET, BATTERY.right() - BATTERY_INSET - 1);
        let tint = mix(DARK.bar, DARK.text, DARK.level_share);
        assert_eq!((canvas.pixel(left, 4), canvas.pixel(right, 4)), (packed(tint), packed(DARK.bar)));
        // The digits keep one ink on both halves.
        let middle = BATTERY.x + BATTERY.w / 2;
        let inked = |from: i32, to: i32| {
            (from..to).any(|x| (0..STATUS_HEIGHT).any(|y| canvas.pixel(x, y) == packed(DARK.text)))
        };
        assert!(inked(left + 1, middle) && inked(middle, right));
    }

    #[test]
    fn the_level_fits_inside_the_battery() {
        let inner = BATTERY.w - 2 * BATTERY_INSET;
        assert!(
            Text::Tiny.width("100") <= inner
                && i32::from(Text::Tiny.face().glyph('8').h) == DIGIT_INK + 1
                && DIGIT_INK < BATTERY.h - 2 * BATTERY_INSET
        );
        assert_eq!(BATTERY.right() + BATTERY_TIP.0, TOP.0 - MARGIN);
    }
}
