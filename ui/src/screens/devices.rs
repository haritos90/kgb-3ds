//! The devices tile: names, and what each sent and received.

use std::borrow::Cow;

use super::card::panel;
use super::measure::{COLUMN_GAP, TEXT_GAP};
use super::parts::Rect;
use super::writing::{clip, middle_baseline, path_ending, put, put_mid, put_right};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::Label;
use crate::model::Device;
use crate::text::Text;

/// The head line and the rows share one height.
const LINE: i32 = 14;
const TOP: i32 = 6;
/// Devices listed; the head counts them all.
const ROWS: usize = 3;
/// A dot a little smaller than the server's.
const DOT_RADIUS: i32 = 2;
/// Where a name starts, past its dot.
const NAME_INSET: i32 = 2 * DOT_RADIUS + 1 + TEXT_GAP;

pub(super) fn draw(canvas: &mut Canvas, tile: Rect, devices: &[Device]) {
    let colors = canvas.palette;
    panel(canvas, tile);
    let (left, right) = (tile.x + COLUMN_GAP, tile.right() - COLUMN_GAP);
    let base = |line: i32| middle_baseline(Text::Detail, tile.y + TOP + line * LINE, LINE);
    let head = canvas.label(Label::HomeDevices);
    let end = put(canvas, Text::Caption, left, base(0), right - left, head) + TEXT_GAP;
    if devices.is_empty() {
        let middle = Rect { y: tile.y + TOP + LINE, h: tile.h - TOP - LINE, ..tile };
        return put_mid(canvas, Text::Empty, middle, canvas.label(Label::HomeNoDevices));
    }
    let count = canvas.marks.count(devices.len() as u64);
    let end = put(canvas, Text::Compact, end, base(0), right - end, &count) + COLUMN_GAP;
    put_right(canvas, Text::Caption, right, base(0), right - end, canvas.label(Label::HomeTraffic));
    for (line, device) in (1..).zip(devices.iter().take(ROWS)) {
        let dot = if device.is_active { colors.success } else { colors.muted_text };
        let middle = tile.y + TOP + line * LINE + LINE / 2;
        canvas.circle(left + DOT_RADIUS, middle, DOT_RADIUS, dot);
        let amounts = canvas.language.fill(Label::DeviceAmounts, &[&device.received, &device.sent]);
        let name_left = left + NAME_INSET;
        let from = put_right(canvas, Text::Detail, right, base(line), right - name_left, &amounts);
        let room = (from - COLUMN_GAP - name_left).max(0);
        // Addresses on one network differ at their ends.
        let name = if device.is_named {
            clip(Text::Detail, &device.name, room, Cut::End)
        } else {
            Cow::Owned(path_ending(Text::Detail, &device.name, room).replacen("….", "…", 1))
        };
        put(canvas, Text::Detail, name_left, base(line), room, &name);
    }
}
