//! The touch screen under a picture.

use super::button::{Button, CONTROL_HEIGHT, CONTROL_WIDTH, Look, Tint};
use super::card::{fact_at, panel};
use super::controls::{ROW_TOP, slot};
use super::header::Header;
use super::measure::{BODY_TOP, CARD_PADDING, CARD_WIDTH, GROUP_GAP, HINT_BAR, MARGIN};
use super::page::{Frame, Page, Shape};
use super::parts::{Rect, rect};
use super::writing::{below, clip, put, put_cut};
use super::{BOTTOM, TOP};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::{Label, Language, Locale};
use crate::model::controls::picture;
use crate::model::{Binding, PictureControls, PictureSwitch, Seen, ShotScreen, Touch, Zooming};
use crate::picture::Scale;
use crate::text::Text;

const SHEET: Rect = rect(MARGIN, BODY_TOP, CARD_WIDTH, 76);
/// The facts line, then the folder line.
const FACTS_TOP: i32 = 40;
const FOLDER_TOP: i32 = 56;
/// Least room worth starting another fact in.
const FACT_MIN: i32 = 12;
const BUTTONS: usize = 5;

/// The most a zoomed picture shows: above the key line.
pub const PICTURE_WINDOW: (usize, usize) = (TOP.0 as usize, (TOP.1 - HINT_BAR.h) as usize);

/// The zoom card, between the sheet and the buttons.
const ZOOM_CARD: Rect = rect(MARGIN, 114, CARD_WIDTH, 46);
/// The room a picture's map is fitted into.
const MAP_ROOM: Rect = rect(ZOOM_CARD.x + CARD_PADDING, ZOOM_CARD.y + 6, 64, ZOOM_CARD.h - 12);
const ZOOM_TEXT_LEFT: i32 = MAP_ROOM.x + MAP_ROOM.w + 14;
const ZOOM_BUTTON: Rect = rect(
    ZOOM_CARD.right() - CARD_PADDING - CONTROL_WIDTH,
    ZOOM_CARD.y + (ZOOM_CARD.h - CONTROL_HEIGHT) / 2,
    CONTROL_WIDTH,
    CONTROL_HEIGHT,
);
/// A map's window is never smaller than this.
const MAP_WINDOW_MIN: i32 = 3;

/// Fill shows the accent while the picture fills the screen.
fn buttons(picture_controls: &PictureControls, language: Language) -> Vec<Button<'static>> {
    let (switch, tint) = match picture_controls.switch {
        Some(PictureSwitch::Screens) => (picture::SCREENS, Tint::Plain),
        Some(PictureSwitch::Scale(Scale::Fill)) => (picture::FILL, Tint::Primary),
        Some(PictureSwitch::Scale(Scale::Real)) | None => (picture::FILL, Tint::Plain),
    };
    let button = |i: usize, binding: Binding, is_on: bool| {
        Button::new(binding.key, language.text(binding.label), Look::Control(Tint::Plain), slot(i, BUTTONS, ROW_TOP))
            .enabled(is_on)
    };
    let zoom = picture_controls.zoom.map(|zoom| {
        let tint = if zoom.percent.is_some() { Tint::Primary } else { Tint::Plain };
        Button::new(picture::ZOOM.key, language.text(picture::ZOOM.label), Look::Control(tint), ZOOM_BUTTON)
    });
    [
        button(0, picture::PREVIOUS, picture_controls.has_previous),
        button(1, picture::NEXT, picture_controls.has_next),
        Button { look: Look::Control(tint), ..button(2, switch, picture_controls.switch.is_some()) },
        button(3, picture::OPTIONS, picture_controls.has_options),
        button(4, picture::BACK, true),
    ]
    .into_iter()
    .chain(zoom)
    .collect()
}

impl Page for PictureControls {
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        Shape::new(Header::new(language.text(Label::HeadPicture), &self.position), buttons(self, language))
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        sheet(canvas, self);
        if let Some(zoom) = &self.zoom {
            zoom_card(canvas, zoom);
        }
    }

    /// A zoomed picture is dragged from anywhere but a button.
    fn pan_area(&self) -> Option<Rect> {
        self.zoom.filter(|zoom| zoom.percent.is_some()).map(|_| rect(0, 0, BOTTOM.0, BOTTOM.1))
    }
}

/// The picture's bottom screen alone; a tap stands for Y.
impl Page for ShotScreen {
    fn shape(&self, _: Locale) -> Shape<'_> {
        Shape::bare()
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        canvas.blit(0, 0, BOTTOM.0, &self.rows);
    }

    fn frame(&self) -> Frame {
        Frame::Whole
    }

    fn touch(&self, _: Language, _x: i32, _y: i32) -> Option<Touch> {
        Some(Touch::Key(picture::SCREENS.key))
    }
}

/// The name, its facts and its folder.
fn sheet(canvas: &mut Canvas, picture_controls: &PictureControls) {
    panel(canvas, SHEET);
    let (left, width) = (SHEET.x + CARD_PADDING, SHEET.w - 2 * CARD_PADDING);
    let title = below(Text::Title, SHEET.y + CARD_PADDING);
    put_cut(canvas, Text::Title, (left, title, width), &picture_controls.name, Cut::Middle);
    let base = below(Text::Caption, SHEET.y + FACTS_TOP);
    let mut x = left;
    for fact in &picture_controls.facts {
        let room = SHEET.right() - CARD_PADDING - x;
        if room < FACT_MIN {
            break;
        }
        x = put(canvas, Text::Caption, x, base, room, fact) + GROUP_GAP;
    }
    let folder = clip(Text::Caption, &picture_controls.folder, width, Cut::Middle);
    put(canvas, Text::Caption, left, below(Text::Caption, SHEET.y + FOLDER_TOP), width, &folder);
}

/// The picture's outline in `MAP_ROOM`, its sides in proportion.
fn map_of(zoom: &Zooming) -> Rect {
    let (width, height) = (zoom.width.max(1) as i64, zoom.height.max(1) as i64);
    let (room_w, room_h) = (i64::from(MAP_ROOM.w), i64::from(MAP_ROOM.h));
    let (w, h) = if width * room_h >= height * room_w {
        (room_w, (height * room_w / width).max(1))
    } else {
        ((width * room_h / height).max(1), room_h)
    };
    let (w, h) = (w as i32, h as i32);
    rect(MAP_ROOM.x + (MAP_ROOM.w - w) / 2, MAP_ROOM.y + (MAP_ROOM.h - h) / 2, w, h)
}

/// The window's place on the map, at least `MAP_WINDOW_MIN` square.
fn window_on(map: Rect, zoom: &Zooming) -> Rect {
    let Seen { left, top, right, bottom } = zoom.seen;
    let scaled = |at: usize, side: i32, whole: usize| (at as i64 * i64::from(side) / whole.max(1) as i64) as i32;
    let (x0, y0) = (scaled(left, map.w, zoom.width), scaled(top, map.h, zoom.height));
    let (x1, y1) = (scaled(right, map.w, zoom.width), scaled(bottom, map.h, zoom.height));
    let (w, h) = ((x1 - x0).max(MAP_WINDOW_MIN.min(map.w)), (y1 - y0).max(MAP_WINDOW_MIN.min(map.h)));
    rect(map.x + x0.min(map.w - w), map.y + y0.min(map.h - h), w, h)
}

/// The zoom's size, and a map of the window.
fn zoom_card(canvas: &mut Canvas, zoom: &Zooming) {
    let colors = canvas.palette;
    panel(canvas, ZOOM_CARD);
    let map = map_of(zoom);
    canvas.rect(map.x, map.y, map.w, map.h, colors.track);
    let window = window_on(map, zoom);
    canvas.rect(window.x, window.y, window.w, window.h, colors.accent);
    let value = match zoom.percent {
        Some(percent) => canvas.language.fill(Label::PercentBold, &[&percent.to_string()]),
        None => canvas.label(Label::ZoomFit).to_string(),
    };
    let width = ZOOM_BUTTON.x - ZOOM_TEXT_LEFT - GROUP_GAP;
    fact_at(canvas, (ZOOM_TEXT_LEFT, ZOOM_CARD.y + 8, width), (canvas.label(Label::FactZoom), &value), colors.text);
}
