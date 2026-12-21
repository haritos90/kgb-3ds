//! The Home card's devices table, columns sized by text.

use super::measure::{BODY_TEXT_LEFT, BODY_TEXT_RIGHT, CARD_WIDTH, COLUMN_GAP, DOT_RADIUS, MARGIN, TEXT_GAP};
use super::parts::{Rect, rect};
use super::writing::{below, middle_baseline, put, put_mid, put_right};
use crate::canvas::Canvas;
use crate::lang::{Label, Language};
use crate::model::Device;
use crate::text::Text;

pub(super) const LEFT: i32 = BODY_TEXT_LEFT;
pub(super) const RIGHT: i32 = BODY_TEXT_RIGHT;
pub(super) const NAME_LEFT: i32 = 33;
pub(super) const DOT: (i32, i32) = (LEFT + DOT_RADIUS, 8);
const HEADER_BASE: i32 = 89;
const TOP: i32 = 103;
const PITCH: i32 = 15;
/// Where "No devices" sits.
const EMPTY: Rect = rect(MARGIN, TOP, CARD_WIDTH, PITCH);
/// Where the count of devices left out sits.
const MORE_TOP: i32 = TOP + ROWS as i32 * PITCH;
/// Devices listed on Home; the count covers the rest.
pub(super) const ROWS: usize = 3;
/// Space between two columns.
const GAP: i32 = COLUMN_GAP;
/// Space between the word Devices and its count.
const COUNT_GAP: i32 = TEXT_GAP;
/// A row's height, inside its pitch.
const ROW_HEIGHT: i32 = 14;

/// Where the columns of the shown rows sit.
#[derive(Debug, PartialEq, Eq)]
struct Columns {
    /// The name starts at `NAME_LEFT`.
    name_width: i32,
    address_left: i32,
    address_width: i32,
    /// The amounts end at `RIGHT`.
    amounts_width: i32,
}

/// A row's texts besides the name.
struct Cells<'a> {
    address: &'a str,
    amounts: String,
}

fn widest<'a>(texts: impl Iterator<Item = &'a str>) -> i32 {
    texts.map(|text| Text::Detail.width(text)).max().unwrap_or(0)
}

/// Right to left by widest text; the header is small.
fn columns(head: &str, rows: &[Cells<'_>]) -> Columns {
    // A column takes what the right ones leave.
    let room = |used: i32| (RIGHT - NAME_LEFT - used - GAP).max(0);
    let amounts_width =
        widest(rows.iter().map(|cells| cells.amounts.as_str())).max(Text::Caption.width(head)).min(room(0));
    let used = amounts_width + GAP;
    let address_width = widest(rows.iter().map(|cells| cells.address)).min(room(used));
    let address_left = RIGHT - used - address_width;
    let name_width = (address_left - GAP - NAME_LEFT).max(0);
    Columns { name_width, address_left, address_width, amounts_width }
}

fn cells(language: Language, device: &Device) -> Cells<'_> {
    Cells { address: &device.address, amounts: language.fill(Label::DeviceAmounts, &[&device.received, &device.sent]) }
}

/// The header, the rows, and the count left out.
pub(super) fn draw(canvas: &mut Canvas, devices: &[Device]) {
    let colors = canvas.palette;
    let shown = &devices[..devices.len().min(ROWS)];
    let rows: Vec<Cells> = shown.iter().map(|device| cells(canvas.language, device)).collect();
    let head = canvas.label(Label::HomeTraffic);
    let end = canvas.text(Text::Caption, LEFT, below(Text::Caption, HEADER_BASE), canvas.label(Label::HomeDevices));
    if devices.is_empty() {
        put_mid(canvas, Text::Empty, EMPTY, canvas.label(Label::HomeNoDevices));
        return;
    }
    canvas.text(
        Text::Caption,
        end + COUNT_GAP,
        below(Text::Caption, HEADER_BASE),
        &canvas.marks.count(devices.len() as u64),
    );
    let at = columns(head, &rows);
    let base = below(Text::Caption, HEADER_BASE);
    put_right(canvas, Text::Caption, RIGHT, base, at.amounts_width, head);
    for (i, (device, cell)) in shown.iter().zip(&rows).enumerate() {
        let y = TOP + i as i32 * PITCH;
        canvas.circle(DOT.0, y + DOT.1, DOT_RADIUS, if device.is_active { colors.success } else { colors.muted_text });
        let (name, ink) =
            if device.name.is_empty() { ("—", colors.muted_text) } else { (device.name.as_str(), colors.text) };
        let base = middle_baseline(Text::Detail, y, ROW_HEIGHT);
        put(canvas, Text::Detail.inked(ink), NAME_LEFT, base, at.name_width, name);
        put(canvas, Text::Caption, at.address_left, base, at.address_width, cell.address);
        put_right(canvas, Text::Detail, RIGHT, base, at.amounts_width, &cell.amounts);
    }
    if let Some(more) = devices.len().checked_sub(ROWS).filter(|n| *n > 0) {
        let text = canvas.language.fill(Label::HomeAndMore, &[&canvas.marks.count(more as u64)]);
        canvas.text(Text::Caption, LEFT, below(Text::Caption, MORE_TOP), &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell<'a>(address: &'a str, amounts: &str) -> Cells<'a> {
        Cells { address, amounts: amounts.into() }
    }

    #[test]
    fn the_widest_text_keeps_every_column_whole_and_apart() {
        let rows = [cell("255.255.255.254", "999.9 MB / 999.9 MB"), cell("192.168.1.31", "2 KB / 96 KB")];
        let at = columns("Rcvd / Sent", &rows);
        let amounts_left = RIGHT - Text::Caption.width("999.9 MB / 999.9 MB");
        assert_eq!(at.amounts_width, Text::Caption.width("999.9 MB / 999.9 MB"));
        assert!(at.address_left + at.address_width + GAP <= amounts_left);
        assert!(NAME_LEFT + at.name_width + GAP <= at.address_left);
        assert!(at.address_width >= Text::Caption.width("255.255.255.254"));
        assert!(at.name_width > 0);
    }

    #[test]
    fn a_usual_name_shows_whole() {
        let rows = [cell("192.168.1.20", "1.9 GB / 12 MB"), cell("192.168.1.144", "48 MB / 3.1 GB")];
        let at = columns("Rcvd / Sent", &rows);
        assert!(Text::Detail.width("Desk-Laptop") <= at.name_width);
    }

    #[test]
    fn far_wider_texts_stay_inside_the_card() {
        let wide = "W".repeat(200);
        let at = columns("Rcvd / Sent", &[cell(&wide, &wide)]);
        assert!(at.address_left >= NAME_LEFT && at.name_width == 0);
        assert!(at.amounts_width <= RIGHT - NAME_LEFT);
    }

    #[test]
    fn a_header_wider_than_its_rows_sets_the_column() {
        let at = columns("Rcvd / Sent", &[cell("192.168.1.2", "1 B / 1 B")]);
        assert_eq!(at.amounts_width, Text::Caption.width("Rcvd / Sent"));
        assert!(RIGHT - at.amounts_width >= at.address_left + at.address_width + GAP);
    }
}
