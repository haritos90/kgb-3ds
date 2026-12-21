//! A box filter: smaller pixels average the pixels they cover.

use std::ops::Range;

/// The source pixels each of `to` smaller pixels covers.
fn spans(from: usize, to: usize) -> Vec<Range<usize>> {
    (0..to).map(|at| (at * from / to)..(((at + 1) * from).div_ceil(to)).min(from)).collect()
}

/// RGB565 pixels made smaller; the spans are found once.
pub struct Shrink<'a> {
    source: &'a [u16],
    width: usize,
    columns: Vec<Range<usize>>,
    rows: Vec<Range<usize>>,
}

impl<'a> Shrink<'a> {
    /// `source`, `from` pixels wide and high, made `to` large.
    pub fn new(source: &'a [u16], from: (usize, usize), to: (usize, usize)) -> Shrink<'a> {
        Shrink { source, width: from.0, columns: spans(from.0, to.0), rows: spans(from.1, to.1) }
    }

    /// Fills `line` with smaller row `y`.
    pub fn row(&self, y: usize, line: &mut [u16]) {
        let rows = self.rows[y].clone();
        for (slot, columns) in line.iter_mut().zip(&self.columns) {
            let mut sum = [0u32; 3];
            for row in rows.clone() {
                for pixel in &self.source[row * self.width..][columns.clone()] {
                    let channels = [pixel >> 11 & 31, pixel >> 5 & 63, pixel & 31];
                    sum.iter_mut().zip(channels).for_each(|(total, channel)| *total += u32::from(channel));
                }
            }
            let count = (rows.len() * columns.len()) as u32;
            let [red, green, blue] = sum.map(|total| total / count);
            *slot = (red << 11 | green << 5 | blue) as u16;
        }
    }

    /// All rows, one after the other.
    pub fn pixels(&self) -> Vec<u16> {
        let mut pixels = vec![0; self.columns.len() * self.rows.len()];
        let width = self.columns.len().max(1);
        pixels.chunks_exact_mut(width).enumerate().for_each(|(y, line)| self.row(y, line));
        pixels
    }
}
