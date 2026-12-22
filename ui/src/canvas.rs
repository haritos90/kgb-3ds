//! An RGB565 canvas: clipping, masks, text.

use std::mem;

use crate::lang::{Label, Language, Locale, Marks};
use crate::palette::{DARK, Palette};
use crate::text::{Pen, Style};

mod blend;
mod light;
#[cfg(not(target_os = "horizon"))]
pub mod record;

pub use blend::mix;
use blend::{Ink, Tint};
pub(crate) use blend::{pack, unpack};
use light::Light;

/// No light at all: where dimmed pixels tend.
const BLACK: u32 = 0;

/// Notes that `whole` was drawn as `shown`, for host tests.
#[cfg(not(target_os = "horizon"))]
pub(crate) use record::shortened as note_shortened;
#[cfg(target_os = "horizon")]
#[inline]
pub(crate) fn note_shortened(_: &str, _: &str) {}

/// Notes a text left out for want of room.
#[cfg(not(target_os = "horizon"))]
pub(crate) use record::dropped as note_dropped;
#[cfg(target_os = "horizon")]
#[inline]
pub(crate) fn note_dropped(_: &crate::font::Face, _: i32, _: i32, _: &str) {}

/// An RGB565 image in screen order: columns, each bottom up.
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    /// The colours the screens draw with.
    pub palette: &'static Palette,
    /// The language of every label drawn.
    pub language: Language,
    /// The marks of every number drawn.
    pub marks: Marks,
    pixels: Vec<u16>,
    /// Where drawing lands; the whole canvas unless clipped.
    bounds: Bounds,
    /// Masks made once, such as icons, painted again.
    kept: Vec<Kept>,
    /// Room lent to the next spare mask.
    spare: Vec<u8>,
    /// What a key held alone lights.
    light: Light,
    /// Pixels drawn so far, counted on the host only.
    #[cfg(not(target_os = "horizon"))]
    written: u64,
}

/// A rim's two colours.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Edges {
    /// Along the top and the left.
    pub light: u32,
    /// Along the bottom and the right.
    pub shade: u32,
}

/// Edges of the area drawing may touch.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Bounds {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Bounds {
    fn has(self, x: i32, y: i32) -> bool {
        x >= self.left && y >= self.top && x < self.right && y < self.bottom
    }

    /// The part of an area inside these edges.
    fn meet(self, x: i32, y: i32, w: i32, h: i32) -> Bounds {
        Bounds {
            left: x.max(self.left),
            top: y.max(self.top),
            right: (x + w).min(self.right),
            bottom: (y + h).min(self.bottom),
        }
    }

    /// How many pixels lie inside.
    #[cfg(not(target_os = "horizon"))]
    fn area(self) -> u64 {
        ((self.right - self.left).max(0) * (self.bottom - self.top).max(0)) as u64
    }
}

/// Coverage of a small area, painted in one colour.
pub(crate) struct Mask {
    w: i32,
    h: i32,
    coverage: Vec<u8>,
}

impl Mask {
    pub fn new(w: i32, h: i32) -> Mask {
        Mask::reusing(Vec::new(), w, h)
    }

    /// An empty mask in `room`, grown as needed.
    fn reusing(mut room: Vec<u8>, w: i32, h: i32) -> Mask {
        room.clear();
        room.resize((w.max(0) * h.max(0)) as usize, 0);
        Mask { w, h, coverage: room }
    }

    pub fn w(&self) -> i32 {
        self.w
    }

    pub fn h(&self) -> i32 {
        self.h
    }

    /// Raises the coverage at `x`, `y` to at least `a`.
    pub fn raise(&mut self, x: i32, y: i32, coverage: u8) {
        let cell = &mut self.coverage[(y * self.w + x) as usize];
        *cell = (*cell).max(coverage);
    }

    pub fn paint(&self, canvas: &mut Canvas, x: i32, y: i32, ink: u32) {
        canvas.cover(x, y, self.w, &self.coverage, Ink::new(canvas.ink_for(ink)));
    }
}

/// What a kept mask was made from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Recipe {
    /// Static parts: their address and count name them.
    pub source: usize,
    pub parts: usize,
    pub size: i32,
    /// The bits of the stroke's width.
    pub stroke: u32,
}

struct Kept {
    recipe: Recipe,
    mask: Mask,
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Canvas {
        let bounds = Bounds { left: 0, top: 0, right: w, bottom: h };
        let pixels = vec![0; (w * h) as usize];
        Canvas {
            w,
            h,
            palette: &DARK,
            language: Language::DEFAULT,
            marks: Language::DEFAULT.marks(),
            pixels,
            bounds,
            kept: Vec::new(),
            spare: Vec::new(),
            light: Light::default(),
            #[cfg(not(target_os = "horizon"))]
            written: 0,
        }
    }

    /// Pixels drawn since the canvas was made.
    #[cfg(not(target_os = "horizon"))]
    pub fn written(&self) -> u64 {
        self.written
    }

    /// Counts `area`'s pixels as drawn.
    #[cfg(not(target_os = "horizon"))]
    fn wrote(&mut self, area: Bounds) {
        self.written += area.area();
    }

    #[cfg(target_os = "horizon")]
    #[inline]
    #[expect(clippy::unused_self, reason = "only the host counts pixels")]
    fn wrote(&mut self, _: Bounds) {}

    /// Whether `area` is the whole canvas.
    #[cfg(not(target_os = "horizon"))]
    fn is_whole(&self, area: Bounds) -> bool {
        area == Bounds { left: 0, top: 0, right: self.w, bottom: self.h }
    }

    /// Switches the colours of everything drawn next.
    pub fn set_palette(&mut self, palette: &'static Palette) {
        self.palette = palette;
    }

    /// Switches the language, with its own number marks.
    pub fn set_language(&mut self, language: Language) {
        self.set_locale(language.locale());
    }

    /// Switches the language and number marks of everything drawn next.
    pub fn set_locale(&mut self, locale: Locale) {
        (self.language, self.marks) = (locale.language, locale.marks);
    }

    /// The language and marks of everything drawn.
    pub fn locale(&self) -> Locale {
        Locale { language: self.language, marks: self.marks }
    }

    /// A label's text in the canvas's language.
    pub fn label(&self, label: Label) -> &'static str {
        self.language.text(label)
    }

    /// Where an inside pixel is stored.
    fn index(&self, x: i32, y: i32) -> usize {
        (x * self.h + self.h - 1 - y) as usize
    }

    pub fn pixel(&self, x: i32, y: i32) -> u16 {
        self.pixels[self.index(x, y)]
    }

    /// Every pixel, in the order a screen takes them.
    pub fn pixels(&self) -> &[u16] {
        &self.pixels
    }

    /// Every pixel, to paint a cover over.
    pub(crate) fn pixels_mut(&mut self) -> &mut [u16] {
        &mut self.pixels
    }

    /// Fills where drawing lands: the whole canvas unless clipped.
    pub fn clear(&mut self, color: u32) {
        let Bounds { left, top, right, bottom } = self.bounds;
        self.rect(left, top, right - left, bottom - top, color);
    }

    /// Runs `draw` with drawing kept inside the given area.
    pub fn clipped(&mut self, x: i32, y: i32, w: i32, h: i32, draw: impl FnOnce(&mut Canvas)) {
        let whole = self.bounds;
        self.bounds = whole.meet(x, y, w, h);
        draw(self);
        self.bounds = whole;
    }

    /// Moves an area's pixels up `by` rows, leaving stale ones.
    pub fn shift_up(&mut self, x: i32, y: i32, w: i32, h: i32, by: i32) {
        let (top, bottom) = (y.max(0), (y + h).min(self.h));
        let moved = by.unsigned_abs() as usize;
        if by == 0 || bottom - top <= by.abs() {
            return;
        }
        self.wrote(Bounds { left: x.max(0), top, right: (x + w).min(self.w), bottom });
        for xx in x.max(0)..(x + w).min(self.w) {
            let (lowest, highest) = (self.index(xx, bottom - 1), self.index(xx, top));
            let column = &mut self.pixels[lowest..=highest];
            // A column runs upwards: rising pixels move to later places.
            if by > 0 {
                column.copy_within(..column.len() - moved, moved);
            } else {
                column.copy_within(moved.., 0);
            }
        }
    }

    /// Runs `paint` on each clipped column, lowest row first.
    fn columns(&mut self, x: i32, y: i32, w: i32, h: i32, mut paint: impl FnMut(&mut [u16])) {
        let area = self.painted().meet(x, y, w, h);
        if area.bottom <= area.top {
            return;
        }
        self.wrote(area);
        for xx in area.left..area.right {
            let (from, to) = (self.index(xx, area.bottom - 1), self.index(xx, area.top));
            paint(&mut self.pixels[from..=to]);
        }
    }

    /// Runs `put` on each clipped pixel and its row-first index.
    fn transposed(&mut self, x: i32, y: i32, w: i32, h: i32, mut put: impl FnMut(&mut u16, usize)) {
        let area = self.painted().meet(x, y, w, h);
        if area.right <= area.left || area.bottom <= area.top {
            return;
        }
        self.wrote(area);
        for xx in area.left..area.right {
            let (from, to) = (self.index(xx, area.bottom - 1), self.index(xx, area.top));
            let first = ((area.top - y) * w + xx - x) as usize;
            // A column runs upwards, so its top row comes last.
            let column = self.pixels[from..=to].iter_mut().rev();
            column.zip((first..).step_by(w as usize)).for_each(|(pixel, i)| put(pixel, i));
        }
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let pixel = pack(color);
        self.columns(x, y, w, h, |column| column.fill(pixel));
    }

    /// Paints `color` on the area's pixels where `is_on` holds.
    pub fn stipple(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32, is_on: impl Fn(i32, i32) -> bool) {
        let (area, pixel) = (self.painted().meet(x, y, w, h), pack(color));
        if area.right <= area.left || area.bottom <= area.top {
            return;
        }
        self.wrote(area);
        for xx in area.left..area.right {
            for yy in (area.top..area.bottom).filter(|yy| is_on(xx, *yy)) {
                let at = self.index(xx, yy);
                self.pixels[at] = pixel;
            }
        }
    }

    /// Copies rows of pixels, clipped to the canvas.
    pub fn blit(&mut self, x: i32, y: i32, w: i32, rows: &[u16]) {
        let Some(h) = usize::try_from(w).ok().filter(|w| *w > 0).map(|w| rows.len().div_ceil(w)) else { return };
        self.transposed(x, y, w, h as i32, |pixel, i| {
            if let Some(source) = rows.get(i) {
                *pixel = *source;
            }
        });
    }

    /// Paints `ink` through `alpha`, rows `w` wide, at `x`, `y`.
    fn cover(&mut self, x: i32, y: i32, w: i32, alpha: &[u8], ink: Ink) {
        let Some(h) = usize::try_from(w).ok().filter(|w| *w > 0).map(|w| alpha.len() / w) else { return };
        self.transposed(x, y, w, h as i32, |pixel, i| {
            let coverage = alpha[i];
            if coverage != 0 {
                *pixel = ink.over(*pixel, u32::from(coverage));
            }
        });
    }

    /// Paints the mask of `recipe`, made once by `make`.
    pub(crate) fn paint_kept(&mut self, recipe: Recipe, x: i32, y: i32, ink: u32, make: impl FnOnce() -> Mask) {
        let mut kept = mem::take(&mut self.kept);
        let at = kept.iter().position(|entry| entry.recipe == recipe).unwrap_or_else(|| {
            kept.push(Kept { recipe, mask: make() });
            kept.len() - 1
        });
        kept[at].mask.paint(self, x, y, ink);
        self.kept = kept;
    }

    /// An empty mask in the canvas's spare room.
    pub(crate) fn spare_mask(&mut self, w: i32, h: i32) -> Mask {
        Mask::reusing(mem::take(&mut self.spare), w, h)
    }

    /// Keeps `mask`'s room for the next spare mask.
    pub(crate) fn give_back(&mut self, mask: Mask) {
        self.spare = mask.coverage;
    }

    pub fn blend(&mut self, x: i32, y: i32, color: u32, alpha: u32) {
        self.blend_ink(x, y, Ink::new(color), alpha);
    }

    fn blend_ink(&mut self, x: i32, y: i32, ink: Ink, alpha: u32) {
        if alpha == 0 || !self.painted().has(x, y) {
            return;
        }
        self.wrote(Bounds { left: x, top: y, right: x + 1, bottom: y + 1 });
        let i = self.index(x, y);
        self.pixels[i] = ink.over(self.pixels[i], alpha);
    }

    pub fn shade(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32, alpha: u32) {
        if alpha == 0 {
            return;
        }
        let tint = Tint::new(color, alpha);
        self.columns(x, y, w, h, |column| column.iter_mut().for_each(|pixel| *pixel = tint.over(*pixel)));
    }

    /// Darkens every pixel toward black by `share` of 255.
    pub fn dim(&mut self, share: u32) {
        let (w, h) = (self.w, self.h);
        self.shade(0, 0, w, h, BLACK, share);
    }

    /// A filled rectangle with smooth corners of `radius`.
    pub fn round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: u32) {
        let radius = radius.min(w / 2).min(h / 2).max(0);
        self.rect(x, y + radius, w, h - 2 * radius, color);
        self.rect(x + radius, y, w - 2 * radius, radius, color);
        self.rect(x + radius, y + h - radius, w - 2 * radius, radius, color);
        let (ink, rf) = (Ink::new(color), radius as f32);
        for dy in 0..radius {
            for dx in 0..radius {
                let (fx, fy) = (rf - dx as f32 - 0.5, rf - dy as f32 - 0.5);
                let cover = (rf + 0.5 - (fx * fx + fy * fy).sqrt()).clamp(0.0, 1.0);
                let alpha = (cover * 255.0) as u32;
                self.blend_ink(x + dx, y + dy, ink, alpha);
                self.blend_ink(x + w - 1 - dx, y + dy, ink, alpha);
                self.blend_ink(x + dx, y + h - 1 - dy, ink, alpha);
                self.blend_ink(x + w - 1 - dx, y + h - 1 - dy, ink, alpha);
            }
        }
    }

    /// A one pixel rim inside a rounded rectangle.
    pub fn rim(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, edges: Edges) {
        let Edges { light, shade } = edges;
        let radius = radius.min(w / 2).min(h / 2).max(0);
        self.rect(x + radius, y, w - 2 * radius, 1, light);
        self.rect(x, y + radius, 1, h - 2 * radius, light);
        self.rect(x + radius, y + h - 1, w - 2 * radius, 1, shade);
        self.rect(x + w - 1, y + radius, 1, h - 2 * radius, shade);
        let (lit, dim, rf) = (Ink::new(light), Ink::new(shade), radius as f32);
        for dy in 0..radius {
            for dx in 0..radius {
                let (fx, fy) = (rf - dx as f32 - 0.5, rf - dy as f32 - 0.5);
                let far = (fx * fx + fy * fy).sqrt();
                // Between the corner's arc and one pixel inside it.
                let cover = (rf + 0.5 - far).clamp(0.0, 1.0) - (rf - 0.5 - far).clamp(0.0, 1.0);
                let alpha = (cover * 255.0) as u32;
                self.blend_ink(x + dx, y + dy, lit, alpha);
                self.blend_ink(x + w - 1 - dx, y + h - 1 - dy, dim, alpha);
                // The other corners turn where their sides meet.
                self.blend_ink(x + w - 1 - dx, y + dy, if dy < dx { lit } else { dim }, alpha);
                self.blend_ink(x + dx, y + h - 1 - dy, if dx < dy { lit } else { dim }, alpha);
            }
        }
    }

    pub fn circle(&mut self, centre_x: i32, centre_y: i32, radius: i32, color: u32) {
        let (ink, rf) = (Ink::new(color), radius as f32);
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let distance = ((dx * dx + dy * dy) as f32).sqrt();
                let cover = (rf + 0.5 - distance).clamp(0.0, 1.0);
                self.blend_ink(centre_x + dx, centre_y + dy, ink, (cover * 255.0) as u32);
            }
        }
    }

    /// Draws `s` on baseline `y`; returns the end x.
    pub fn text(&mut self, style: impl Style, x: i32, y: i32, text: &str) -> i32 {
        self.write(style.pen(self.palette), x, y, text)
    }

    fn write(&mut self, pen: Pen, x: i32, y: i32, text: &str) -> i32 {
        let (face, ink) = (pen.face(), Ink::new(self.ink_for(pen.ink())));
        let mut pen = x * 16;
        for placed in face.advances(text) {
            let glyph = placed.glyph;
            let (gx, gy) = glyph.corner(pen + placed.inset, y);
            self.transposed(gx, gy, i32::from(glyph.w), i32::from(glyph.h), |pixel, i| {
                let alpha = placed.alpha(i);
                if alpha != 0 {
                    *pixel = ink.over(*pixel, u32::from(alpha));
                }
            });
            pen += placed.advance;
        }
        #[cfg(not(target_os = "horizon"))]
        record::drawn(self, face, x, y, text);
        (pen + 8) / 16
    }

    pub fn text_right(&mut self, style: impl Style, right: i32, y: i32, text: &str) -> i32 {
        let pen = style.pen(self.palette);
        let x = right - pen.face().width(text);
        self.write(pen, x, y, text);
        x
    }

    /// Draws `text` centred on `centre_x`; returns the start x.
    pub fn text_center(&mut self, style: impl Style, centre_x: i32, y: i32, text: &str) -> i32 {
        let pen = style.pen(self.palette);
        let x = centre_x - pen.face().width(text) / 2;
        self.write(pen, x, y, text);
        x
    }
}
