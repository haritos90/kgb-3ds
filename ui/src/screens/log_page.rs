//! The log page on the touch screen, and its keys.

use super::bar;
use super::button::Button;
use super::card::panel;
use super::controls::{self, ROW_TOP};
use super::header::{self, Header};
use super::measure::{BODY_TEXT_LEFT, BODY_TEXT_RIGHT, BODY_TOP, CARD_WIDTH, HEADER_HEIGHT, MARGIN};
use super::page::{Head, Page, Shape};
use super::parts::{Rect, rect};
use super::rows::Scroller;
use super::writing::{below, put_mid, put_right};
use super::{BOTTOM, LOG_WINDOW};
use crate::canvas::Canvas;
use crate::lang::{Label, Language, Locale};
use crate::model::LogPage;
use crate::model::controls::log;
use crate::text::Text;

/// Where a finger drags the log: its card and below.
const BAND: Rect = rect(0, HEADER_HEIGHT, BOTTOM.0, ROW_TOP - BODY_TOP);
const CARD: Rect = rect(MARGIN, BODY_TOP, CARD_WIDTH, 66);
/// Texts at the card's ends, over and under the bar.
const LEFT: i32 = BODY_TEXT_LEFT;
const RIGHT: i32 = BODY_TEXT_RIGHT;
const ENDS_TOP: i32 = 39;
const SAVED_TOP: i32 = 76;
const SAVED_ROOM: i32 = 230;
/// The range, between the ends' labels.
const RANGE: Rect = rect(LEFT + 90, ENDS_TOP, RIGHT - LEFT - 180, 12);
/// The bar of the whole log, and the shortest thumb.
const TRACK: Rect = rect(LEFT, 58, RIGHT - LEFT, bar::THICK);
const THUMB_LEAST: usize = 8;

/// Line, page and save: each also a button.
fn keys(language: Language) -> Vec<Button<'static>> {
    controls::plain(&log::ROW, ROW_TOP, language)
}

/// The button that opens the reader, at the header's right.
fn reader_button(language: Language) -> Button<'static> {
    header::button(log::READER.key, language.text(log::READER.label))
}

impl Page for LogPage {
    /// Back, the reader in the header, then the buttons.
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        Shape::new(
            Head::with(Header::new(language.text(Label::HeadLog), "").back(true), reader_button(language)),
            keys(language),
        )
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        draw(canvas, self);
    }

    /// The log, dragged by a finger on its card.
    fn scroller(&self) -> Option<Scroller> {
        let offset = self.first as i32 * LOG_WINDOW.pitch + self.shift;
        Scroller::elsewhere(LOG_WINDOW, offset, self.total, BAND)
    }
}

/// The card: ends, range, bar and the file saved.
fn draw(canvas: &mut Canvas, log_page: &LogPage) {
    let colors = canvas.palette;
    let count = |n: usize| canvas.marks.count(n as u64);
    let range = match log_page.total {
        0 => "0".to_string(),
        total => canvas.language.fill(
            Label::LogpageRange,
            &[&count(log_page.first + 1), &count(log_page.first + log_page.shown), &count(total)],
        ),
    };
    panel(canvas, CARD);
    canvas.text(Text::Caption, LEFT, below(Text::Caption, ENDS_TOP), canvas.label(Label::LogpageOldest));
    canvas.text_right(Text::Caption, RIGHT, below(Text::Caption, ENDS_TOP), canvas.label(Label::LogpageNewest));
    put_mid(canvas, Text::Caption, RANGE, &range);
    let track = TRACK;
    let radius = track.h / 2;
    bar::track(canvas, track, None);
    // Thumb width: the share shown. Place: pixels scrolled.
    if let Some(share) = (track.w as usize * log_page.shown.max(1)).checked_div(log_page.total) {
        let w = share.clamp(THUMB_LEAST, track.w as usize);
        let room = track.w as usize - w;
        let pitch = LOG_WINDOW.pitch as usize;
        let along = log_page.first * pitch + log_page.shift.max(0) as usize;
        let x = (room * along / (log_page.total.saturating_sub(log_page.shown) * pitch).max(1)).min(room);
        canvas.round_rect(track.x + x as i32, track.y, w as i32, track.h, radius, colors.accent);
    }
    canvas.text(Text::Caption, LEFT, below(Text::Caption, SAVED_TOP), canvas.label(Label::LogpageSaved));
    put_right(canvas, Text::Detail, RIGHT, below(Text::Caption, SAVED_TOP), SAVED_ROOM, &log_page.saved);
}
