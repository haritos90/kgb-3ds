//! Home on the top screen: server, PINs, facts, log.

use super::card::panel;
use super::measure::{
    CARD_PADDING, COLUMN_GAP, DOT_RADIUS, GROUP_GAP, HAIRLINE, MARGIN, TEXT_GAP, TIGHT_GAP, TOP_CARD,
};
use super::parts::{Rect, rect};
use super::pin_clock;
use super::redraw::Part;
use super::top::log_line;
use super::writing::{put, put_right, text_within};
use super::{HOME_LOG_ROWS, LOG_WINDOW};
use crate::canvas::Canvas;
use crate::lang::Label;
use crate::model::{Home, Pair, PinClock, Serve};
use crate::text::Text;

/// Home: one card for the server, then the log.
const HOME_CARD: Rect = rect(MARGIN, TOP_CARD.y, TOP_CARD.w, 65);
/// Home's server card when NAND access shows its PIN row.
const HOME_NAND_CARD: Rect = rect(MARGIN, TOP_CARD.y, TOP_CARD.w, 91);
const HOME_LEFT: i32 = HOME_CARD.x + CARD_PADDING;
pub(super) const HOME_RIGHT: i32 = HOME_CARD.right() - CARD_PADDING;
/// The state line: its dot, its text, its baseline.
const SERVER_DOT: (i32, i32) = (23, 36);
const STATE_LEFT: i32 = 33;
const STATE_BASELINE: i32 = 40;
/// The first fact ends the state line, inside this area.
const FIRST_FACT: Rect = rect(HOME_RIGHT - 116, 29, 116, 15);
/// The address and the PIN share a baseline.
pub(super) const ADDRESS_BASELINE: i32 = 65;
const PIN_ROOM: i32 = 96;
/// The other facts, spread along the card's third line.
const FACTS_LINE: Rect = rect(HOME_CARD.x, 72, HOME_CARD.w, 17);
const FACTS_BASELINE: i32 = 83;
const FACTS_SHOWN: usize = 4;
/// NAND PIN row inside `HOME_NAND_CARD`, under a divider.
const NAND_DIVIDER_Y: i32 = 90;
const NAND_DOT: (i32, i32) = (23, 105);
pub(super) const NAND_PIN_BASELINE: i32 = 109;
const HOME_LOG_CARD: Rect = rect(MARGIN, 95, TOP_CARD.w, 122);
const HOME_LOG_BASELINE: i32 = 107;
const HOME_NAND_LOG_CARD: Rect = rect(MARGIN, 121, TOP_CARD.w, 96);
const HOME_NAND_LOG_BASELINE: i32 = 133;
const HOME_NAND_LOG_ROWS: usize = HOME_LOG_ROWS - 2;

/// Splits a six digit PIN in two for reading.
pub(super) fn spaced(pin: &str) -> String {
    if pin.len() == 6 && pin.is_ascii() { format!("{} {}", &pin[..3], &pin[3..]) } else { pin.to_string() }
}

/// Home's parts; each draws alone when only it changed.
const fn part_list(card: Rect, log: Rect) -> [Part<Home>; 4] {
    [
        Part { area: card, is_same: is_same_server, draw: home_card },
        Part { area: FIRST_FACT, is_same: is_same_first_fact, draw: home_card },
        Part { area: FACTS_LINE, is_same: is_same_rest_facts, draw: home_card },
        Part { area: log, is_same: is_same_log, draw: log_card },
    ]
}

const HOME_PARTS: [Part<Home>; 4] = part_list(HOME_CARD, HOME_LOG_CARD);
const HOME_NAND_PARTS: [Part<Home>; 4] = part_list(HOME_NAND_CARD, HOME_NAND_LOG_CARD);

pub(super) fn parts(h: &Home) -> &'static [Part<Home>] {
    if h.nand_pin.is_some() { &HOME_NAND_PARTS } else { &HOME_PARTS }
}

/// Home's log card, first baseline and row count.
pub(super) fn log_geometry(h: &Home) -> (Rect, i32, usize) {
    if h.nand_pin.is_some() {
        (HOME_NAND_LOG_CARD, HOME_NAND_LOG_BASELINE, HOME_NAND_LOG_ROWS)
    } else {
        (HOME_LOG_CARD, HOME_LOG_BASELINE, HOME_LOG_ROWS)
    }
}

pub(super) fn draw(canvas: &mut Canvas, h: &Home) {
    home_card(canvas, h);
    log_card(canvas, h);
}

/// A fact's width: its label, a gap, its value.
fn fact_width(value: Text, fact: &Pair) -> i32 {
    Text::Caption.width(&fact.label) + TIGHT_GAP + value.width(&fact.value)
}

/// Where the state line's text ends, before the first fact.
fn state_end(h: &Home) -> i32 {
    let fact = h.facts.first().map_or(0, |fact| fact_width(Text::Compact, fact));
    HOME_RIGHT - fact.min(FIRST_FACT.w) - GROUP_GAP
}

fn is_same_first_fact(before: &Home, after: &Home) -> bool {
    before.facts.first() == after.facts.first()
}

fn is_same_rest_facts(before: &Home, after: &Home) -> bool {
    before.facts.get(1..) == after.facts.get(1..)
}

fn is_same_log(before: &Home, after: &Home) -> bool {
    before.log == after.log
}

fn is_same_server(before: &Home, after: &Home) -> bool {
    (before.serve, &before.note, &before.address, &before.second)
        == (after.serve, &after.note, &after.address, &after.second)
        && (&before.pin, before.clock, &before.nand_pin, before.nand_clock)
            == (&after.pin, after.clock, &after.nand_pin, after.nand_clock)
        && state_end(before) == state_end(after)
}

/// The state and its facts; the address and the PINs.
fn home_card(canvas: &mut Canvas, h: &Home) {
    let colors = canvas.palette;
    panel(canvas, if h.nand_pin.is_some() { HOME_NAND_CARD } else { HOME_CARD });
    let (dot, state) = match h.serve {
        Serve::On => (colors.success, canvas.label(Label::ServerServing)),
        Serve::Off => (colors.error, h.note.as_str()),
        Serve::Waiting => (colors.warning, h.note.as_str()),
    };
    canvas.circle(SERVER_DOT.0, SERVER_DOT.1, DOT_RADIUS, dot);
    // Waiting reads in the dot's warning colour.
    let ink = if h.serve == Serve::Waiting { colors.warning } else { Text::Caption.ink(colors) };
    // The other address follows the state.
    let end = state_end(h);
    let x = put(canvas, Text::Caption.inked(ink), STATE_LEFT, STATE_BASELINE, end - STATE_LEFT, state) + GROUP_GAP;
    put(canvas, Text::Detail, x, STATE_BASELINE, (end - x).max(0), &h.second);
    let (pin, ink) = match &h.pin {
        Some(pin) => (spaced(pin), colors.text),
        None => (canvas.label(Label::StatusPinOff).to_string(), colors.muted_text),
    };
    let clock = h.clock.filter(|_| h.pin.is_some());
    let x = turning(canvas, (&pin, ink), clock, ADDRESS_BASELINE);
    let x = canvas.text_right(Text::Caption, x - TEXT_GAP, ADDRESS_BASELINE, canvas.label(Label::StatusPin));
    // A wide address takes the PIN's face.
    let room = x - GROUP_GAP - HOME_LEFT;
    let ink = if h.serve == Serve::On { colors.accent } else { colors.muted_text };
    let face = text_within(&h.address, room, Text::Display, Text::Title);
    put(canvas, face.inked(ink), HOME_LEFT, ADDRESS_BASELINE, room, &h.address);
    facts(canvas, &h.facts);
    if let Some(nand_pin) = &h.nand_pin {
        nand_pin_row(canvas, nand_pin, h.nand_clock);
    }
}

/// A PIN and its time left; returns where it starts.
fn turning(canvas: &mut Canvas, (pin, ink): (&str, u32), clock: Option<PinClock>, baseline: i32) -> i32 {
    let right = pin_clock::digits_right(clock, HOME_RIGHT);
    if let Some(clock) = clock {
        pin_clock::draw(canvas, clock, right, baseline);
    }
    put_right(canvas, Text::Title.inked(ink), right, baseline, PIN_ROOM, pin)
}

/// NAND access status and NAND PIN under a hairline divider.
fn nand_pin_row(canvas: &mut Canvas, nand_pin: &str, clock: Option<PinClock>) {
    let colors = canvas.palette;
    canvas.rect(HOME_LEFT, NAND_DIVIDER_Y, HOME_RIGHT - HOME_LEFT, HAIRLINE, colors.divider);
    let x = turning(canvas, (&spaced(nand_pin), colors.text), clock, NAND_PIN_BASELINE);
    let label = canvas.label(Label::StatusNandPin);
    let x = canvas.text_right(Text::Caption, x - TEXT_GAP, NAND_PIN_BASELINE, label);
    canvas.circle(NAND_DOT.0, NAND_DOT.1, DOT_RADIUS, colors.nand);
    let status = canvas.label(Label::NandEnabled);
    let room = (x - GROUP_GAP - STATE_LEFT).max(0);
    put(canvas, Text::Caption.inked(colors.nand), STATE_LEFT, NAND_PIN_BASELINE, room, status);
}

/// A fact ends the state line; the others follow below.
fn facts(canvas: &mut Canvas, facts: &[Pair]) {
    let colors = canvas.palette;
    let Some((Pair { label, value }, rest)) = facts.split_first() else { return };
    let x = put_right(canvas, Text::Compact, HOME_RIGHT, STATE_BASELINE, FIRST_FACT.w, value) - TIGHT_GAP;
    put_right(canvas, Text::Caption, x, STATE_BASELINE, (x - FIRST_FACT.x).max(0), label);
    let rest = &rest[..rest.len().min(FACTS_SHOWN)];
    let (room, gaps) = (HOME_RIGHT - HOME_LEFT, rest.len().saturating_sub(1) as i32);
    let total = |value: Text| rest.iter().map(|fact| fact_width(value, fact)).sum::<i32>();
    // Wide values take the smaller face.
    let value = if total(Text::Compact) + gaps * COLUMN_GAP <= room { Text::Compact } else { Text::Fine };
    let spare = (room - total(value)).max(gaps * TIGHT_GAP);
    let mut used = 0;
    for (i, fact) in rest.iter().enumerate() {
        let x = HOME_LEFT + used + spare * i as i32 / gaps.max(1);
        let end = put(canvas, Text::Caption, x, FACTS_BASELINE, (HOME_RIGHT - x).max(0), &fact.label) + TIGHT_GAP;
        put(canvas, value.inked(colors.text), end, FACTS_BASELINE, (HOME_RIGHT - end).max(0), &fact.value);
        used += fact_width(value, fact);
    }
}

fn log_card(canvas: &mut Canvas, h: &Home) {
    let (log, baseline, rows) = log_geometry(h);
    panel(canvas, log);
    for (i, line) in h.log[h.log.len().saturating_sub(rows)..].iter().enumerate() {
        log_line(canvas, baseline + i as i32 * LOG_WINDOW.pitch, log.right() - COLUMN_GAP, line);
    }
}
