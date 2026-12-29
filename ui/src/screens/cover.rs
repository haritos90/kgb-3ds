//! What watching pages see where the console draws a secret.

use super::home_top::{PIN_TEXT, pin_at, spaced};
use super::measure::DOT_RADIUS;
use super::parts::{Rect, rect};
use crate::canvas::Canvas;
use crate::font::Extent;
use crate::model::{Top, TopScreen};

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

/// Every pixel a PIN may ink from `x` on `baseline`.
#[optimize(size)]
fn pin_area(pin: &str, (x, baseline): (i32, i32)) -> Option<Rect> {
    let face = PIN_TEXT.face();
    let shown = spaced(pin);
    let mut reach: Option<Extent> = None;
    let mut fold = |text: &str| {
        if let Some(ink) = face.extent(text) {
            let moved = Extent {
                left: x + ink.left,
                top: baseline + ink.top,
                right: x + ink.right,
                bottom: baseline + ink.bottom,
            };
            reach = Some(match reach {
                Some(acc) => acc.joined(moved),
                None => moved,
            });
        }
    };
    let mut buf = String::with_capacity(shown.len());
    for digit in '0'..='9' {
        buf.clear();
        for ch in shown.chars() {
            buf.push(if ch.is_whitespace() { ch } else { digit });
        }
        fold(&buf);
    }
    fold(&shown);
    let reach = reach?;
    Some(rect(reach.left, reach.top, reach.width(), reach.height()))
}

/// Dots covering `pin` where its digits start.
fn pin_patch(canvas: &Canvas, pin: &str, at: (i32, i32)) -> Option<Patch> {
    let area = pin_area(pin, at)?;
    let (colors, face, text) = (canvas.palette, PIN_TEXT.face(), spaced(pin));
    let mut patch = Canvas::new(area.w, area.h);
    patch.set_palette(colors);
    patch.clear(colors.panel);
    let mut pen = (at.0 - area.x) * 16;
    for (placed, character) in face.advances(&text).zip(text.chars()) {
        if !character.is_whitespace() {
            patch.circle((pen + placed.advance / 2 + 8) / 16, area.h / 2, DOT_RADIUS, colors.text);
        }
        pen += placed.advance;
    }
    Some(Patch { area, patch })
}

/// The server card's PIN and NAND PIN covered.
pub fn pin_cover(canvas: &Canvas, screen: &TopScreen) -> Option<Cover> {
    let Top::Home(home) = &screen.body else { return None };
    // Each clock stays in sight; only the digits are covered.
    let pins = [(&home.nand_pin, true), (&home.pin, false)];
    let patches: Vec<Patch> =
        pins.into_iter().filter_map(|(pin, is_nand)| pin_patch(canvas, pin.as_deref()?, pin_at(is_nand))).collect();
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
