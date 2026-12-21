//! Touch controls for the playing song.

use super::super::bar;
use super::super::button::{self, Button, Look, Tint};
use super::super::card::panel;
use super::super::controls::{self, PANEL_SLOTS};
use super::super::header::{Fit, Header};
use super::super::keycap::{self, Cap};
use super::super::measure::{BODY_TOP, CARD_PADDING, CARD_WIDTH, GROUP_GAP, MARGIN, TEXT_GAP, TIGHT_GAP};
use super::super::page::{Page, Shape};
use super::super::parts::{Rect, rect};
use super::super::redraw::Part;
use super::super::switch;
use super::super::writing::{below, middle_baseline, put, put_right};
use super::{LENGTH_ROOM, PERMILLE, VOLUME_MAX, volume_text};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::{Label, Language, Locale};
use crate::model::controls::music;
use crate::model::{Key, PlayerPanel, Repeat, Touch};
use crate::text::Text;

/// The touch screen: seek bar, volume bar, then lid keys.
const SEEK: Rect = rect(MARGIN, BODY_TOP, CARD_WIDTH, 34);
const KNOB: i32 = 5;
const KNOB_CENTER: i32 = 2;
const SEEK_LEFT: i32 = SEEK.x + CARD_PADDING + KNOB + 1;
const SEEK_RIGHT: i32 = SEEK.right() - CARD_PADDING - KNOB - 1;
const SEEK_TIME_TOP: i32 = 3;
const SEEK_TRACK_MIDDLE: i32 = 23;
const VOLUME: Rect = rect(MARGIN, SEEK.bottom() + 3, CARD_WIDTH, 22);
const VOL_KNOB: i32 = 5;
const VOL_LABEL_LEFT: i32 = VOLUME.x + CARD_PADDING;
const VOL_VALUE_RIGHT: i32 = VOLUME.right() - CARD_PADDING;
const VOL_LEFT: i32 = 98;
const VOL_RIGHT: i32 = 236;
const VOL_LABEL_ROOM: i32 = VOL_LEFT - VOL_KNOB - TEXT_GAP - VOL_LABEL_LEFT;
const VOL_VALUE_ROOM: i32 = VOL_VALUE_RIGHT - (VOL_RIGHT + VOL_KNOB + TEXT_GAP);
const LID: Rect = rect(MARGIN, VOLUME.bottom() + 3, CARD_WIDTH, 35);
const LID_LEFT: i32 = LID.x + CARD_PADDING;
const LID_RIGHT: i32 = LID.right() - CARD_PADDING;
const LID_KEYS_BASELINE: i32 = LID.y + 29;
/// Room for a key's name after its cap.
const KEY_NAME_ROOM: i32 = 100;

const _: () = assert!(SEEK.bottom() < VOLUME.y && VOLUME.bottom() < LID.y && LID.bottom() < PANEL_SLOTS[0].y);

/// Tap or drag the track; knob and time follow.
fn seek(canvas: &mut Canvas, player: &PlayerPanel) {
    let colors = canvas.palette;
    panel(canvas, SEEK);
    let is_seeking = player.seeking.is_some();
    let shown = player.seeking.map_or(player.permille, u32::from).min(PERMILLE as u32);
    let left = SEEK.x + CARD_PADDING;
    let right = SEEK.right() - CARD_PADDING;
    let time_base = below(Text::Detail, SEEK.y + SEEK_TIME_TOP);
    let elapsed_ink = if is_seeking { colors.target } else { colors.text };
    let end = put_right(canvas, Text::Detail.inked(colors.muted_text), right, time_base, LENGTH_ROOM, &player.length);
    put(canvas, Text::Compact.inked(elapsed_ink), left, time_base, (end - GROUP_GAP - left).max(0), &player.elapsed);
    let middle = SEEK.y + SEEK_TRACK_MIDDLE;
    let track = rect(SEEK_LEFT, middle - bar::NORMAL / 2, SEEK_RIGHT - SEEK_LEFT, bar::NORMAL);
    let fill = if is_seeking { colors.target } else { colors.accent };
    bar::progress(canvas, track, shown as f32 / PERMILLE as f32, fill);
    let x = SEEK_LEFT + (SEEK_RIGHT - SEEK_LEFT) * shown as i32 / PERMILLE;
    canvas.circle(x, middle, if is_seeking { KNOB + 1 } else { KNOB }, fill);
    canvas.circle(x, middle, KNOB_CENTER, colors.knob);
}

/// The place on the bar under `x`, 0 to 1000.
pub(in crate::screens) fn seek_at(x: i32) -> u16 {
    ((x - SEEK_LEFT) * PERMILLE / (SEEK_RIGHT - SEEK_LEFT)).clamp(0, PERMILLE) as u16
}

/// Tap or drag the volume bar; knob and percent follow.
fn volume(canvas: &mut Canvas, player: &PlayerPanel) {
    let colors = canvas.palette;
    panel(canvas, VOLUME);
    let level = player.volume.min(VOLUME_MAX as u8);
    let base = middle_baseline(Text::Heading, VOLUME.y, VOLUME.h);
    put(canvas, Text::Heading, VOL_LABEL_LEFT, base, VOL_LABEL_ROOM, canvas.label(Label::FactVolume));
    let readout = volume_text(canvas, level);
    let value_ink = if level == 0 { colors.muted_text } else { colors.text };
    let value_base = middle_baseline(Text::Compact, VOLUME.y, VOLUME.h);
    put_right(canvas, Text::Compact.inked(value_ink), VOL_VALUE_RIGHT, value_base, VOL_VALUE_ROOM, &readout);
    let middle = VOLUME.y + VOLUME.h / 2;
    let track = rect(VOL_LEFT, middle - bar::NORMAL / 2, VOL_RIGHT - VOL_LEFT, bar::NORMAL);
    let fill = if level == 0 { colors.muted_text } else { colors.accent };
    bar::progress(canvas, track, f32::from(level) / VOLUME_MAX as f32, fill);
    let x = VOL_LEFT + (VOL_RIGHT - VOL_LEFT) * i32::from(level) / VOLUME_MAX;
    canvas.circle(x, middle, VOL_KNOB, fill);
    if level > 0 {
        canvas.circle(x, middle, KNOB_CENTER, colors.knob);
    }
}

/// The software volume under `x`, 0 to 100.
pub(in crate::screens) fn volume_at(x: i32) -> u8 {
    ((x - VOL_LEFT) * VOLUME_MAX / (VOL_RIGHT - VOL_LEFT)).clamp(0, VOLUME_MAX) as u8
}

/// The lid's switch, centred vertically in its card.
fn lid_switch() -> Rect {
    switch::track(LID, LID_RIGHT)
}

/// The lid's switch, and which keys act, if any.
fn lid(canvas: &mut Canvas, is_on: bool) {
    let colors = canvas.palette;
    panel(canvas, LID);
    let heading = below(Text::Heading, LID.y + 4);
    let track = lid_switch();
    let room = track.x - GROUP_GAP - LID_LEFT;
    put(canvas, Text::Heading, LID_LEFT, heading, room, canvas.label(Label::MusicLidClosed));
    switch::draw(canvas, track, is_on, |colour| colour);
    let base = LID_KEYS_BASELINE;
    if !is_on {
        let off = canvas.label(Label::MusicLidKeysOff);
        put(canvas, Text::Caption.inked(colors.muted_text), LID_LEFT, base, room, off);
        return;
    }
    let cap_top = base - keycap::HEIGHT + 3;
    let mut x = LID_LEFT;
    let keys: [(&[Key], Label); 3] = [
        (&[Key::L], Label::HintMusicPrevious),
        (&[Key::R], Label::HintMusicNext),
        (&[Key::L, Key::R], Label::HintMusicPause),
    ];
    let base_cap = Cap { fill: colors.bar_key, letter: colors.text };
    for (caps, label) in keys {
        if caps.len() > 1 {
            x = keycap::draw_chord(canvas, x, cap_top, caps, base_cap.for_chord(colors, caps)) + TIGHT_GAP;
        } else {
            for key in caps {
                x = keycap::draw(canvas, x, cap_top, *key, base_cap.for_key(colors, *key)) + TIGHT_GAP;
            }
        }
        x = put(canvas, Text::Caption.inked(colors.text), x, base, KEY_NAME_ROOM, canvas.label(label)) + GROUP_GAP;
    }
}

fn shuffle_button(is_on: bool, language: Language) -> Button<'static> {
    let tint = if is_on { Tint::Primary } else { Tint::Plain };
    Button::new(music::SHUFFLE.key, language.text(music::SHUFFLE.label), Look::Control(tint), PANEL_SLOTS[0])
}

fn repeat_button(repeat: Repeat, language: Language) -> Button<'static> {
    let tint = if repeat == Repeat::Off { Tint::Plain } else { Tint::Primary };
    Button::new(music::REPEAT.key, language.text(music::REPEAT.label), Look::Control(tint), PANEL_SLOTS[2])
}

fn play_button(is_paused: bool, language: Language) -> Button<'static> {
    let play = if is_paused { music::PLAY } else { music::PAUSE };
    Button::new(play.key, language.text(play.label), Look::Control(Tint::Primary), PANEL_SLOTS[3])
}

/// Cards and toggle buttons, each drawn alone when changed.
pub(in crate::screens) const PANEL_PARTS: [Part<PlayerPanel>; 6] = [
    Part {
        area: SEEK,
        is_same: |before, after| {
            (&before.elapsed, &before.length, before.permille, before.seeking)
                == (&after.elapsed, &after.length, after.permille, after.seeking)
        },
        draw: seek,
    },
    Part { area: VOLUME, is_same: |before, after| before.volume == after.volume, draw: volume },
    Part {
        area: LID,
        is_same: |before, after| before.lid_keys == after.lid_keys,
        draw: |canvas, player| lid(canvas, player.lid_keys),
    },
    Part {
        area: PANEL_SLOTS[0],
        is_same: |before, after| before.shuffle == after.shuffle,
        draw: |canvas, player| button::draw(canvas, &shuffle_button(player.shuffle, canvas.language)),
    },
    Part {
        area: PANEL_SLOTS[2],
        is_same: |before, after| before.repeat == after.repeat,
        draw: |canvas, player| button::draw(canvas, &repeat_button(player.repeat, canvas.language)),
    },
    Part {
        area: PANEL_SLOTS[3],
        is_same: |before, after| before.is_paused == after.is_paused,
        draw: |canvas, player| button::draw(canvas, &play_button(player.is_paused, canvas.language)),
    },
];

/// Whether only the cards or toggle buttons changed.
pub(in crate::screens) fn is_same_panel_frame(before: &PlayerPanel, after: &PlayerPanel) -> bool {
    let PlayerPanel {
        position,
        can_step,
        permille: _,
        elapsed: _,
        length: _,
        seeking: _,
        is_paused: _,
        shuffle: _,
        repeat: _,
        volume: _,
        lid_keys: _,
    } = before;
    *position == after.position && *can_step == after.can_step
}

/// The pad's songs and seeks, then Y, X, SELECT, A.
fn buttons(player: &PlayerPanel, language: Language) -> Vec<Button<'static>> {
    let [up, left, down, right] =
        controls::panel_pad([music::PREVIOUS, music::BACK_10, music::NEXT, music::AHEAD_10], language);
    [
        shuffle_button(player.shuffle, language),
        controls::plain_at(music::OPTIONS.key, language.text(music::OPTIONS.label), PANEL_SLOTS[1]),
        repeat_button(player.repeat, language),
        play_button(player.is_paused, language),
    ]
    .into_iter()
    .chain([up.enabled(player.can_step), left, down.enabled(player.can_step), right])
    .collect()
}

impl Page for PlayerPanel {
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        let header =
            Header::new(language.text(Label::HeadPlaying), &self.position).back(true).fit(Fit::Cut(Cut::Middle));
        Shape::new(header, buttons(self, language))
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        seek(canvas, self);
        volume(canvas, self);
        lid(canvas, self.lid_keys);
    }

    /// Seek and volume bars answer where tapped; lid switch flips.
    fn touch(&self, _: Language, x: i32, y: i32) -> Option<Touch> {
        if SEEK.has(x, y) {
            return Some(Touch::Seek(u32::from(seek_at(x))));
        }
        if VOLUME.has(x, y) {
            return Some(Touch::Volume(volume_at(x)));
        }
        switch::reach(lid_switch(), LID).has(x, y).then_some(Touch::Switch(0))
    }
}

#[cfg(test)]
mod tests {
    use super::{LID, lid_switch};

    #[test]
    fn lid_switch_is_centred_vertically_in_its_card() {
        let track = lid_switch();
        let above = track.y - LID.y;
        let below = LID.bottom() - track.bottom();
        assert!((above - below).abs() <= 1, "above {above}, below {below}");
    }
}
