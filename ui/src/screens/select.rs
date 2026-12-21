//! What marks the cursor: rings, lit rows and bands.

use super::TOP;
use super::measure::{BUTTON_RADIUS, ROW_RADIUS};
use super::parts::Rect;
use crate::canvas::Canvas;
use crate::model::controls::CHOOSE;

/// The bar at a targeted row's left edge.
const TARGET_EDGE: i32 = 3;
/// Half the height of the pointer at a selected row.
const POINTER_HALF: i32 = 4;

/// The cursor's ring round a face: its width, when shown.
#[derive(Clone, Copy)]
pub(super) struct Ring {
    pub width: i32,
    pub is_on: bool,
}

impl Ring {
    /// The ring round `rect` from outside, and its radius.
    pub(super) fn around(self, rect: Rect, radius: i32) -> (Rect, i32) {
        if self.is_on { (rect.outset(self.width), radius + self.width) } else { (rect, radius) }
    }
}

/// Rings the inside of `rect`; returns the face and radius.
pub(super) fn ringed(canvas: &mut Canvas, rect: Rect, radius: i32, ring: Ring) -> (Rect, i32) {
    if !ring.is_on {
        return (rect, radius);
    }
    canvas.round_rect(rect.x, rect.y, rect.w, rect.h, radius, canvas.palette.cursor);
    (rect.inset(ring.width), radius - ring.width)
}

/// A face in `fill` inside any ring; returns the face.
pub(super) fn face(canvas: &mut Canvas, rect: Rect, radius: i32, ring: Ring, fill: u32) -> Rect {
    let (rect, radius) = ringed(canvas, rect, radius, ring);
    canvas.round_rect(rect.x, rect.y, rect.w, rect.h, radius, fill);
    rect
}

/// Whether the cursor's target in `rect` lights.
fn is_lit(canvas: &mut Canvas, rect: Rect) -> bool {
    canvas.lights(&[CHOOSE], rect.x, rect.y, rect.w, rect.h)
}

/// A small triangle pointing right from `x`, centred on `middle`.
fn pointer(canvas: &mut Canvas, x: i32, middle: i32, color: u32) {
    for i in 0..POINTER_HALF {
        canvas.rect(x, middle - POINTER_HALF + i, i + 1, 1, color);
        canvas.rect(x, middle + POINTER_HALF - 1 - i, i + 1, 1, color);
    }
}

/// Runs `draw` on a lit face, its text inked.
fn on_lit(canvas: &mut Canvas, draw: impl FnOnce(&mut Canvas)) {
    canvas.inked(canvas.palette.on_warning, draw);
}

/// A face the choosing key acts on, then its contents.
pub(super) fn target(
    canvas: &mut Canvas,
    (rect, radius): (Rect, i32),
    (ring, fill): (Ring, u32),
    is_open: bool,
    draw: impl FnOnce(&mut Canvas, Rect),
) {
    if ring.is_on && is_open && is_lit(canvas, rect) {
        let warning = canvas.palette.warning;
        let inner = face(canvas, rect, radius, Ring { is_on: false, ..ring }, warning).inset(ring.width);
        return on_lit(canvas, |canvas| draw(canvas, inner));
    }
    let inner = face(canvas, rect, radius, ring, fill);
    draw(canvas, inner);
}

/// A touch-screen row lit under the cursor.
#[derive(Clone, Copy)]
pub(super) enum Lit {
    /// A menu's row.
    Row,
    /// A value in a list over the page.
    Option,
}

/// A row under the cursor; a held key lights it.
pub(super) fn lit(
    canvas: &mut Canvas,
    (rect, lit): (Rect, Option<Lit>),
    is_open: bool,
    draw: impl FnOnce(&mut Canvas),
) {
    let colors = canvas.palette;
    let Some(lit) = lit else { return draw(canvas) };
    let (radius, fill) = match lit {
        Lit::Row => (ROW_RADIUS, colors.selected_row),
        Lit::Option => (BUTTON_RADIUS, colors.selected_option),
    };
    // A menu's row points; values over the page do not.
    let point = |canvas: &mut Canvas, color: u32| {
        if matches!(lit, Lit::Row) {
            pointer(canvas, rect.x, rect.y + rect.h / 2, color);
        }
    };
    if is_open && is_lit(canvas, rect) {
        canvas.round_rect(rect.x, rect.y, rect.w, rect.h, radius, colors.warning);
        point(canvas, colors.on_warning);
        return on_lit(canvas, draw);
    }
    canvas.round_rect(rect.x, rect.y, rect.w, rect.h, radius, fill);
    point(canvas, colors.chosen);
    canvas.selected(draw);
}

/// What lies under a top-screen row.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Band {
    /// The raised band of the selected row.
    Raised,
    /// The warning band of a targeted row, its edge marked.
    Tint,
}

/// A band `height` tall from `y`, then the row.
pub(super) fn band(canvas: &mut Canvas, (y, height): (i32, i32), band: Option<Band>, draw: impl FnOnce(&mut Canvas)) {
    let colors = canvas.palette;
    match band {
        // The raised row is the one the keys act on.
        Some(Band::Raised) if is_lit(canvas, Rect { x: 0, y, w: TOP.0, h: height }) => {
            canvas.rect(0, y, TOP.0, height, colors.warning);
            pointer(canvas, 0, y + height / 2, colors.on_warning);
            return on_lit(canvas, draw);
        }
        Some(Band::Raised) => {
            canvas.rect(0, y, TOP.0, height, colors.selected_band);
            pointer(canvas, 0, y + height / 2, colors.chosen);
            return canvas.selected(draw);
        }
        Some(Band::Tint) => {
            canvas.rect(0, y, TOP.0, height, colors.warning_band);
            canvas.rect(0, y, TARGET_EDGE, height, colors.target);
        }
        None => {}
    }
    draw(canvas);
}
