//! Rows of buttons on the touch screen, and a grid.

use super::button::{self, ACTION_HEIGHT, Button, CONTROL_HEIGHT, CONTROL_WIDTH, Look, Tint};
use super::measure::{BUTTON_GAP, CARD_WIDTH, MARGIN, NARROW_GAP, TIGHT_GAP};
use super::parts::{Rect, rect};
use super::tab_bar::TABS;
use super::writing::{clip, squeeze};
use crate::font::Cut;
use crate::lang::Language;
use crate::model::controls::arrows;
use crate::model::{Action, Binding, Command, Key};
use crate::text::Text;

/// Where the row sits: four pixels above the tabs.
pub(super) const ROW_TOP: i32 = TABS.y - TIGHT_GAP - CONTROL_HEIGHT;
const GAP: i32 = NARROW_GAP;
/// The area the row is centred in.
const ROOM: (i32, i32) = (MARGIN, CARD_WIDTH);

/// The panel grid: five columns of two rows.
const PANEL_COLUMNS: usize = 5;
const PANEL_ROWS: i32 = 2;
const fn cell(column: usize, row: i32) -> Rect {
    slot(column, PANEL_COLUMNS, ROW_TOP - (PANEL_ROWS - 1 - row) * (CONTROL_HEIGHT + GAP))
}
/// Arrows laid out as on a keyboard: Up above Down.
const PANEL_ARROWS: [Binding; 4] = [arrows::UP, arrows::PAGE_UP, arrows::DOWN, arrows::PAGE_DOWN];
const PANEL_ARROW_CELLS: [Rect; 4] = [cell(1, 0), cell(0, 1), cell(1, 1), cell(2, 1)];
/// Beside the arrows: two above, two below.
pub(super) const PANEL_SLOTS: [Rect; 4] = [cell(3, 0), cell(4, 0), cell(3, 1), cell(4, 1)];
/// Buttons under a list: at most three, and their top.
const ACTIONS: usize = 3;
const ACTIONS_TOP: i32 = 158;
/// Room around a control's label.
const LABEL_PADDING: i32 = 6;
/// Room around a button's badge and label.
const ACTION_PADDING: i32 = 20;

/// The `index`th of `count` buttons at `y`.
pub(super) const fn slot(index: usize, count: usize, y: i32) -> Rect {
    let n = count as i32;
    let gaps = if n > 1 { n - 1 } else { 0 };
    let total = n * CONTROL_WIDTH + gaps * GAP;
    rect(ROOM.0 + (ROOM.1 - total) / 2 + index as i32 * (CONTROL_WIDTH + GAP), y, CONTROL_WIDTH, CONTROL_HEIGHT)
}

/// A plain control for `key` in `area`.
pub(super) fn plain_at(key: Key, label: &str, area: Rect) -> Button<'_> {
    Button::new(key, label, Look::Control(Tint::Plain), area)
}

/// Plain, enabled buttons, one for each binding.
pub(super) fn plain(list: &[Binding], y: i32, language: Language) -> Vec<Button<'static>> {
    let pad =
        |(i, binding): (usize, &Binding)| plain_at(binding.key, language.text(binding.label), slot(i, list.len(), y));
    list.iter().enumerate().map(pad).collect()
}

/// Up and Down, then at most `room` actions.
pub(super) fn with_arrows(actions: &[Action], room: usize, y: i32, language: Language) -> Vec<Button<'static>> {
    let arrows = [arrows::UP, arrows::DOWN].map(|binding| Action { binding, is_primary: false, is_enabled: true });
    let all: Vec<&Action> = arrows.iter().chain(actions.iter().take(room)).collect();
    let labels: Vec<&'static str> = all.iter().map(|action| language.text(action.binding.label)).collect();
    let pad = |((action, label), area): ((&&Action, &&'static str), Rect)| {
        let tint = if action.is_primary { Tint::Primary } else { Tint::Plain };
        Button::new(action.binding.key, *label, Look::Control(tint), area).enabled(action.is_enabled)
    };
    all.iter().zip(&labels).zip(row_slots(&labels, y)).map(pad).collect()
}

/// A row's slots at `y`; long labels take spare room.
fn row_slots(labels: &[&str], y: i32) -> Vec<Rect> {
    let spare = |label: &str| CONTROL_WIDTH - LABEL_PADDING - Text::Fine.width(label);
    let sum = |sign: i32| labels.iter().map(|label| (sign * spare(label)).max(0)).sum::<i32>();
    let (room, wanted) = (sum(1), sum(-1));
    let (mut passed, mut moved) = (0, 0);
    let place = |(i, label): (usize, &&str)| {
        let spare = spare(label);
        let wider = if spare < 0 {
            -spare
        } else {
            // Each gives by its spare room; rounding carries over.
            let before = wanted.min(room) * passed / room.max(1);
            passed += spare;
            before - wanted.min(room) * passed / room.max(1)
        };
        let area = slot(i, labels.len(), y);
        let area = Rect { x: area.x + moved, w: area.w + wider, ..area };
        moved += wider;
        area
    };
    labels.iter().enumerate().map(place).collect()
}

/// The arrows of a browsing panel.
pub(super) fn panel_arrows(language: Language) -> Vec<Button<'static>> {
    let arrow = |(binding, area): (Binding, Rect)| plain_at(binding.key, language.text(binding.label), area);
    PANEL_ARROWS.into_iter().zip(PANEL_ARROW_CELLS).map(arrow).collect()
}

/// Four bindings in the arrows' cells: Up, Left, Down, Right.
pub(super) fn panel_pad(list: [Binding; 4], language: Language) -> [Button<'static>; 4] {
    let mut cells = PANEL_ARROW_CELLS.into_iter();
    list.map(|binding| plain_at(binding.key, language.text(binding.label), cells.next().unwrap_or(PANEL_SLOTS[0])))
}

/// The buttons under a list, sized by what they hold.
pub(super) fn actions(list: &[Command]) -> Vec<Button<'static>> {
    let list = &list[..list.len().min(ACTIONS)];
    let n = list.len() as i32;
    let room = CARD_WIDTH - BUTTON_GAP * (n - 1);
    let mut widths: Vec<i32> = list.iter().map(|command| Text::Value.width(&command.label)).collect();
    let fixed: i32 = list.iter().map(|command| button::width(command.key, "") + ACTION_PADDING).sum();
    squeeze(&mut widths, room - fixed);
    let labels: Vec<String> = list
        .iter()
        .zip(&widths)
        .map(|(command, w)| clip(Text::Value, &command.label, *w, Cut::End).into_owned())
        .collect();
    let spare = room
        - list
            .iter()
            .zip(&labels)
            .map(|(command, text)| button::width(command.key, text) + ACTION_PADDING)
            .sum::<i32>();
    let mut x = MARGIN;
    let place = |(i, (command, label)): (usize, (&Command, String))| {
        let w = button::width(command.key, &label) + ACTION_PADDING + spare / n + i32::from((i as i32) < spare % n);
        x += w + BUTTON_GAP;
        let area = rect(x - w - BUTTON_GAP, ACTIONS_TOP, w, ACTION_HEIGHT);
        Button::new(command.key, label, Look::Wide(Tint::Plain), area)
    };

    list.iter().zip(labels).enumerate().map(place).collect()
}
