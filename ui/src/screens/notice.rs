//! A notice's title, lines and bar, on either screen.

use super::bar;
use super::button::{Button, Look, Tint};
use super::card::panel;
use super::controls::actions;
use super::page::{self, Page, Shape};
use super::parts::{Rect, part, rect};
use super::sheet;
use super::writing::{below, clip};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::Locale;
use crate::model::{Line, Notice, Progress};
use crate::text::Text;

/// A notice's lines and their pitch, on either screen.
const LINES: usize = 3;
const PITCH: i32 = 18;
/// The touch screen's card, title, lines and bar.
const NOTICE_CARD: Rect = rect(sheet::LEFT, 46, sheet::WIDTH, 100);
const NOTICE_LEFT: i32 = sheet::LEFT + sheet::PADDING;
const NOTICE_ROOM: i32 = sheet::WIDTH - 2 * sheet::PADDING;
const NOTICE_TITLE_TOP: i32 = 60;
const NOTICE_LINES_TOP: i32 = 88;
/// Lines past the second raise the card's top.
const NOTICE_ROOMY_LINES: usize = 2;
const NOTICE_BAR: Rect = rect(NOTICE_LEFT, 128, NOTICE_ROOM, bar::NORMAL);

/// Where a notice's texts and bar sit, centred on `middle`.
pub(super) struct Frame {
    pub title: Text,
    pub title_top: i32,
    pub lines_top: i32,
    pub middle: i32,
    pub room: i32,
    pub bar: Rect,
}

/// The title, up to three lines, and any bar.
pub(super) fn texts(canvas: &mut Canvas, n: &Notice, frame: &Frame) {
    let colors = canvas.palette;
    let title = clip(frame.title, &n.title, frame.room, Cut::End);
    canvas.text_center(frame.title, frame.middle, below(frame.title, frame.title_top), &title);
    for (i, Line { text, tone, .. }) in n.lines.iter().take(LINES).enumerate() {
        let base = below(Text::Body, frame.lines_top + i as i32 * PITCH);
        canvas.text_center(
            Text::Body.inked(colors.tone(*tone)),
            frame.middle,
            base,
            &clip(Text::Body, text, frame.room, Cut::End),
        );
    }
    if let Some(Progress { done, total }) = n.progress {
        bar::progress(canvas, frame.bar, part(done, total), colors.progress);
    }
}
/// Small text under the first button of an untitled notice.
const NOTICE_HINT_GAP: i32 = 6;
const NOTICE_HINT_PITCH: i32 = 14;

/// A notice's lines, small and centred, under its first button.
fn under_button(canvas: &mut Canvas, n: &Notice, first: Option<&Button>) {
    let colors = canvas.palette;
    let Some(rect) = first.map(|button| button.area) else { return };
    let balanced =
        |line: &Line| super::prompt::balanced(Text::Detail, &line.text, rect.w).into_iter().zip([line.tone; 2]);
    for (i, (row, tone)) in n.lines.iter().flat_map(balanced).enumerate() {
        let top = rect.bottom() + NOTICE_HINT_GAP + i as i32 * NOTICE_HINT_PITCH;
        canvas.text_center(Text::Detail.inked(colors.tone(tone)), rect.x + rect.w / 2, below(Text::Detail, top), &row);
    }
}

/// A sheet in the middle of an otherwise empty screen.
impl Page for Notice {
    /// A pressed button takes the warning role; the others fade.
    fn shape(&self, _: Locale) -> Shape<'_> {
        let press = |button: Button<'static>| match self.pressed {
            Some(key) if key == button.key => Button { look: Look::Wide(Tint::Held), ..button },
            Some(_) => button.enabled(false),
            None => button,
        };
        let controls = actions(&self.actions).into_iter().map(press).collect();
        Shape { is_live: self.pressed.is_none(), ..Shape::new(None, controls) }
    }

    fn body(&self, canvas: &mut Canvas, shape: &Shape) {
        draw(canvas, self, shape.controls.first());
    }

    fn frame(&self) -> page::Frame {
        page::Frame::Whole
    }
}

/// The card and texts, or lines under the first button.
fn draw(canvas: &mut Canvas, n: &Notice, first: Option<&Button>) {
    if n.title.is_empty() {
        return under_button(canvas, n, first);
    }
    let raised = n.lines.len().clamp(NOTICE_ROOMY_LINES, LINES) as i32 - NOTICE_ROOMY_LINES as i32;
    let rise = raised * PITCH;
    let card = rect(NOTICE_CARD.x, NOTICE_CARD.y - rise, NOTICE_CARD.w, NOTICE_CARD.h + rise);
    panel(canvas, card);
    let frame = Frame {
        title: Text::Title,
        title_top: NOTICE_TITLE_TOP - rise,
        lines_top: NOTICE_LINES_TOP - rise,
        middle: card.x + card.w / 2,
        room: NOTICE_ROOM,
        bar: NOTICE_BAR,
    };
    texts(canvas, n, &frame);
}
