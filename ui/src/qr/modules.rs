//! A square of modules, a bit each, to version 40.

use super::tables::MAX_SIDE;

const WORD_BITS: usize = 64;
const WORDS: usize = MAX_SIDE.div_ceil(WORD_BITS);

pub struct Modules {
    side: usize,
    rows: Vec<[u64; WORDS]>,
}

impl Modules {
    pub fn new() -> Modules {
        Modules { side: 0, rows: vec![[0; WORDS]; MAX_SIDE] }
    }

    /// Clears every module and sets the side, up to 177.
    pub fn reset(&mut self, side: usize) {
        self.side = side.min(MAX_SIDE);
        self.rows.iter_mut().for_each(|row| *row = [0; WORDS]);
    }

    pub fn bytes(&self) -> usize {
        self.rows.len() * size_of::<[u64; WORDS]>()
    }

    pub fn side(&self) -> usize {
        self.side
    }

    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        x < self.side && y < self.side && self.rows[y][x / WORD_BITS] >> (x % WORD_BITS) & 1 == 1
    }

    pub fn set(&mut self, x: usize, y: usize, dark: bool) {
        if x < self.side && y < self.side {
            let bit = 1 << (x % WORD_BITS);
            let word = &mut self.rows[y][x / WORD_BITS];
            *word = if dark { *word | bit } else { *word & !bit };
        }
    }

    /// Sets a rectangle of modules, clipped to the square.
    pub fn fill(&mut self, left: usize, top: usize, width: usize, height: usize) {
        (top..top + height).for_each(|y| (left..left + width).for_each(|x| self.set(x, y, true)));
    }

    /// Mirrors across the main diagonal.
    pub fn transpose(&mut self) {
        for y in 0..self.side {
            for x in y + 1..self.side {
                let (here, there) = (self.is_dark(x, y), self.is_dark(y, x));
                self.set(x, y, there);
                self.set(y, x, here);
            }
        }
    }
}
