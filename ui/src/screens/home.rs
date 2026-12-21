//! Home on the touch screen, and the full-screen QR code.

use super::BOTTOM;
use super::button::{Button, CONTROL_HEIGHT, CONTROL_WIDTH};
use super::card::panel;
use super::controls::{self, ROW_TOP};
use super::devices;
use super::header::{BACK, Header};
use super::measure::{BODY_TOP, CARD_WIDTH, COLUMN_GAP, DOT_RADIUS, HAIRLINE, MARGIN, NARROW_GAP};
use super::page::{Frame, Page, Shape};
use super::parts::{Rect, qr, rect};
use super::redraw::Part;
use super::writing::{below, put};
use crate::canvas::Canvas;
use crate::lang::{Label, Language, Locale};
use crate::model::controls::home;
use crate::model::{HomeControls, Key, QrCode, Touch};
use crate::text::Text;

/// The server and the devices share one card.
const HOME_CARD: Rect = rect(MARGIN, BODY_TOP, CARD_WIDTH, 130);
const DEVICES_LINE: i32 = 84;
const DEVICES_TOP: i32 = DEVICES_LINE + HAIRLINE;
const STATE_TOP: i32 = 38;
const STATE_DOT_Y: i32 = 45;
/// The detail has the card's width, below the buttons.
const DETAIL_TOP: i32 = 69;
/// The Stop and Start button, and Remote install beside it.
const SERVER_BUTTON: Rect = rect(244, 35, CONTROL_WIDTH, CONTROL_HEIGHT);
/// Room either side of Remote install's label.
const LABEL_SPARE: i32 = 4;
/// The code beside the back button; its border, in modules.
const CODE_LEFT: i32 = 60;
const CODE_QUIET: i32 = 4;

fn server_button(stops_server: bool, language: Language) -> Button<'static> {
    let server = if stops_server { home::STOP } else { home::START };
    controls::plain_at(server.key, language.text(server.label), SERVER_BUTTON)
}

/// Its label's width, within the table's room, left of Stop.
fn remote_area(language: Language) -> Rect {
    let label = Text::Fine.width(language.text(home::REMOTE.label)).min(home::REMOTE.label.px());
    let w = (label + 2 * LABEL_SPARE).max(CONTROL_WIDTH);
    rect(SERVER_BUTTON.x - NARROW_GAP - w, SERVER_BUTTON.y, w, CONTROL_HEIGHT)
}

/// Dimmed without Wi-Fi, which a link needs.
fn remote_button(is_online: bool, language: Language) -> Button<'static> {
    controls::plain_at(home::REMOTE.key, language.text(home::REMOTE.label), remote_area(language)).enabled(is_online)
}

fn home_buttons(language: Language) -> Vec<Button<'static>> {
    controls::plain(&home::ROW, ROW_TOP, language)
}

/// The devices table, below the card's line.
pub(super) const DEVICES_PART: Part<HomeControls> = Part {
    area: rect(HOME_CARD.x, DEVICES_TOP, HOME_CARD.w, HOME_CARD.bottom() - DEVICES_TOP),
    is_same: |before, after| before.devices == after.devices,
    draw: |canvas, h| {
        panel(canvas, HOME_CARD);
        devices::draw(canvas, &h.devices);
    },
};

/// Whether all but the devices are the same.
pub(super) fn is_same_home(before: &HomeControls, after: &HomeControls) -> bool {
    let parts = |home: &HomeControls| (home.is_serving, home.stops_server, home.is_online, home.detail_tone);
    parts(before) == parts(after) && (&before.detail, &before.model) == (&after.detail, &after.model)
}

impl Page for HomeControls {
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        let server = [server_button(self.stops_server, language), remote_button(self.is_online, language)];
        let controls = server.into_iter().chain(home_buttons(language)).collect();
        Shape::new(Header::new(language.text(Label::HeadHome), &self.model), controls)
    }

    /// The state and the server's detail, then the devices.
    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        let colors = canvas.palette;
        panel(canvas, HOME_CARD);
        let dot = if self.is_serving { colors.success } else { colors.muted_text };
        canvas.circle(devices::DOT.0, STATE_DOT_Y, DOT_RADIUS, dot);
        let state = canvas.label(if self.is_serving { Label::ServerOn } else { Label::ServerOff });
        let state_room = remote_area(canvas.language).x - COLUMN_GAP - devices::NAME_LEFT;
        put(canvas, Text::Value, devices::NAME_LEFT, below(Text::Value, STATE_TOP), state_room, state);
        let room = devices::RIGHT - devices::LEFT;
        let detail = Text::Caption.inked(colors.tone(self.detail_tone));
        put(canvas, detail, devices::LEFT, below(Text::Caption, DETAIL_TOP), room, &self.detail);
        canvas.rect(HOME_CARD.x, DEVICES_LINE, HOME_CARD.w, HAIRLINE, colors.divider);
        devices::draw(canvas, &self.devices);
    }
}

/// The full-screen code; any tap or key closes it.
impl Page for QrCode {
    fn shape(&self, _: Locale) -> Shape<'_> {
        Shape::new(None, vec![Button::back(BACK)])
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        qr(canvas, rect(CODE_LEFT, 0, BOTTOM.0 - CODE_LEFT, BOTTOM.1), 0, CODE_QUIET, &self.link, true);
    }

    fn frame(&self) -> Frame {
        Frame::Whole
    }

    fn touch(&self, _: Language, _x: i32, _y: i32) -> Option<Touch> {
        Some(Touch::Key(Key::B))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_button_sits_inside_the_card_above_its_line() {
        assert!(HOME_CARD.has(SERVER_BUTTON.x, SERVER_BUTTON.y) && SERVER_BUTTON.bottom() < DEVICES_LINE);
        let remote = remote_area(Language::DEFAULT);
        assert!(remote.right() < SERVER_BUTTON.x && below(Text::Caption, DETAIL_TOP) < DEVICES_LINE);
        let row = home_buttons(Language::DEFAULT);
        assert!(row.iter().all(|button| button.area.y >= HOME_CARD.bottom()));
    }

    #[test]
    fn the_state_keeps_its_room_beside_the_widest_remote_install() {
        let widest = home::REMOTE.label.px() + 2 * LABEL_SPARE;
        let room = SERVER_BUTTON.x - NARROW_GAP - widest - COLUMN_GAP - devices::NAME_LEFT;
        assert!([Label::ServerOn, Label::ServerOff].iter().all(|label| label.px() <= room), "room {room}");
    }
}
