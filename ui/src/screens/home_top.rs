//! The server on the top screen: card, tiles and values.

use super::card::{GAUGE_WIDTH, panel};
use super::devices;
use super::header::wrapped;
use super::measure::{CARD_RADIUS, COLUMN_GAP, DOT_RADIUS, HAIRLINE, MARGIN, TEXT_GAP, TOP_CARD};
use super::parts::{Rect, rect};
use super::pin_clock;
use super::redraw::Part;
use super::speed;
use super::writing::{below, middle_baseline, put, put_right, squeeze};
use crate::canvas::Canvas;
use crate::lang::Label;
use crate::model::{Home, Pair, Plaque, Serve};
use crate::text::Text;

/// The server's card; a PIN less changes nothing of it.
const CARD: Rect = rect(MARGIN, TOP_CARD.y, TOP_CARD.w, 80);
const LEFT: i32 = CARD.x + COLUMN_GAP;
const RIGHT: i32 = CARD.right() - COLUMN_GAP;
/// The state, then the address, left of the upright rule.
const STATE: Rect = rect(LEFT, 29, 204, 14);
const ADDRESS: Rect = rect(LEFT, 44, 204, 27);
/// Rows of a cause too long for the state's line.
const CAUSE_ROWS: usize = 3;
const UPRIGHT: Rect = rect(226, 31, HAIRLINE, 37);
/// The faces an address may take, widest first.
const ADDRESS_FACES: [Text; 3] = [Text::Display, Text::Title, Text::Value];
const SCHEME: &str = "http://";
/// The NAND PIN above the PIN, a row each.
const PINS_TOP: i32 = 28;
const PIN_HEIGHT: i32 = 20;
const PINS_LEFT: i32 = UPRIGHT.right() + COLUMN_GAP;
/// The level rule, and the facts below it.
const LEVEL_Y: i32 = 72;
const FACT_LABEL_TOP: i32 = 75;
const FACT_VALUE_TOP: i32 = 88;
const FACTS: usize = 5;
/// Space kept between a fact and the next.
const FACT_GAP: i32 = 4;

/// Two tiles side by side, then the row of values.
const DEVICES: Rect = rect(MARGIN, 110, GAUGE_WIDTH, 68);
const SPEED: Rect = rect(TOP_CARD.right() - GAUGE_WIDTH, DEVICES.y, GAUGE_WIDTH, DEVICES.h);
const VALUES: Rect = rect(MARGIN, 184, TOP_CARD.w, 30);
const VALUE_GAP: i32 = 6;
const VALUE_LABEL_TOP: i32 = 3;
const VALUE_TOP: i32 = 15;

/// Where the digits of either PIN end.
pub(super) const DIGITS_RIGHT: i32 = pin_clock::digits_right(RIGHT);

/// The baseline of the NAND PIN's row, or the PIN's.
pub(super) fn pin_baseline(is_nand: bool) -> i32 {
    middle_baseline(Text::Title, if is_nand { PINS_TOP } else { PINS_TOP + PIN_HEIGHT }, PIN_HEIGHT)
}

/// Splits a six digit PIN in two for reading.
pub(super) fn spaced(pin: &str) -> String {
    if pin.len() == 6 && pin.is_ascii() { format!("{} {}", &pin[..3], &pin[3..]) } else { pin.to_string() }
}

/// What draws alone when only it changed.
pub(super) const PARTS: [Part<Home>; 6] = [
    Part {
        area: rect(CARD.x, CARD.y, UPRIGHT.x - CARD.x, LEVEL_Y - CARD.y),
        is_same: |before, after| {
            (before.serve, &before.note, &before.address, &before.second)
                == (after.serve, &after.note, &after.address, &after.second)
        },
        draw: |canvas, home| on_card(canvas, home, address),
    },
    Part {
        area: rect(UPRIGHT.right(), CARD.y, CARD.right() - UPRIGHT.right(), LEVEL_Y - CARD.y),
        is_same: |before, after| {
            (&before.pin, before.clock, &before.nand_pin, before.nand_clock)
                == (&after.pin, after.clock, &after.nand_pin, after.nand_clock)
        },
        draw: |canvas, home| on_card(canvas, home, pins),
    },
    Part {
        area: rect(CARD.x, LEVEL_Y + HAIRLINE, CARD.w, CARD.bottom() - LEVEL_Y - HAIRLINE),
        is_same: |before, after| before.facts == after.facts,
        draw: |canvas, home| on_card(canvas, home, facts),
    },
    Part {
        area: DEVICES,
        is_same: |before, after| before.devices == after.devices,
        draw: |canvas, home| devices::draw(canvas, DEVICES, &home.devices),
    },
    Part {
        area: SPEED,
        is_same: |before, after| before.speed == after.speed,
        draw: |canvas, home| speed::draw(canvas, SPEED, &home.speed),
    },
    Part { area: VALUES, is_same: |before, after| before.values == after.values, draw: values },
];

pub(super) fn draw(canvas: &mut Canvas, home: &Home) {
    on_card(canvas, home, |canvas, home| {
        address(canvas, home);
        pins(canvas, home);
        facts(canvas, home);
        let divider = canvas.palette.divider;
        canvas.rect(UPRIGHT.x, UPRIGHT.y, UPRIGHT.w, UPRIGHT.h, divider);
        canvas.rect(LEFT, LEVEL_Y, RIGHT - LEFT, HAIRLINE, divider);
    });
    devices::draw(canvas, DEVICES, &home.devices);
    speed::draw(canvas, SPEED, &home.speed);
    values(canvas, home);
}

fn on_card(canvas: &mut Canvas, home: &Home, draw: impl FnOnce(&mut Canvas, &Home)) {
    panel(canvas, CARD);
    draw(canvas, home);
}

/// The state over the large address, or a long cause.
fn address(canvas: &mut Canvas, home: &Home) {
    let colors = canvas.palette;
    let (dot, state) = match home.serve {
        Serve::On => (colors.success, canvas.label(Label::ServerServing)),
        Serve::Off => (colors.error, home.note.as_str()),
        Serve::Waiting => (colors.warning, home.note.as_str()),
    };
    canvas.circle(STATE.x + DOT_RADIUS, STATE.y + STATE.h / 2, DOT_RADIUS, dot);
    // Waiting reads in the dot's warning colour.
    let ink = if home.serve == Serve::Waiting { colors.warning } else { Text::Caption.ink(colors) };
    let (x, base) = (STATE.x + 2 * DOT_RADIUS + TEXT_GAP, middle_baseline(Text::Caption, STATE.y, STATE.h));
    let rows = wrapped(Text::Caption, state, STATE.right() - x, CAUSE_ROWS);
    if rows.len() > 1 {
        for (row, base) in rows.iter().zip((base..).step_by(STATE.h as usize)) {
            put(canvas, Text::Caption.inked(ink), x, base, STATE.right() - x, row);
        }
        return;
    }
    let x = put(canvas, Text::Caption.inked(ink), x, base, STATE.right() - x, state) + TEXT_GAP;
    let room = (STATE.right() - x).max(0);
    // Without room for all of it, only the host shows.
    let is_whole = Text::Detail.width(&home.second) <= room;
    let second = if is_whole { &home.second } else { home.second.trim_start_matches(SCHEME) };
    put(canvas, Text::Detail, x, base, room, second);
    let fits = |face: &Text| face.width(&home.address) <= ADDRESS.w;
    let face = ADDRESS_FACES.into_iter().find(fits).unwrap_or(Text::Compact);
    let ink = if home.serve == Serve::On { colors.accent } else { colors.muted_text };
    let base = middle_baseline(face, ADDRESS.y, ADDRESS.h);
    put(canvas, face.inked(ink), ADDRESS.x, base, ADDRESS.w, &home.address);
}

/// The NAND PIN's row stays empty while access is off.
fn pins(canvas: &mut Canvas, home: &Home) {
    let colors = canvas.palette;
    if let Some(nand_pin) = &home.nand_pin {
        let base = pin_baseline(true);
        if let Some(clock) = home.nand_clock {
            pin_clock::draw(canvas, clock, (DIGITS_RIGHT, base), colors.nand);
        }
        pin(canvas, base, (Label::StatusNandPin, colors.nand), (&spaced(nand_pin), colors.text));
    }
    let (base, label) = (pin_baseline(false), (Label::StatusPin, colors.muted_text));
    let Some(digits) = &home.pin else {
        let off = canvas.label(Label::StatusPinOff);
        return pin(canvas, base, label, (off, colors.muted_text));
    };
    if let Some(clock) = home.clock {
        pin_clock::draw(canvas, clock, (DIGITS_RIGHT, base), colors.accent);
    }
    pin(canvas, base, label, (&spaced(digits), colors.text));
}

/// A PIN's digits, and its label to their left.
fn pin(canvas: &mut Canvas, base: i32, (label, label_ink): (Label, u32), (digits, ink): (&str, u32)) {
    let digits_left =
        put_right(canvas, Text::Title.inked(ink), DIGITS_RIGHT, base, DIGITS_RIGHT - PINS_LEFT, digits) - TEXT_GAP;
    let label = canvas.label(label);
    put_right(canvas, Text::Caption.inked(label_ink), digits_left, base, digits_left - PINS_LEFT, label);
}

/// Cells of one width: a label over its value.
fn facts(canvas: &mut Canvas, home: &Home) {
    for (i, fact) in home.facts.iter().take(FACTS).enumerate() {
        let left = |i: usize| LEFT + (RIGHT - LEFT) * i as i32 / FACTS as i32;
        labelled(canvas, (left(i), left(i + 1) - left(i) - FACT_GAP), (FACT_LABEL_TOP, FACT_VALUE_TOP), fact);
    }
}

/// `fact`'s label and value at `x`, each at its top.
fn labelled(canvas: &mut Canvas, (x, w): (i32, i32), (label_top, value_top): (i32, i32), fact: &Pair) {
    let muted = Text::Read10.inked(canvas.palette.muted_text);
    put(canvas, muted, x, below(Text::Read10, label_top), w, &fact.label);
    put(canvas, Text::Compact, x, below(Text::Compact, value_top), w, &fact.value);
}

/// How wide `plaque` is with both of its lines whole.
fn natural(plaque: &Plaque) -> i32 {
    let label = if plaque.is_warning { Text::Fine } else { Text::Read10 }.width(&plaque.fact.label);
    label.max(Text::Compact.width(&plaque.fact.value)) + 2 * COLUMN_GAP
}

/// Plaques side by side; a last warning fills the row.
fn values(canvas: &mut Canvas, home: &Home) {
    let colors = canvas.palette;
    let room = VALUES.w - VALUE_GAP * home.values.len().saturating_sub(1) as i32;
    let mut widths: Vec<i32> = home.values.iter().map(natural).collect();
    // What stands before a warning gives way first.
    let first = home.values.iter().position(|plaque| plaque.is_warning).unwrap_or(widths.len());
    let (quiet, rest) = widths.split_at_mut(first);
    squeeze(quiet, (room - rest.iter().sum::<i32>()).max(0));
    squeeze(&mut widths, room);
    let spare = room - widths.iter().sum::<i32>();
    let mut x = VALUES.x;
    for (i, (plaque, w)) in home.values.iter().zip(widths).enumerate() {
        let is_wide = plaque.is_warning && i + 1 == home.values.len();
        let w = if is_wide { w + spare } else { w };
        let (area, text) = (rect(x, VALUES.y, w, VALUES.h), (x + COLUMN_GAP, w - 2 * COLUMN_GAP));
        let tops = (VALUES.y + VALUE_LABEL_TOP, VALUES.y + VALUE_TOP);
        if plaque.is_warning {
            canvas.round_rect(area.x, area.y, area.w, area.h, CARD_RADIUS, colors.warning_band);
            let label = Text::Fine.inked(colors.warning);
            put(canvas, label, text.0, below(Text::Fine, tops.0), text.1, &plaque.fact.label);
            put(canvas, Text::Compact, text.0, below(Text::Compact, tops.1), text.1, &plaque.fact.value);
        } else {
            panel(canvas, area);
            labelled(canvas, text, tops, &plaque.fact);
        }
        x += w + VALUE_GAP;
    }
}
