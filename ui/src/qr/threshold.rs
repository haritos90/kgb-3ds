//! Light or dark for each pixel, against its neighbourhood's mean.

/// A map pixel: off, on, or a region's label.
pub type Cell = u16;
pub const OFF: Cell = 0;
pub const ON: Cell = 1;
/// Blocks on each side of a block in its window.
const WINDOW_RADIUS: usize = 2;
/// A window whose darkest and lightest differ less is flat.
const MIN_RANGE: u8 = 20;
/// Block sides from 4 to 32 pixels.
const MIN_BLOCK_SHIFT: u32 = 2;
const MAX_BLOCK_SHIFT: u32 = 5;
/// Blocks along the shorter side, at most, below the largest.
const BLOCKS_ACROSS: usize = 40;

/// Which pixels count as a code's dark modules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Polarity {
    /// Dark modules on a light ground, as printed.
    #[default]
    DarkOnLight,
    /// Light modules on a dark ground, as some screens show.
    LightOnDark,
    /// Dark on light, then light on dark if nothing read.
    Either,
}

/// Per-block statistics and the level each block's pixels meet.
pub struct Levels {
    shift: u32,
    columns: usize,
    rows: usize,
    sums: Vec<u32>,
    lows: Vec<u8>,
    highs: Vec<u8>,
    thresholds: Vec<u8>,
    flat: Vec<bool>,
    spare: Vec<u32>,
    spare_low: Vec<u8>,
    spare_high: Vec<u8>,
}

/// The block side's shift for a picture's shorter side.
fn shift_for(shorter: usize) -> u32 {
    (MIN_BLOCK_SHIFT..MAX_BLOCK_SHIFT).find(|shift| shorter >> shift <= BLOCKS_ACROSS).unwrap_or(MAX_BLOCK_SHIFT)
}

/// The half-open range of `count` cells within `radius` of `at`.
fn window(at: usize, radius: usize, count: usize) -> std::ops::Range<usize> {
    at.saturating_sub(radius)..(at + radius + 1).min(count)
}

impl Levels {
    /// Room for any picture up to `width` by `height`.
    pub fn new(width: usize, height: usize) -> Levels {
        let most = (MIN_BLOCK_SHIFT..=MAX_BLOCK_SHIFT).map(|shift| {
            // The longest shorter side that still picks this block.
            let shorter = if shift == MAX_BLOCK_SHIFT { usize::MAX } else { ((BLOCKS_ACROSS + 1) << shift) - 1 };
            let count = |along: usize, other: usize| ((along >> shift) + 1) * ((other.min(shorter) >> shift) + 1);
            count(width, height).max(count(height, width))
        });
        let blocks = most.max().unwrap_or(1);
        Levels {
            shift: MIN_BLOCK_SHIFT,
            columns: 0,
            rows: 0,
            sums: vec![0; blocks],
            lows: vec![0; blocks],
            highs: vec![0; blocks],
            thresholds: vec![0; blocks],
            flat: vec![false; blocks],
            spare: vec![0; blocks],
            spare_low: vec![0; blocks],
            spare_high: vec![0; blocks],
        }
    }

    /// Bytes the statistics hold.
    pub fn bytes(&self) -> usize {
        self.sums.len() * (2 * size_of::<u32>() + 5)
    }

    /// Measures `pixels`, a picture of `width` by `height`.
    pub fn measure(&mut self, pixels: &[u8], width: usize, height: usize) {
        self.shift = shift_for(width.min(height));
        let side = 1 << self.shift;
        self.columns = width.div_ceil(side);
        self.rows = height.div_ceil(side);
        let blocks = self.columns * self.rows;
        self.sums[..blocks].fill(0);
        self.lows[..blocks].fill(u8::MAX);
        self.highs[..blocks].fill(0);
        for (y, row) in pixels.chunks_exact(width).take(height).enumerate() {
            let first = (y >> self.shift) * self.columns;
            for (column, part) in row.chunks(side).enumerate() {
                let at = first + column;
                let (sum, low, high) = part.iter().fold((0u32, u8::MAX, 0u8), |(sum, low, high), pixel| {
                    (sum + u32::from(*pixel), low.min(*pixel), high.max(*pixel))
                });
                self.sums[at] += sum;
                self.lows[at] = self.lows[at].min(low);
                self.highs[at] = self.highs[at].max(high);
            }
        }
        self.settle(width, height);
    }

    /// Sets each block's level from its window; fills flat blocks.
    fn settle(&mut self, width: usize, height: usize) {
        let (columns, rows, shift) = (self.columns, self.rows, self.shift);
        for row in 0..rows {
            for column in 0..columns {
                let at = row * columns + column;
                let across = window(column, WINDOW_RADIUS, columns);
                self.spare[at] = across.clone().map(|other| self.sums[row * columns + other]).sum();
                self.spare_low[at] = across.clone().map(|other| self.lows[row * columns + other]).min().unwrap_or(0);
                self.spare_high[at] = across.map(|other| self.highs[row * columns + other]).max().unwrap_or(0);
            }
        }
        for row in 0..rows {
            let down = window(row, WINDOW_RADIUS, rows);
            let tall = ((down.end << shift).min(height) - (down.start << shift)) as u32;
            for column in 0..columns {
                let at = row * columns + column;
                let across = window(column, WINDOW_RADIUS, columns);
                let wide = ((across.end << shift).min(width) - (across.start << shift)) as u32;
                let sum: u32 = down.clone().map(|other| self.spare[other * columns + column]).sum();
                let low = down.clone().map(|other| self.spare_low[other * columns + column]).min().unwrap_or(0);
                let high = down.clone().map(|other| self.spare_high[other * columns + column]).max().unwrap_or(0);
                self.thresholds[at] = (sum / (wide * tall).max(1)) as u8;
                self.flat[at] = high - low < MIN_RANGE;
            }
        }
        self.borrow_levels();
    }

    /// A flat block takes nearby edged blocks' mean level.
    fn borrow_levels(&mut self) {
        let (columns, rows) = (self.columns, self.rows);
        for row in 0..rows {
            for column in 0..columns {
                let at = row * columns + column;
                if !self.flat[at] {
                    continue;
                }
                let near = window(row, WINDOW_RADIUS, rows).flat_map(|other| {
                    window(column, WINDOW_RADIUS, columns).map(move |beside| other * columns + beside)
                });
                let edged = near.filter(|other| !self.flat[*other]);
                let (sum, count) = edged
                    .fold((0u32, 0u32), |(sum, count), other| (sum + u32::from(self.thresholds[other]), count + 1));
                self.spare[at] = sum.checked_div(count).unwrap_or(u32::MAX);
            }
        }
        for at in 0..columns * rows {
            if self.flat[at] && self.spare[at] != u32::MAX {
                self.thresholds[at] = self.spare[at] as u8;
                self.flat[at] = false;
            }
        }
    }

    /// The level a pixel inside the picture is set against.
    pub fn level_at(&self, x: usize, y: usize) -> u8 {
        self.thresholds[(y >> self.shift) * self.columns + (x >> self.shift)]
    }

    /// Writes on or off for each pixel into `map`.
    pub fn binarize(&self, pixels: &[u8], width: usize, height: usize, dark: bool, map: &mut [Cell]) {
        let side = 1 << self.shift;
        let rows = pixels.chunks_exact(width).zip(map.chunks_exact_mut(width)).take(height).enumerate();
        for (y, (row, out)) in rows {
            let first = (y >> self.shift) * self.columns;
            for (column, (part, cells)) in row.chunks(side).zip(out.chunks_mut(side)).enumerate() {
                let at = first + column;
                let level = self.thresholds[at];
                if self.flat[at] {
                    cells.fill(OFF);
                } else if dark {
                    part.iter().zip(cells.iter_mut()).for_each(|(pixel, cell)| *cell = Cell::from(*pixel < level));
                } else {
                    part.iter().zip(cells.iter_mut()).for_each(|(pixel, cell)| *cell = Cell::from(*pixel > level));
                }
            }
        }
    }
}
