//! Strokes with smooth edges: the icons and the speed line.

use super::measure::{MARK_SIDE, STROKE};
use crate::canvas::{Canvas, Mask, Recipe};

type Point = (f32, f32);

/// Icons are drawn on a grid this many units wide.
const GRID: i32 = 16;

impl Mask {
    /// Covers pixels within `half` of the outline `distance` measures.
    fn stroke(&mut self, low: Point, high: Point, half: f32, distance: impl Fn(f32, f32) -> f32) {
        let reach = half + 1.0;
        let (x0, x1) = (((low.0 - reach).floor() as i32).max(0), ((high.0 + reach).ceil() as i32).min(self.w()));
        let (y0, y1) = (((low.1 - reach).floor() as i32).max(0), ((high.1 + reach).ceil() as i32).min(self.h()));
        for y in y0..y1 {
            for x in x0..x1 {
                let cover = (half + 0.5 - distance(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                self.raise(x, y, (cover * 255.0) as u8);
            }
        }
    }

    /// A segment with round ends.
    pub fn line(&mut self, from: Point, to: Point, width: f32) {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let length = dx * dx + dy * dy;
        let (low, high) = ((from.0.min(to.0), from.1.min(to.1)), (from.0.max(to.0), from.1.max(to.1)));
        self.stroke(low, high, width / 2.0, |x, y| {
            let along =
                if length > 0.0 { (((x - from.0) * dx + (y - from.1) * dy) / length).clamp(0.0, 1.0) } else { 0.0 };
            let (ex, ey) = (x - from.0 - along * dx, y - from.1 - along * dy);
            (ex * ex + ey * ey).sqrt()
        });
    }

    pub fn ring(&mut self, centre: Point, radius: f32, width: f32) {
        self.stroke(
            (centre.0 - radius, centre.1 - radius),
            (centre.0 + radius, centre.1 + radius),
            width / 2.0,
            |x, y| (((x - centre.0) * (x - centre.0) + (y - centre.1) * (y - centre.1)).sqrt() - radius).abs(),
        );
    }

    /// The outline of a box with corners of `radius`.
    pub fn frame(&mut self, at: Point, size: Point, radius: f32, width: f32) {
        let (centre_x, centre_y) = (at.0 + size.0 / 2.0, at.1 + size.1 / 2.0);
        let (hx, hy) = (size.0 / 2.0 - radius, size.1 / 2.0 - radius);
        self.stroke(at, (at.0 + size.0, at.1 + size.1), width / 2.0, |x, y| {
            let (qx, qy) = ((x - centre_x).abs() - hx, (y - centre_y).abs() - hy);
            let outside = (qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)).sqrt();
            (outside + qx.max(qy).min(0.0) - radius).abs()
        });
    }
}

/// Icon parts on a 16 unit grid.
pub(super) enum Shape {
    Open(&'static [Point]),
    Closed(&'static [Point]),
    Ring(Point, f32),
    Frame(Point, Point, f32),
}

use Shape::{Closed, Frame, Open, Ring};

/// Two arrows: what comes in, and what goes out.
pub(super) const ARROWS: &[Shape] = &[
    Open(&[(5.0, 13.0), (5.0, 3.0)]),
    Open(&[(2.5, 5.5), (5.0, 3.0), (7.5, 5.5)]),
    Open(&[(11.0, 3.0), (11.0, 13.0)]),
    Open(&[(8.5, 10.5), (11.0, 13.0), (13.5, 10.5)]),
];
/// Each arrow alone, to move while jobs run.
pub(super) const ARROW_UP: &[Shape] = ARROWS.split_at(2).0;
pub(super) const ARROW_DOWN: &[Shape] = ARROWS.split_at(2).1;
pub(super) const TITLES: &[Shape] = &[
    Frame((2.5, 2.5), (4.5, 4.5), 1.0),
    Frame((9.0, 2.5), (4.5, 4.5), 1.0),
    Frame((2.5, 9.0), (4.5, 4.5), 1.0),
    Frame((9.0, 9.0), (4.5, 4.5), 1.0),
];
pub(super) const FOLDER: &[Shape] =
    &[Closed(&[(2.0, 4.5), (6.0, 4.5), (7.5, 6.0), (14.0, 6.0), (14.0, 12.5), (2.0, 12.5)])];
pub(super) const SYSTEM: &[Shape] = &[
    Open(&[(3.0, 5.0), (8.0, 5.0)]),
    Open(&[(13.0, 5.0)]),
    Open(&[(3.0, 11.0)]),
    Open(&[(8.0, 11.0), (13.0, 11.0)]),
    Ring((10.5, 5.0), 1.7),
    Ring((5.5, 11.0), 1.7),
];
/// A brew flask for the Homebrew tab.
pub(super) const HOMEBREW: &[Shape] = &[
    Open(&[(5.5, 3.2), (10.5, 3.2)]),
    Closed(&[(6.5, 3.2), (9.5, 3.2), (9.5, 6.5), (13.0, 12.3), (12.2, 13.5), (3.8, 13.5), (3.0, 12.3), (6.5, 6.5)]),
    Open(&[(4.8, 10.3), (11.2, 10.3)]),
];
/// A shopping bag.
pub(super) const STORE: &[Shape] = &[
    Closed(&[(3.0, 6.0), (13.0, 6.0), (12.0, 13.5), (4.0, 13.5)]),
    Open(&[(5.5, 6.0), (5.5, 4.0), (10.5, 4.0), (10.5, 6.0)]),
];
/// Two notes joined by a beam.
pub(super) const NOTES: &[Shape] =
    &[Ring((4.5, 12.0), 2.0), Ring((11.0, 10.5), 2.0), Open(&[(6.5, 12.0), (6.5, 4.0), (13.0, 2.5), (13.0, 10.5)])];
/// Two notes hopping on their feet while a song plays.
pub(super) const NOTES_DANCE: [&[Shape]; 8] = [
    &[Ring((4.5, 12.3), 2.0), Ring((11.0, 11.0), 2.0), Open(&[(6.5, 12.1), (5.9, 5.2), (12.4, 3.9), (13.0, 10.8)])],
    &[Ring((3.9, 9.5), 2.0), Ring((10.5, 11.4), 2.0), Open(&[(5.9, 9.9), (7.5, 2.5), (14.1, 4.4), (12.5, 11.8)])],
    &[Ring((4.4, 9.1), 2.0), Ring((11.0, 8.5), 2.0), Open(&[(6.4, 9.4), (7.4, 2.0), (14.0, 1.6), (13.0, 8.8)])],
    &[Ring((4.5, 10.7), 2.0), Ring((11.0, 10.3), 2.0), Open(&[(6.5, 10.8), (6.9, 3.2), (13.4, 2.8), (13.0, 10.4)])],
    &[Ring((4.6, 12.3), 2.0), Ring((11.1, 11.1), 2.0), Open(&[(6.6, 12.5), (7.2, 5.4), (13.7, 4.2), (13.1, 11.3)])],
    &[Ring((4.8, 12.0), 2.0), Ring((11.4, 8.5), 2.0), Open(&[(6.7, 11.6), (5.0, 4.2), (11.7, 1.1), (13.3, 8.1)])],
    &[Ring((4.3, 9.6), 2.0), Ring((10.9, 8.2), 2.0), Open(&[(6.3, 9.3), (5.3, 1.9), (11.9, 0.9), (12.9, 7.9)])],
    &[Ring((4.5, 11.4), 2.0), Ring((11.0, 9.5), 2.0), Open(&[(6.5, 11.3), (6.1, 3.6), (12.6, 1.7), (13.0, 9.4)])],
];
/// Three bars of a level meter: a song plays.
pub(super) const PLAYING: &[Shape] =
    &[Open(&[(3.5, 13.0), (3.5, 8.0)]), Open(&[(8.0, 13.0), (8.0, 3.0)]), Open(&[(12.5, 13.0), (12.5, 6.0)])];
/// Three meter bars dancing while a song plays.
pub(super) const PLAYING_DANCE: [&[Shape]; 8] = [
    &[Open(&[(3.5, 13.0), (3.5, 8.0)]), Open(&[(8.0, 13.0), (8.0, 3.0)]), Open(&[(12.5, 13.0), (12.5, 6.0)])],
    &[Open(&[(3.5, 13.0), (3.5, 5.0)]), Open(&[(8.0, 13.0), (8.0, 5.5)]), Open(&[(12.5, 13.0), (12.5, 3.5)])],
    &[Open(&[(3.5, 13.0), (3.5, 3.0)]), Open(&[(8.0, 13.0), (8.0, 9.0)]), Open(&[(12.5, 13.0), (12.5, 5.0)])],
    &[Open(&[(3.5, 13.0), (3.5, 6.5)]), Open(&[(8.0, 13.0), (8.0, 4.5)]), Open(&[(12.5, 13.0), (12.5, 9.5)])],
    &[Open(&[(3.5, 13.0), (3.5, 10.5)]), Open(&[(8.0, 13.0), (8.0, 2.5)]), Open(&[(12.5, 13.0), (12.5, 7.0)])],
    &[Open(&[(3.5, 13.0), (3.5, 7.0)]), Open(&[(8.0, 13.0), (8.0, 6.5)]), Open(&[(12.5, 13.0), (12.5, 3.0)])],
    &[Open(&[(3.5, 13.0), (3.5, 4.0)]), Open(&[(8.0, 13.0), (8.0, 10.0)]), Open(&[(12.5, 13.0), (12.5, 5.5)])],
    &[Open(&[(3.5, 13.0), (3.5, 9.5)]), Open(&[(8.0, 13.0), (8.0, 5.0)]), Open(&[(12.5, 13.0), (12.5, 8.5)])],
];
/// A five-point star for Favorites.
pub(super) const STAR: &[Shape] = &[Closed(&[
    (8.0, 2.0),
    (9.7, 6.1),
    (14.0, 6.5),
    (10.7, 9.5),
    (11.7, 13.8),
    (8.0, 11.4),
    (4.3, 13.8),
    (5.3, 9.5),
    (2.0, 6.5),
    (6.3, 6.1),
])];
/// Head and shoulders for an artist row.
pub(super) const ARTIST: &[Shape] =
    &[Ring((8.0, 5.2), 2.7), Open(&[(2.8, 13.5), (4.2, 10.6), (8.0, 9.8), (11.8, 10.6), (13.2, 13.5)])];
/// A disc with spindle hole for an album row.
pub(super) const ALBUM: &[Shape] = &[Ring((8.0, 8.0), 5.6), Ring((8.0, 8.0), 1.8)];
/// Three lines and a note head for a playlist row.
pub(super) const PLAYLIST: &[Shape] = &[
    Open(&[(2.5, 4.2), (13.5, 4.2)]),
    Open(&[(2.5, 8.0), (13.5, 8.0)]),
    Open(&[(2.5, 11.8), (9.2, 11.8)]),
    Ring((12.2, 11.8), 1.5),
];
/// A plus sign for creating a new playlist.
pub(super) const PLUS: &[Shape] = &[Open(&[(8.0, 3.0), (8.0, 13.0)]), Open(&[(3.0, 8.0), (13.0, 8.0)])];
pub(super) const FILE: &[Shape] = &[
    Closed(&[(4.0, 2.0), (9.0, 2.0), (12.0, 5.0), (12.0, 14.0), (4.0, 14.0)]),
    Open(&[(9.0, 2.0), (9.0, 5.0), (12.0, 5.0)]),
];
pub(super) const PACKAGE: &[Shape] = &[
    Closed(&[(2.5, 5.0), (8.0, 2.5), (13.5, 5.0), (13.5, 11.0), (8.0, 13.5), (2.5, 11.0)]),
    Open(&[(2.5, 5.0), (8.0, 7.5), (13.5, 5.0)]),
    Open(&[(8.0, 7.5), (8.0, 13.5)]),
];
pub(super) const ARCHIVE: &[Shape] = &[
    Closed(&[(3.0, 2.5), (13.0, 2.5), (13.0, 13.5), (3.0, 13.5)]),
    Open(&[(8.0, 2.5), (8.0, 4.0)]),
    Open(&[(8.0, 5.5), (8.0, 7.0)]),
    Open(&[(8.0, 8.5), (8.0, 10.0)]),
];
pub(super) const PICTURE: &[Shape] =
    &[Frame((2.5, 3.0), (11.0, 10.0), 1.5), Open(&[(2.5, 10.5), (6.0, 7.0), (8.5, 9.5), (10.0, 8.0), (13.5, 11.5)])];
/// A tick box's rim, and its check.
pub(super) const SEVERAL: &[Shape] =
    &[Open(&[(5.0, 2.5), (13.5, 2.5), (13.5, 11.5)]), Closed(&[(2.5, 5.0), (11.0, 5.0), (11.0, 13.5), (2.5, 13.5)])];
pub(super) const CARD: &[Shape] = &[
    Closed(&[(4.0, 2.5), (10.0, 2.5), (12.5, 5.0), (12.5, 13.5), (4.0, 13.5)]),
    Open(&[(6.5, 5.0), (6.5, 7.0)]),
    Open(&[(8.5, 5.0), (8.5, 7.0)]),
];
/// A cartridge with its label.
pub(super) const GAME_CARD: &[Shape] =
    &[Closed(&[(2.5, 3.0), (11.5, 3.0), (13.5, 5.0), (13.5, 13.0), (2.5, 13.0)]), Frame((5.0, 6.0), (6.0, 4.5), 1.0)];
pub(super) const BOX: &[Shape] = &[Frame((1.0, 1.0), (14.0, 14.0), 3.0)];
pub(super) const CHECK: &[Shape] = &[Open(&[(3.8, 6.7), (5.9, 8.8), (10.9, 3.9)])];
pub(super) const CROSS: &[Shape] = &[Open(&[(4.0, 4.0), (12.0, 12.0)]), Open(&[(12.0, 4.0), (4.0, 12.0)])];
pub(super) const SEARCH: &[Shape] = &[Ring((6.5, 6.5), 4.5), Open(&[(10.0, 10.0), (14.0, 14.0)])];
pub(super) const DASH: &[Shape] = &[Open(&[(5.0, 8.0), (11.0, 8.0)])];
pub(super) const NEXT: &[Shape] = &[Open(&[(6.0, 3.0), (11.0, 8.0), (6.0, 13.0)])];
pub(super) const BACK: &[Shape] = &[Open(&[(10.0, 3.0), (5.0, 8.0), (10.0, 13.0)])];
/// An arrow up, taller than a control's.
pub(super) const UPDATE: &[Shape] = &[Open(&[(8.0, 13.0), (8.0, 3.5)]), Open(&[(4.0, 7.5), (8.0, 3.5), (12.0, 7.5)])];
/// A bookmark.
pub(super) const LATER: &[Shape] = &[Closed(&[(4.0, 1.5), (12.0, 1.5), (12.0, 14.5), (8.0, 11.5), (4.0, 14.5)])];
pub(super) const UP: &[Shape] = &[Open(&[(4.0, 10.0), (8.0, 6.0), (12.0, 10.0)])];
pub(super) const DOWN: &[Shape] = &[Open(&[(4.0, 6.0), (8.0, 10.0), (12.0, 6.0)])];
pub(super) const PAD: &[Shape] = &[
    Frame((1.5, 4.5), (13.0, 7.0), 3.5),
    Open(&[(4.0, 8.0), (7.0, 8.0)]),
    Open(&[(5.5, 6.5), (5.5, 9.5)]),
    Open(&[(10.0, 7.2)]),
    Open(&[(12.0, 8.8)]),
];

/// The shapes at `size` pixels, in strokes `width` wide.
pub(super) fn drawn(shapes: &[Shape], size: i32, width: f32) -> Mask {
    let scale = size as f32 / GRID as f32;
    let mut mask = Mask::new(size, size);
    for shape in shapes {
        match *shape {
            Open(points) | Closed(points) => {
                let at = |i: usize| (points[i % points.len()].0 * scale, points[i % points.len()].1 * scale);
                let ends = if matches!(shape, Closed(_)) { points.len() } else { (points.len() - 1).max(1) };
                for i in 0..ends {
                    mask.line(at(i), at(i + 1), width);
                }
            }
            Ring(at, radius) => mask.ring((at.0 * scale, at.1 * scale), radius * scale, width),
            Frame(at, size, radius) => {
                mask.frame((at.0 * scale, at.1 * scale), (size.0 * scale, size.1 * scale), radius * scale, width);
            }
        }
    }
    mask
}

/// Paints the shapes at `size` pixels, made once per canvas.
pub(super) fn stamp(canvas: &mut Canvas, shapes: &'static [Shape], size: i32, width: f32, x: i32, y: i32, ink: u32) {
    let recipe = Recipe { source: shapes.as_ptr() as usize, parts: shapes.len(), size, stroke: width.to_bits() };
    canvas.paint_kept(recipe, x, y, ink, || drawn(shapes, size, width));
}

/// Draws an icon `size` pixels square at `x`, `y`.
pub(super) fn icon(canvas: &mut Canvas, shapes: &'static [Shape], x: i32, y: i32, size: i32, ink: u32) {
    stamp(canvas, shapes, size, STROKE * (size as f32 / GRID as f32), x, y, ink);
}

const RADIO_OFF: &[Shape] = &[Ring((8.0, 8.0), 5.25)];
const RADIO_ON: &[Shape] = &[Ring((8.0, 8.0), 6.75)];
const RADIO_DOT: &[Shape] = &[Ring((8.0, 8.0), 1.5)];
/// The dot fills its ring with a doubled stroke.
const RADIO_DOT_STROKE: f32 = 2.0 * STROKE;
/// The grid overhangs the mark this much each side.
const RADIO_OVERHANG: i32 = (GRID - MARK_SIDE) / 2;

/// A radio mark, mark sized, filled when `is_on`.
pub(super) fn radio(canvas: &mut Canvas, x: i32, y: i32, is_on: bool, ink: u32) {
    let (x, y) = (x - RADIO_OVERHANG, y - RADIO_OVERHANG);
    if is_on {
        stamp(canvas, RADIO_ON, GRID, STROKE, x, y, ink);
        stamp(canvas, RADIO_DOT, GRID, RADIO_DOT_STROKE, x, y, ink);
    } else {
        stamp(canvas, RADIO_OFF, GRID, STROKE, x, y, ink);
    }
}
