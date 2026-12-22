//! What watching pages see where the console draws a secret.

use super::LOG_WINDOW;
use super::home_top::{ADDRESS_BASELINE, HOME_RIGHT, NAND_PIN_BASELINE, log_geometry, spaced};
use super::measure::{CARD_TEXT_LEFT, COLUMN_GAP, DOT_RADIUS};
use super::parts::{Rect, rect};
use super::pin_clock;
use super::writing::time_room;
use crate::canvas::Canvas;
use crate::font::Extent;
use crate::model::{Top, TopScreen};
use crate::text::Text;

/// Dots drawn across a covered console-only log line.
const LOG_COVER_DOTS: i32 = 6;
const LOG_COVER_INSET: i32 = 3;
const LOG_COVER_STEP: i32 = 7;
const LOG_DOT_RADIUS: i32 = 2;
/// Descender pixels below a log line's baseline.
const LOG_COVER_DESCENT: i32 = 3;

/// One secret's place on a screen, and what covers it.
struct Patch {
    area: Rect,
    /// The area's own pixels, kept as a canvas keeps them.
    patch: Canvas,
}

impl Patch {
    fn bytes(&self) -> usize {
        size_of_val(self.patch.pixels())
    }

    fn crosses(&self, x: usize) -> bool {
        i32::try_from(x).is_ok_and(|x| x >= self.area.x && x < self.area.right())
    }

    fn paint_column(&self, x: usize, column: &mut [u16]) {
        if !self.crosses(x) {
            return;
        }
        let (h, at) = (self.area.h as usize, (x as i32 - self.area.x) as usize);
        // Columns run upwards: the area's bottom row comes first.
        let Some(start) = column.len().checked_sub(self.area.bottom() as usize) else { return };
        let (Some(to), Some(from)) = (column.get_mut(start..start + h), self.patch.pixels().get(at * h..(at + 1) * h))
        else {
            return;
        };
        to.copy_from_slice(from);
    }
}

/// Every secret's place on a screen, and what covers each.
pub struct Cover {
    patches: Vec<Patch>,
}

/// Every pixel a PIN may ink at `right` and `baseline`.
fn pin_area(pin: &str, right: i32, baseline: i32) -> Option<Rect> {
    let face = Text::Title.face();
    let shown = spaced(pin);
    let alike = |digit: char| shown.chars().map(|ch| if ch.is_whitespace() { ch } else { digit }).collect::<String>();
    let inked = |text: String| {
        let x = right - face.width(&text);
        face.extent(&text).map(|ink| Extent {
            left: x + ink.left,
            top: baseline + ink.top,
            right: x + ink.right,
            bottom: baseline + ink.bottom,
        })
    };
    let reach = ('0'..='9').map(alike).chain([shown.clone()]).filter_map(inked).reduce(Extent::joined)?;
    Some(rect(reach.left, reach.top, reach.width(), reach.height()))
}

/// Dots covering `pin` ending at `right` on `baseline`.
fn pin_patch(canvas: &Canvas, pin: &str, right: i32, baseline: i32) -> Option<Patch> {
    let area = pin_area(pin, right, baseline)?;
    let (colors, face, text) = (canvas.palette, Text::Title.face(), spaced(pin));
    let mut patch = Canvas::new(area.w, area.h);
    patch.set_palette(colors);
    patch.clear(colors.panel);
    let mut pen = (right - face.width(&text) - area.x) * 16;
    for (placed, character) in face.advances(&text).zip(text.chars()) {
        if !character.is_whitespace() {
            patch.circle((pen + placed.advance / 2 + 8) / 16, area.h / 2, DOT_RADIUS, colors.text);
        }
        pen += placed.advance;
    }
    Some(Patch { area, patch })
}

/// Dots covering a console-only log line's text on `baseline`.
fn log_patch(canvas: &Canvas, has_time: bool, log_rect: Rect, baseline: i32) -> Patch {
    let colors = canvas.palette;
    let left = if has_time { CARD_TEXT_LEFT + time_room() } else { CARD_TEXT_LEFT };
    let right = log_rect.right() - COLUMN_GAP;
    let x = (left - 1).max(log_rect.x + 1);
    let end = (right + 2).min(log_rect.right() - 1);
    let y = (baseline - Text::Detail.face().ascent).max(log_rect.y + 1);
    let bottom = (baseline + LOG_COVER_DESCENT).min(log_rect.bottom() - 1);
    let area = rect(x, y, (end - x).max(1), (bottom - y).max(1));
    let mut patch = Canvas::new(area.w, area.h);
    patch.set_palette(colors);
    patch.clear(colors.panel);
    for i in 0..LOG_COVER_DOTS {
        patch.circle(LOG_COVER_INSET + i * LOG_COVER_STEP, area.h / 2, LOG_DOT_RADIUS, colors.muted_text);
    }
    Patch { area, patch }
}

/// Home's page PIN, NAND PIN and console-only log rows covered.
pub fn pin_cover(canvas: &Canvas, screen: &TopScreen) -> Option<Cover> {
    let Top::Home(home) = &screen.body else { return None };
    let mut patches = Vec::new();
    if let Some(pin) = &home.pin {
        // Each clock stays in sight; only the digits are covered.
        let right = pin_clock::digits_right(home.clock, HOME_RIGHT);
        patches.extend(pin_patch(canvas, pin, right, ADDRESS_BASELINE));
    }
    if let Some(nand_pin) = &home.nand_pin {
        let right = pin_clock::digits_right(home.nand_clock, HOME_RIGHT);
        patches.extend(pin_patch(canvas, nand_pin, right, NAND_PIN_BASELINE));
    }
    let (log_rect, baseline, rows) = log_geometry(home);
    for (i, line) in home.log[home.log.len().saturating_sub(rows)..].iter().enumerate() {
        if line.is_console_only {
            patches.push(log_patch(canvas, !line.time.is_empty(), log_rect, baseline + i as i32 * LOG_WINDOW.pitch));
        }
    }
    (!patches.is_empty()).then_some(Cover { patches })
}

impl Cover {
    /// The bytes its own pixels take.
    pub fn bytes(&self) -> usize {
        self.patches.iter().map(Patch::bytes).sum()
    }

    /// Whether it lies across column `x`.
    pub fn crosses(&self, x: usize) -> bool {
        self.patches.iter().any(|patch| patch.crosses(x))
    }

    /// Draws itself over `column`, column `x` of a screen.
    pub fn paint_column(&self, x: usize, column: &mut [u16]) {
        self.patches.iter().for_each(|patch| patch.paint_column(x, column));
    }

    /// Draws itself over `canvas`, the screen it was made from.
    pub fn draw(&self, canvas: &mut Canvas) {
        let h = canvas.h as usize;
        self.paint(canvas.pixels_mut(), h);
    }

    /// Draws itself over `pixels`, a screen `h` pixels high.
    pub fn paint(&self, pixels: &mut [u16], h: usize) {
        pixels.chunks_exact_mut(h).enumerate().for_each(|(x, column)| self.paint_column(x, column));
    }
}
