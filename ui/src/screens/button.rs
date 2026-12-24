//! Buttons: one record, one painter, one height per place.

use std::borrow::Cow;
use std::slice;

use super::ink::{self, Shape};
use super::keycap::{self, Cap};
use super::measure::{BUTTON_RADIUS, HAIRLINE, MARK_SIDE, SMALL_RADIUS, TEXT_GAP};
use super::parts::{Rect, raised, rect, shadowed};
use super::writing::{below, clip, middle_baseline, put_mid, put_right, text_within};
use crate::canvas::{Canvas, mix};
use crate::font::Cut;
use crate::model::{Key, Touch};
use crate::palette::Palette;
use crate::text::Text;

/// A control: label over its key, on the pages.
pub(super) const CONTROL_WIDTH: i32 = 58;
pub(super) const CONTROL_HEIGHT: i32 = 32;
/// Controls in the two rows of the first tab.
pub(super) const LOW_CONTROL_HEIGHT: i32 = 28;
/// Wide buttons: under lists, in prompts, on the pad.
pub(super) const ACTION_HEIGHT: i32 = 34;
/// Wide buttons in a sheet of choices, and of clocks.
pub(super) const CHOICE_HEIGHT: i32 = 32;
pub(super) const EDITOR_HEIGHT: i32 = 30;
/// Wide buttons stacked one per row, and between them.
pub(super) const STACKED_HEIGHT: i32 = 28;
pub(super) const STACK_GAP: i32 = 4;
/// A button in a header: back, or a page's own.
pub(super) const HEADER_BUTTON_HEIGHT: i32 = 22;
/// Room a wide label leaves for key gap and edges.
pub(super) const SPARE: i32 = 14;
/// The back button's key, from its left edge.
const BACK_PADDING: i32 = 6;
/// A listed button's key and note, from its ends.
const LISTED_PADDING: i32 = 10;
/// A control's label and key box; lower controls raise both.
const CONTROL_LABEL_TOP: i32 = 3;
const CONTROL_KEY_TOP: i32 = 16;
const CONTROL_KEY_HEIGHT: i32 = 11;
const CONTROL_KEY_PADDING: i32 = 6;
/// A value in the key's place stands a little higher.
const CONTROL_VALUE_TOP: i32 = 15;

/// A button's colours, by role.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tint {
    Plain,
    Quiet,
    /// A sheet's main choice.
    Primary,
    /// Deletes or removes.
    Danger,
    /// Held down until its work ends or its key lifts.
    Held,
}

/// What a button shows, and in which tint.
#[derive(Clone, Copy)]
pub(super) enum Look<'a> {
    /// Label over its key: the pages' controls.
    Control(Tint),
    /// Key badge beside the label.
    Wide(Tint),
    /// One chord pill beside the label.
    Chord(Tint, &'a [Key]),
    /// Flat; key and label at left, a note at right.
    Listed(Tint, &'a str),
    /// A small quiet face with a mark in the middle.
    Step(&'static [Shape]),
    /// B and the back arrow.
    Back,
}

/// The key a button answers, its label, look and place.
#[derive(Clone)]
pub(super) struct Button<'a> {
    pub key: Key,
    pub label: Cow<'a, str>,
    pub look: Look<'a>,
    /// A disabled button fades and answers nothing.
    pub is_enabled: bool,
    pub area: Rect,
}

/// A face's colours: fill and text, faded; its keys' caps.
struct Skin {
    fill: u32,
    ink: u32,
    /// Unfaded: a face key's own colours come first.
    cap: Cap,
    is_enabled: bool,
}

impl Skin {
    /// The cap of `key`, faded with the face.
    fn cap(&self, colors: &Palette, key: Key) -> Cap {
        self.cap.for_key(colors, key).map(fader(colors, self.is_enabled))
    }

    /// A chord pill's cap, faded with the face.
    fn chord_cap(&self, colors: &Palette, keys: &[Key]) -> Cap {
        self.cap.for_chord(colors, keys).map(fader(colors, self.is_enabled))
    }
}

impl Tint {
    /// Whether its fill is a colour, not a button grey.
    fn is_solid(self) -> bool {
        matches!(self, Tint::Primary | Tint::Danger | Tint::Held)
    }

    pub(super) fn fill_ink(self, colors: &Palette) -> (u32, u32) {
        match self {
            Tint::Plain => (colors.button, colors.button_text),
            Tint::Quiet => (colors.quiet_button, colors.button_text),
            Tint::Primary => (colors.primary, colors.on_primary),
            Tint::Danger => (colors.danger, colors.on_danger),
            Tint::Held => (colors.warning, colors.on_warning),
        }
    }

    fn skin(self, colors: &Palette, is_enabled: bool) -> Skin {
        let (fill, ink) = self.fill_ink(colors);
        let fade = fader(colors, is_enabled);
        Skin { fill: fade(fill), ink: fade(ink), cap: Cap::on_face(colors, fill, ink), is_enabled }
    }
}

/// Greys a disabled button's colours toward the screen.
pub(super) fn fader(colors: &Palette, is_enabled: bool) -> impl Fn(u32) -> u32 + '_ {
    move |color: u32| if is_enabled { color } else { mix(colors.surface, color, colors.disabled_control_share) }
}

impl<'a> Button<'a> {
    /// An enabled button.
    pub(super) fn new(key: Key, label: impl Into<Cow<'a, str>>, look: Look<'a>, area: Rect) -> Button<'a> {
        Button { key, label: label.into(), look, is_enabled: true, area }
    }

    /// The B button that goes back, drawn in `area`.
    pub(super) fn back(area: Rect) -> Button<'a> {
        Button::new(Key::B, "", Look::Back, area)
    }

    /// This button enabled or not.
    pub(super) fn enabled(self, is_enabled: bool) -> Button<'a> {
        Button { is_enabled, ..self }
    }

    /// The keys it answers.
    fn keys(&self) -> &[Key] {
        match self.look {
            Look::Chord(_, keys) => keys,
            _ => slice::from_ref(&self.key),
        }
    }
}

/// The width of a wide button's badge, gap and label.
pub(super) fn width(key: Key, label: &str) -> i32 {
    keycap::width(key) + keycap::GAP + Text::Value.width(label)
}

/// The width a wide button's label needs whole.
pub(super) fn natural(key: Key, label: &str) -> i32 {
    width(key, label) + SPARE
}

pub(super) fn draw(canvas: &mut Canvas, button: &Button) {
    let rect = button.area;
    // A held key's buttons take the held face.
    let is_lit = button.is_enabled && canvas.lights(button.keys(), rect.x, rect.y, rect.w, rect.h);
    let lit = |tint: Tint| if is_lit { Tint::Held } else { tint };
    match button.look {
        Look::Control(tint) => control(canvas, button, lit(tint)),
        Look::Wide(tint) => {
            wide(canvas, rect, (&[button.key], &button.label), &lit(tint).skin(canvas.palette, button.is_enabled));
        }
        Look::Chord(tint, keys) => {
            wide(canvas, rect, (keys, &button.label), &lit(tint).skin(canvas.palette, button.is_enabled));
        }
        Look::Listed(tint, note) => listed(canvas, button, lit(tint), note),
        Look::Step(shape) => step(canvas, rect, shape, is_lit),
        Look::Back => back(canvas, rect, &lit(Tint::Plain).skin(canvas.palette, true)),
    }
}

/// A small quiet face with `shape` in the middle.
pub(super) fn step(canvas: &mut Canvas, rect: Rect, shape: &'static [Shape], is_lit: bool) {
    let tint = if is_lit { Tint::Held } else { Tint::Quiet };
    let ((fill, ink), face) = (tint.fill_ink(canvas.palette), rect.face());
    raised(canvas, rect, SMALL_RADIUS, fill);
    let (x, y) = (face.x + (face.w - MARK_SIDE) / 2, face.y + (face.h - MARK_SIDE) / 2);
    shadowed(canvas, (fill, ink), |canvas, ink, drop| {
        ink::icon(canvas, shape, x, y + drop, MARK_SIDE, ink);
    });
}

pub(super) fn draw_all(canvas: &mut Canvas, buttons: &[Button]) {
    buttons.iter().for_each(|button| draw(canvas, button));
}

/// The key of the enabled button under a tap.
pub(super) fn hit(buttons: &[Button], x: i32, y: i32) -> Option<Touch> {
    buttons.iter().find(|button| button.is_enabled && button.area.has(x, y)).map(|button| Touch::Key(button.key))
}

/// Width of a single key cap or chord pill.
fn badge_width(keys: &[Key]) -> i32 {
    if keys.len() > 1 { keycap::chord_width(keys) } else { keys.first().map_or(0, |key| keycap::width(*key)) }
}

/// Badges and label centred on the face.
fn wide(canvas: &mut Canvas, rect: Rect, (keys, label): (&[Key], &str), skin: &Skin) {
    raised(canvas, rect, BUTTON_RADIUS, skin.fill);
    badges(canvas, rect.face(), (keys, label), skin);
}

/// The badges and label of a face already drawn.
fn badges(canvas: &mut Canvas, rect: Rect, (keys, label): (&[Key], &str), skin: &Skin) {
    let (colors, caps) = (canvas.palette, badge_width(keys));
    let label = clip(Text::Value, label, rect.w - caps - SPARE, Cut::End);
    let mut x = rect.x + (rect.w - (caps + keycap::GAP + Text::Value.width(&label))) / 2;
    let y = rect.y + (rect.h - keycap::HEIGHT) / 2;
    if keys.len() > 1 {
        x = keycap::raised_chord(canvas, x, y, keys, skin.chord_cap(colors, keys));
    } else if let Some(&key) = keys.first() {
        x = keycap::raised(canvas, x, y, key, skin.cap(colors, key));
    }
    let (x, baseline) = (x + keycap::GAP, middle_baseline(Text::Value, rect.y, rect.h));
    shadowed(canvas, (skin.fill, skin.ink), |canvas, ink, drop| {
        canvas.text(Text::Value.inked(ink), x, baseline + drop, &label);
    });
}

/// Key and label at left; the note takes the rest.
fn listed(canvas: &mut Canvas, button: &Button, tint: Tint, note: &str) {
    let (colors, rect) = (canvas.palette, button.area);
    let skin = tint.skin(colors, button.is_enabled);
    canvas.round_rect(rect.x, rect.y, rect.w, rect.h, BUTTON_RADIUS, skin.fill);
    let x = keycap::draw(
        canvas,
        rect.x + LISTED_PADDING,
        rect.y + (rect.h - keycap::HEIGHT) / 2,
        button.key,
        skin.cap(colors, button.key),
    );
    let (x, right) = (x + keycap::GAP, rect.right() - LISTED_PADDING);
    let label = clip(Text::Value, &button.label, right - x, Cut::End);
    let end = canvas.text(Text::Value.inked(skin.ink), x, middle_baseline(Text::Value, rect.y, rect.h), &label);
    let note_ink = if tint.is_solid() { skin.ink } else { colors.button_muted };
    put_right(
        canvas,
        Text::Detail.inked(note_ink),
        right,
        middle_baseline(Text::Caption, rect.y, rect.h),
        right - end - TEXT_GAP,
        note,
    );
}

/// The B button that goes back.
fn back(canvas: &mut Canvas, area: Rect, skin: &Skin) {
    raised(canvas, area, BUTTON_RADIUS, skin.fill);
    let rect = area.face();
    let x = keycap::raised(
        canvas,
        rect.x + BACK_PADDING,
        rect.y + (rect.h - keycap::HEIGHT) / 2,
        Key::B,
        skin.cap(canvas.palette, Key::B),
    );
    let (x, y) = (x + keycap::GAP, rect.y + (rect.h - MARK_SIDE) / 2);
    shadowed(canvas, (skin.fill, skin.ink), |canvas, ink, drop| {
        ink::icon(canvas, ink::BACK, x, y + drop, MARK_SIDE, ink);
    });
}

/// A control's colours, before fading.
struct ControlInks {
    fill: u32,
    ink: u32,
    /// A value shown where the key would be.
    value: u32,
}

/// How much higher a control as low as `area` draws.
fn rise(area: Rect) -> i32 {
    (CONTROL_HEIGHT - area.h) / 2
}

/// A control's body and label, without its lower half.
fn control_top(canvas: &mut Canvas, (label, area, is_enabled): (&str, Rect, bool), tint: Tint) -> ControlInks {
    let colors = canvas.palette;
    let (fill, ink) = tint.fill_ink(colors);
    let value = if tint.is_solid() { mix(fill, ink, colors.control_key_share) } else { colors.button_muted };
    let fade = fader(colors, is_enabled);
    raised(canvas, area, BUTTON_RADIUS, fade(fill));
    let room = area.w - 2 * HAIRLINE;
    let face = text_within(label, room, Text::Fine, Text::Tiny);
    let label = clip(face, label, room, Cut::End);
    let (x, top) = (area.x + (area.w - face.width(&label)) / 2, below(face, area.y + CONTROL_LABEL_TOP - rise(area)));
    shadowed(canvas, (fade(fill), fade(ink)), |canvas, ink, drop| {
        canvas.text(face.inked(ink), x, top + drop, &label);
    });
    ControlInks { fill, ink, value }
}

/// Label over its key in a small filled box.
fn control(canvas: &mut Canvas, button: &Button, tint: Tint) {
    let (area, colors) = (button.area, canvas.palette);
    let inks = control_top(canvas, (&button.label, area, button.is_enabled), tint);
    let fade = fader(colors, button.is_enabled);
    let cap = Cap::on_face(colors, inks.fill, inks.ink).for_key(colors, button.key).map(&fade);
    let text = keycap::label(button.key);
    let w = Text::Tiny.width(text) + CONTROL_KEY_PADDING;
    let top = area.y + CONTROL_KEY_TOP - rise(area);
    let box_ = rect(area.x + (area.w - w) / 2, top, w, CONTROL_KEY_HEIGHT);
    keycap::pill(canvas, box_, cap);
    put_mid(canvas, Text::Tiny.inked(cap.letter), box_, text);
}

/// A control no key works: `label` over its value.
pub(super) fn valued(
    canvas: &mut Canvas,
    (label, value): (&str, &str),
    area: Rect,
    (is_held, is_enabled): (bool, bool),
) {
    let tint = if is_held { Tint::Held } else { Tint::Plain };
    let inks = control_top(canvas, (label, area, is_enabled), tint);
    let fade = fader(canvas.palette, is_enabled);
    let value = clip(Text::Detail, value, area.w - 2 * HAIRLINE, Cut::End);
    let line = rect(area.x, area.y + CONTROL_VALUE_TOP - rise(area), area.w, CONTROL_KEY_HEIGHT);
    shadowed(canvas, (fade(inks.fill), fade(inks.value)), |canvas, ink, drop| {
        put_mid(canvas, Text::Detail.inked(ink), line.lowered(drop), &value);
    });
}
