//! Pieces the two screens share.

use qrcodegen::{QrCode, QrCodeEcc};

use super::measure::HAIRLINE;
use crate::canvas::{Canvas, Edges, mix};
use crate::palette::Palette;

/// The darker strip under a raised face.
pub(super) const LOWER_EDGE: i32 = 2;
/// A label's shadow lies this far below it.
const SHADOW_DROP: i32 = 1;
/// Between the parallel lines of a face's diamond pattern.
const LATTICE_STEP: i32 = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub(super) const fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn has(self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    pub const fn right(self) -> i32 {
        self.x + self.w
    }

    pub const fn bottom(self) -> i32 {
        self.y + self.h
    }

    /// `by` pixels in from every side.
    pub const fn inset(self, by: i32) -> Rect {
        rect(self.x + by, self.y + by, self.w - 2 * by, self.h - 2 * by)
    }

    /// `by` pixels out past every side.
    pub const fn outset(self, by: i32) -> Rect {
        self.inset(-by)
    }

    /// Moved `by` pixels down.
    pub const fn lowered(self, by: i32) -> Rect {
        rect(self.x, self.y + by, self.w, self.h)
    }

    /// A raised face drawn here, above its lower edge.
    pub const fn face(self) -> Rect {
        rect(self.x, self.y, self.w, self.h - LOWER_EDGE)
    }
}

pub(super) fn part(done: u64, total: u64) -> f32 {
    if total == 0 { 0.0 } else { done.min(total) as f32 / total as f32 }
}

/// The used share of a store.
pub(super) fn used(free: u64, total: u64) -> f32 {
    if total == 0 { 0.0 } else { 1.0 - part(free, total) }
}

/// A rim's colours, and how far a face takes them.
#[derive(Clone, Copy)]
pub(super) struct Bevel {
    pub light: u32,
    pub shade: u32,
    pub share: u32,
}

impl Bevel {
    pub(super) fn button(colors: &Palette) -> Bevel {
        Bevel { light: colors.bevel_light, shade: colors.bevel_shade, share: colors.bevel_share }
    }

    pub(super) fn sheet(colors: &Palette) -> Bevel {
        Bevel { light: colors.sheet_light, shade: colors.sheet_shade, share: colors.sheet_rim_share }
    }
}

/// A bevelled face standing on a darker lower edge.
pub(super) fn raised(canvas: &mut Canvas, rect: Rect, radius: i32, fill: u32) {
    let (colors, face) = (canvas.palette, rect.face());
    let edge = mix(fill, colors.bevel_shade, colors.lower_edge_share);
    // The face hides the edge but for its lowest rows.
    let hidden = face.bottom() - radius;
    canvas.clipped(rect.x, hidden, rect.w, rect.bottom() - hidden, |canvas| {
        canvas.round_rect(rect.x, rect.y, rect.w, rect.h, radius, edge);
    });
    bevelled(canvas, face, radius, fill, Bevel::button(colors));
    // A theme without a pattern leaves the face plain.
    if colors.pattern_share > 0 {
        let ink = mix(fill, colors.bevel_shade, colors.pattern_share);
        lattice(canvas, face.inset(HAIRLINE), radius - HAIRLINE, ink);
    }
}

/// Diamonds over `inner`, centred, clear of its round corners.
fn lattice(canvas: &mut Canvas, inner: Rect, radius: i32, ink: u32) {
    let middle = inner.x + inner.w / 2;
    canvas.stipple(inner.x, inner.y, inner.w, inner.h, ink, |x, y| {
        let (along, down) = (x - middle, y - inner.y);
        let is_line = (along + down).rem_euclid(LATTICE_STEP) == 0 || (along - down).rem_euclid(LATTICE_STEP) == 0;
        is_line && is_inside(inner, radius, x, y)
    });
}

/// Whether pixel `x`, `y` lies inside the round corners.
fn is_inside(rect: Rect, radius: i32, x: i32, y: i32) -> bool {
    let (dx, dy) = ((x - rect.x).min(rect.right() - 1 - x), (y - rect.y).min(rect.bottom() - 1 - y));
    // Doubled, so the pixel's centre stays whole.
    let (cx, cy) = (2 * (radius - dx) - 1, 2 * (radius - dy) - 1);
    dx >= radius || dy >= radius || cx * cx + cy * cy <= (2 * radius - 1) * (2 * radius - 1)
}

/// A face with `bevel` round it.
pub(super) fn bevelled(canvas: &mut Canvas, rect: Rect, radius: i32, fill: u32, bevel: Bevel) {
    canvas.round_rect(rect.x, rect.y, rect.w, rect.h, radius, fill);
    // A theme without a bevel draws the fill alone.
    if bevel.share > 0 {
        let edge = |toward: u32| mix(fill, toward, bevel.share);
        let edges = Edges { light: edge(bevel.light), shade: edge(bevel.shade) };
        canvas.rim(rect.x, rect.y, rect.w, rect.h, radius, edges);
    }
}

/// Runs `put` a pixel lower, shaded, then in its ink.
pub(super) fn shadowed(canvas: &mut Canvas, (fill, ink): (u32, u32), put: impl Fn(&mut Canvas, u32, i32)) {
    let colors = canvas.palette;
    // A theme without a shadow draws the label alone.
    if colors.label_shadow_share > 0 {
        let shade = mix(fill, colors.bevel_shade, colors.label_shadow_share);
        canvas.shadow(|canvas| put(canvas, shade, SHADOW_DROP));
    }
    put(canvas, ink, 0);
}

/// Copies an `n` by `n` image; false on another size.
pub(super) fn blit(canvas: &mut Canvas, x: i32, y: i32, n: i32, pixels: &[u16]) -> bool {
    if pixels.len() != (n * n) as usize {
        return false;
    }
    canvas.blit(x, y, n, pixels);
    true
}

/// A code on a white square; `snug` trims the square.
pub(super) fn qr(canvas: &mut Canvas, rect: Rect, radius: i32, quiet: i32, link: &str, snug: bool) -> bool {
    let Ok(code) = QrCode::encode_text(link, QrCodeEcc::Medium) else { return false };
    let n = code.size();
    let room = rect.w.min(rect.h);
    let scale = room / (n + 2 * quiet);
    if scale < 1 {
        return false;
    }
    let colors = canvas.palette;
    let side = if snug { (n + 2 * quiet) * scale } else { room };
    canvas.round_rect(
        rect.x + (rect.w - side) / 2,
        rect.y + (rect.h - side) / 2,
        side,
        side,
        radius,
        colors.code_paper,
    );
    let (x, y) = (rect.x + (rect.w - n * scale) / 2, rect.y + (rect.h - n * scale) / 2);
    for my in 0..n {
        for mx in (0..n).filter(|mx| code.get_module(*mx, my)) {
            canvas.rect(x + mx * scale, y + my * scale, scale, scale, colors.code_ink);
        }
    }
    true
}
