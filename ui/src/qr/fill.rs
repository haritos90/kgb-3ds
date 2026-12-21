//! Labels a connected region by filling it span by span.

use super::geometry::Point;
use super::threshold::{Cell, OFF};

/// Spans queued at most; a larger tangle is given up.
const STACK_SPANS: usize = 2048;

/// What a fill learned about its region.
#[derive(Clone, Copy, Debug, Default)]
pub struct Region {
    pub area: u32,
    pub sum_x: u64,
    pub sum_y: u64,
    pub left: u16,
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
    /// The stack held every span, so the region is whole.
    pub whole: bool,
    /// Already part of a finder pattern.
    pub taken: bool,
}

impl Region {
    /// The mean of its pixels' centres.
    pub fn centre(&self) -> Point {
        let area = f64::from(self.area.max(1));
        Point::new((self.sum_x as f64 / area + 0.5) as f32, (self.sum_y as f64 / area + 0.5) as f32)
    }

    pub fn width(&self) -> u16 {
        self.right - self.left + 1
    }

    pub fn height(&self) -> u16 {
        self.bottom - self.top + 1
    }
}

pub struct Filler {
    stack: Vec<(u16, u16)>,
}

/// A picture's map, row by row.
pub struct Map<'a> {
    pub cells: &'a mut [Cell],
    pub width: usize,
    pub height: usize,
}

impl Map<'_> {
    pub fn at(&self, x: usize, y: usize) -> Cell {
        if x < self.width && y < self.height { self.cells[y * self.width + x] } else { OFF }
    }
}

impl Filler {
    pub fn new() -> Filler {
        Filler { stack: Vec::with_capacity(STACK_SPANS) }
    }

    pub fn bytes(&self) -> usize {
        self.stack.capacity() * size_of::<(u16, u16)>()
    }

    /// Relabels the `from` region holding `seed` as `label`.
    pub fn fill(&mut self, map: &mut Map, seed: (usize, usize), from: Cell, label: Cell) -> Region {
        let width = map.width;
        let mut region = Region { left: u16::MAX, top: u16::MAX, whole: true, ..Region::default() };
        self.stack.clear();
        self.stack.push((seed.0 as u16, seed.1 as u16));
        while let Some((x, y)) = self.stack.pop() {
            let (x, y) = (usize::from(x), usize::from(y));
            let row = &mut map.cells[y * width..(y + 1) * width];
            if row[x] != from {
                continue;
            }
            let left = row[..x].iter().rposition(|cell| *cell != from).map_or(0, |at| at + 1);
            let right = row[x..].iter().position(|cell| *cell != from).map_or(width, |at| x + at) - 1;
            row[left..=right].fill(label);
            let length = (right - left + 1) as u64;
            region.area += length as u32;
            region.sum_x += (left + right) as u64 * length / 2;
            region.sum_y += y as u64 * length;
            region.left = region.left.min(left as u16);
            region.right = region.right.max(right as u16);
            region.top = region.top.min(y as u16);
            region.bottom = region.bottom.max(y as u16);
            let neighbours = [y.checked_sub(1), Some(y + 1).filter(|below| *below < map.height)];
            for next in neighbours.into_iter().flatten() {
                region.whole &= self.push_runs(&map.cells[next * width..(next + 1) * width], left, right, next, from);
            }
        }
        region
    }

    /// Pushes the start of each `from` run in `row[left..=right]`.
    fn push_runs(&mut self, row: &[Cell], left: usize, right: usize, y: usize, from: Cell) -> bool {
        let mut fits = true;
        let mut inside = false;
        for (x, cell) in row.iter().enumerate().take(right + 1).skip(left) {
            let starts = *cell == from && !inside;
            inside = *cell == from;
            if starts {
                if self.stack.len() < STACK_SPANS {
                    self.stack.push((x as u16, y as u16));
                } else {
                    fits = false;
                }
            }
        }
        fits
    }
}
