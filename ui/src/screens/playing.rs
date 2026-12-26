//! The playing song: the top screen, and its controls below.

mod panel;

use std::sync::Arc;

pub(super) use panel::{PANEL_PARTS, is_same_panel_frame, seek_at, volume_at};

use super::bar;
use super::card::panel as card_panel;
use super::ink;
use super::measure::{
    CARD_PADDING, CARD_RADIUS, COLUMN_GAP, DOT_RADIUS, GROUP_GAP, HAIRLINE, MARGIN, ROW_ICON, SMALL_RADIUS, TEXT_GAP,
    TIGHT_GAP, TOP_CARD,
};
use super::parts::{Rect, rect};
use super::redraw::Part;
use super::writing::{below, put, put_right};
use crate::canvas::{Canvas, Edges};
use crate::font::Cut;
use crate::lang::Label;
use crate::model::{Playing, Repeat};
use crate::picture::Picture;
use crate::text::Text;

/// Square cover art dimensions in pixels on the top screen.
pub const COVER_SIZE: i32 = 76;

/// The song: cover, state, title, detail, time and facts.
const NOW: Rect = rect(MARGIN, TOP_CARD.y, TOP_CARD.w, 124);
const LEFT: i32 = NOW.x + CARD_PADDING;
const RIGHT: i32 = NOW.right() - CARD_PADDING;
const COVER_BOX: Rect = rect(LEFT - HAIRLINE, NOW.y + 7, COVER_SIZE + 2 * HAIRLINE, COVER_SIZE + 2 * HAIRLINE);
const COVER_ART: Rect = COVER_BOX.inset(HAIRLINE);
const COVER_NOTE_ICON: i32 = 30;
const META_LEFT: i32 = COVER_BOX.right() + GROUP_GAP;
const META_ROOM: i32 = RIGHT - META_LEFT;
const STATE_DOT: (i32, i32) = (META_LEFT + DOT_RADIUS, 38);
const STATE_LEFT: i32 = META_LEFT + 2 * DOT_RADIUS + TIGHT_GAP + 2;
const STATE_BASELINE: i32 = 42;
const TITLE_DISPLAY_BASELINE: i32 = 71;
const TITLE_SINGLE_BASELINE: i32 = 68;
const DETAIL_DISPLAY_BASELINE: i32 = 95;
const DETAIL_SINGLE_BASELINE: i32 = 92;
const TITLE_WRAP_FIRST: i32 = 64;
const TITLE_WRAP_SECOND: i32 = 82;
const DETAIL_WRAP_BASELINE: i32 = 103;
const TIME_BASELINE: i32 = 123;
const FACTS_BASELINE: i32 = 140;
/// The next songs, under their heading.
const NEXT_GAP: i32 = 5;
const NEXT: Rect = rect(MARGIN, NOW.bottom() + NEXT_GAP, TOP_CARD.w, TOP_CARD.bottom() - NOW.bottom() - NEXT_GAP);
const NEXT_ROWS: usize = 3;
const NEXT_PITCH: i32 = 15;
/// Room for hour-long durations such as "1:08:22".
const LENGTH_ROOM: i32 = 56;
/// The bar's places, end to end.
const PERMILLE: i32 = 1000;
const VOLUME_MAX: i32 = 100;
/// Dynamic bands inside `NOW`, clear of rims and corners.
const STATE_BAND: Rect = rect(META_LEFT - 2, 29, RIGHT - META_LEFT + 4, 18);
const TIME_BAND: Rect = rect(LEFT - 2, 110, RIGHT - LEFT + 4, 17);
const FACTS_BAND: Rect = rect(LEFT - 2, 127, RIGHT - LEFT + 4, 19);

const _: () = assert!(STATE_BAND.x > COVER_BOX.right());
const _: () = assert!(STATE_BAND.y >= NOW.y + HAIRLINE && STATE_BAND.right() <= NOW.right() - CARD_RADIUS);
const _: () = assert!(TIME_BAND.x >= NOW.x + CARD_RADIUS && TIME_BAND.right() <= NOW.right() - CARD_RADIUS);
const _: () = assert!(TIME_BAND.y > COVER_BOX.bottom() && TIME_BAND.bottom() <= FACTS_BAND.y);
const _: () = assert!(FACTS_BAND.x >= NOW.x + CARD_RADIUS && FACTS_BAND.right() <= NOW.right() - CARD_RADIUS);
const _: () = assert!(FACTS_BAND.bottom() <= NOW.bottom() - HAIRLINE);

/// Elapsed at left, length at right, the bar between.
fn time_line(
    canvas: &mut Canvas,
    (left, right, base): (i32, i32, i32),
    (elapsed, length): (&str, &str),
    permille: u32,
) {
    let colors = canvas.palette;
    let start = put(canvas, Text::Compact, left, base, LENGTH_ROOM, elapsed) + COLUMN_GAP;
    let end = put_right(canvas, Text::Compact, right, base, LENGTH_ROOM, length) - COLUMN_GAP;
    let middle = base - Text::Compact.face().ascent / 2;
    let track = rect(start, middle - bar::SLIM / 2, (end - start).max(0), bar::SLIM);
    bar::progress(canvas, track, permille as f32 / PERMILLE as f32, colors.accent);
}

/// Such as "100%", or "Muted" at zero.
fn volume_text(canvas: &Canvas, volume: u8) -> String {
    if volume == 0 {
        canvas.label(Label::MusicMuted).to_string()
    } else {
        canvas.language.fill(Label::PercentSmall, &[&volume.min(VOLUME_MAX as u8).to_string()])
    }
}

pub(super) fn top(canvas: &mut Canvas, playing: &Playing) {
    now(canvas, playing);
    next(canvas, playing);
}

/// Draws the album cover frame or a themed music placeholder.
fn cover_tile(canvas: &mut Canvas, playing: &Playing) {
    let colors = canvas.palette;
    if let Some(art) = playing.cover.as_deref().filter(|art| art.width > 0 && art.height > 0) {
        canvas.rect(COVER_ART.x, COVER_ART.y, COVER_ART.w, COVER_ART.h, colors.frame);
        let w = (art.width as i32).min(COVER_ART.w);
        let h = (art.height as i32).min(COVER_ART.h);
        let x = COVER_ART.x + (COVER_ART.w - w) / 2;
        let y = COVER_ART.y + (COVER_ART.h - h) / 2;
        canvas.clipped(COVER_ART.x, COVER_ART.y, COVER_ART.w, COVER_ART.h, |canvas| {
            canvas.blit(x, y, art.width as i32, art.pixels());
        });
        let rim = Edges { light: colors.outline, shade: colors.outline };
        canvas.rim(COVER_BOX.x, COVER_BOX.y, COVER_BOX.w, COVER_BOX.h, 0, rim);
        return;
    }
    canvas.round_rect(COVER_BOX.x, COVER_BOX.y, COVER_BOX.w, COVER_BOX.h, SMALL_RADIUS, colors.frame);
    let rim = Edges { light: colors.divider, shade: colors.divider };
    canvas.rim(COVER_BOX.x, COVER_BOX.y, COVER_BOX.w, COVER_BOX.h, SMALL_RADIUS, rim);
    let icon_x = COVER_BOX.x + (COVER_BOX.w - COVER_NOTE_ICON) / 2;
    let icon_y = COVER_BOX.y + (COVER_BOX.h - COVER_NOTE_ICON) / 2;
    ink::icon(canvas, ink::NOTES, icon_x, icon_y, COVER_NOTE_ICON, colors.audio_kind);
}

/// Draws song title (up to two lines), star and detail.
fn title_and_detail(canvas: &mut Canvas, playing: &Playing) {
    let colors = canvas.palette;
    let title_room = if playing.is_favorite { META_ROOM - ROW_ICON - TEXT_GAP } else { META_ROOM };
    let (star_base, detail_base) = if Text::Display.width(&playing.title) <= title_room {
        put(canvas, Text::Display, META_LEFT, TITLE_DISPLAY_BASELINE, title_room, &playing.title);
        (TITLE_DISPLAY_BASELINE, DETAIL_DISPLAY_BASELINE)
    } else if Text::Title.width(&playing.title) <= title_room {
        put(canvas, Text::Title, META_LEFT, TITLE_SINGLE_BASELINE, title_room, &playing.title);
        (TITLE_SINGLE_BASELINE, DETAIL_SINGLE_BASELINE)
    } else {
        let face = Text::Title.face();
        let wrapped = face.wrap(&playing.title, title_room);
        if wrapped.len() >= 2 {
            let second = face.fit(&wrapped[1..].join(" "), META_ROOM, Cut::End);
            put(canvas, Text::Title, META_LEFT, TITLE_WRAP_FIRST, title_room, &wrapped[0]);
            put(canvas, Text::Title, META_LEFT, TITLE_WRAP_SECOND, META_ROOM, &second);
            (TITLE_WRAP_FIRST, DETAIL_WRAP_BASELINE)
        } else {
            put(canvas, Text::Title, META_LEFT, TITLE_SINGLE_BASELINE, title_room, &playing.title);
            (TITLE_SINGLE_BASELINE, DETAIL_SINGLE_BASELINE)
        }
    };
    if playing.is_favorite {
        ink::icon(canvas, ink::STAR, RIGHT - ROW_ICON, star_base - ROW_ICON + 2, ROW_ICON, colors.warning);
    }
    put(canvas, Text::Body.inked(colors.muted_text), META_LEFT, detail_base, META_ROOM, &playing.detail);
}

/// State, time and facts bands, each drawn alone.
pub(super) const TOP_PARTS: [Part<Playing>; 3] = [
    Part { area: STATE_BAND, is_same: |before, after| before.is_paused == after.is_paused, draw: state_part },
    Part {
        area: TIME_BAND,
        is_same: |before, after| {
            (&before.elapsed, &before.length, before.permille) == (&after.elapsed, &after.length, after.permille)
        },
        draw: time_part,
    },
    Part {
        area: FACTS_BAND,
        is_same: |before, after| {
            (before.shuffle, before.repeat, before.volume) == (after.shuffle, after.repeat, after.volume)
        },
        draw: facts_part,
    },
];

fn is_same_cover(before: Option<&Arc<Picture>>, after: Option<&Arc<Picture>>) -> bool {
    match (before, after) {
        (None, None) => true,
        (Some(first), Some(second)) => Arc::ptr_eq(first, second) || first == second,
        _ => false,
    }
}

/// Whether all but state, time and facts match.
pub(super) fn is_same_top_frame(before: &Playing, after: &Playing) -> bool {
    let Playing {
        title,
        detail,
        format,
        cover,
        is_favorite,
        next,
        is_paused: _,
        elapsed: _,
        length: _,
        permille: _,
        shuffle: _,
        repeat: _,
        volume: _,
    } = before;
    (title, detail, format, is_favorite, next)
        == (&after.title, &after.detail, &after.format, &after.is_favorite, &after.next)
        && is_same_cover(cover.as_ref(), after.cover.as_ref())
}

fn fill_band(canvas: &mut Canvas, area: Rect) {
    canvas.rect(area.x, area.y, area.w, area.h, canvas.palette.panel);
}

fn state_line(canvas: &mut Canvas, playing: &Playing) {
    let colors = canvas.palette;
    let (dot, state) = if playing.is_paused {
        (colors.muted_text, canvas.label(Label::MusicPaused))
    } else {
        (colors.success, canvas.label(Label::MusicPlaying))
    };
    canvas.circle(STATE_DOT.0, STATE_DOT.1, DOT_RADIUS, dot);
    let end = put(canvas, Text::Caption, STATE_LEFT, STATE_BASELINE, RIGHT - STATE_LEFT, state);
    put_right(canvas, Text::Detail, RIGHT, STATE_BASELINE, (RIGHT - end - COLUMN_GAP).max(0), &playing.format);
}

fn time_strip(canvas: &mut Canvas, playing: &Playing) {
    let times = (playing.elapsed.as_str(), playing.length.as_str());
    time_line(canvas, (LEFT, RIGHT, TIME_BASELINE), times, playing.permille);
}

fn facts_line(canvas: &mut Canvas, playing: &Playing) {
    let colors = canvas.palette;
    let switch = |on: bool| if on { Label::MusicOn } else { Label::MusicOff };
    let repeat = match playing.repeat {
        Repeat::Off => Label::MusicOff,
        Repeat::Folder => Label::ValueRepeatFolder,
        Repeat::Song => Label::ValueRepeatSong,
    };
    let volume = volume_text(canvas, playing.volume);
    let shuffle_ink = if playing.shuffle { colors.accent } else { colors.text };
    let repeat_ink = if playing.repeat == Repeat::Off { colors.text } else { colors.accent };
    let volume_ink = if playing.volume == 0 { colors.muted_text } else { colors.text };
    let facts = [
        (canvas.label(Label::FactShuffle), canvas.label(switch(playing.shuffle)), shuffle_ink),
        (canvas.label(Label::FactRepeat), canvas.label(repeat), repeat_ink),
        (canvas.label(Label::FactVolume), volume.as_str(), volume_ink),
    ];
    let mut x = LEFT;
    for (label, value, ink) in facts {
        let end = put(canvas, Text::Caption, x, FACTS_BASELINE, (RIGHT - x).max(0), label) + TIGHT_GAP;
        x = put(canvas, Text::Compact.inked(ink), end, FACTS_BASELINE, (RIGHT - end).max(0), value) + 2 * GROUP_GAP;
    }
}

fn state_part(canvas: &mut Canvas, playing: &Playing) {
    fill_band(canvas, STATE_BAND);
    state_line(canvas, playing);
}

fn time_part(canvas: &mut Canvas, playing: &Playing) {
    fill_band(canvas, TIME_BAND);
    time_strip(canvas, playing);
}

fn facts_part(canvas: &mut Canvas, playing: &Playing) {
    fill_band(canvas, FACTS_BAND);
    facts_line(canvas, playing);
}

fn now(canvas: &mut Canvas, playing: &Playing) {
    card_panel(canvas, NOW);
    cover_tile(canvas, playing);
    state_line(canvas, playing);
    title_and_detail(canvas, playing);
    time_strip(canvas, playing);
    facts_line(canvas, playing);
}

fn next(canvas: &mut Canvas, playing: &Playing) {
    card_panel(canvas, NEXT);
    let heading = below(Text::Heading, NEXT.y + 3);
    put(canvas, Text::Heading, LEFT, heading, RIGHT - LEFT, canvas.label(Label::MusicUpNext));
    for (i, song) in playing.next.iter().take(NEXT_ROWS).enumerate() {
        let base = heading + NEXT_PITCH * (i as i32 + 1);
        let start = put_right(canvas, Text::Detail, RIGHT, base, LENGTH_ROOM, &song.length);
        put(canvas, Text::Body, LEFT, base, (start - COLUMN_GAP - LEFT).max(0), &song.name);
    }
}
