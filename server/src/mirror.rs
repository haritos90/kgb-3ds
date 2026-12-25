//! Pictures for a watching page: changed column spans, run lengths.

mod answer;
mod decode;
#[cfg(test)]
mod tests;

pub use answer::{
    ConsoleOnly, Flags, HEADER_BYTES, Header, Marks, READOUT_BYTES, Readout, SCREEN_HEAD_BYTES, Slide, VERSION,
    Withheld, write_screen,
};
pub use decode::{Damage, Target, decode};

/// Unchanged pixels a span may hold before it ends.
pub const SPAN_GAP: usize = 8;
/// A span's start and length are bytes: columns this high.
pub const MOST_ROWS: usize = 256;
/// A span's column, start and length, before its coded pixels.
pub const SPAN_HEAD_BYTES: usize = 4;
/// What an answer's small parts gather into before they leave.
pub const GATHERED_BYTES: usize = 8 * 1024;
/// A control byte below 128 leads one more literals.
const MOST_LITERALS: usize = 128;
/// A run repeats a pixel 2 to 129 times.
const LEAST_RUN: usize = 2;
const MOST_RUN: usize = 129;
/// From 128 it repeats one pixel, its count plus this.
const RUN_BIAS: usize = 126;

/// A screen's size in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub w: usize,
    pub h: usize,
}

/// The top and touch screens, as the canvases are.
pub const TOP: Shape = Shape { w: 400, h: 240 };
pub const BOTTOM: Shape = Shape { w: 320, h: 240 };

impl Shape {
    pub const fn pixels(self) -> usize {
        self.w * self.h
    }

    /// Whether spans can name every pixel of `pixels`.
    fn holds(self, pixels: &[u16]) -> bool {
        (1..=MOST_ROWS).contains(&self.h) && self.w <= usize::from(u16::MAX) + 1 && pixels.len() == self.pixels()
    }
}

/// One screen's spans as coded: how many, and their bytes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Coded<'a> {
    pub spans: u32,
    pub bytes: &'a [u8],
}

/// One picture as the app made it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Picture<'a> {
    pub marks: Marks,
    /// Every screen not withheld comes whole.
    pub is_whole: bool,
    pub slide: Slide,
    pub console_only: ConsoleOnly,
    pub readout: Readout,
    /// The access number's era the canvases were drawn in.
    pub pin_era: u32,
    pub top: Coded<'a>,
    pub bottom: Coded<'a>,
}

/// The columns of `new` that differ from `old`, into `changed`.
#[optimize(speed)]
pub fn compare(shape: Shape, old: &[u16], new: &[u16], changed: &mut Vec<u16>) {
    changed.clear();
    if !shape.holds(old) || !shape.holds(new) {
        return;
    }
    let pairs = old.chunks_exact(shape.h).zip(new.chunks_exact(shape.h)).enumerate();
    changed.extend(pairs.filter(|(_, (was, now))| was != now).map(|(x, _)| x as u16));
}

/// Appends the spans of `columns` that changed; `old` takes them.
pub fn encode_changes(shape: Shape, old: &mut [u16], new: &[u16], columns: &[u16], out: &mut Vec<u8>) -> u32 {
    if !shape.holds(old) || !shape.holds(new) {
        return 0;
    }
    let h = shape.h;
    let columns = columns.iter().map(|x| usize::from(*x)).filter(|x| *x < shape.w);
    columns.map(|x| encode_column(x, &mut old[x * h..(x + 1) * h], &new[x * h..(x + 1) * h], out)).sum()
}

/// Appends the spans where column `x` changed; `was` takes them.
#[optimize(speed)]
pub fn encode_column(x: usize, was: &mut [u16], now: &[u16], out: &mut Vec<u8>) -> u32 {
    let h = if u16::try_from(x).is_ok() { was.len().min(now.len()).min(MOST_ROWS) } else { 0 };
    let (mut y, mut spans) = (0, 0);
    while y < h {
        if was[y] == now[y] {
            y += 1;
            continue;
        }
        let (start, mut last) = (y, y);
        while y < h && y - last <= SPAN_GAP {
            if was[y] != now[y] {
                last = y;
            }
            y += 1;
        }
        let end = last + 1;
        span(x, start, &now[start..end], out);
        was[start..end].copy_from_slice(&now[start..end]);
        spans += 1;
        y = end;
    }
    spans
}

/// Appends every column whole; gives the number of spans.
pub fn encode_whole(shape: Shape, pixels: &[u16], out: &mut Vec<u8>) -> u32 {
    if !shape.holds(pixels) {
        return 0;
    }
    pixels.chunks_exact(shape.h).enumerate().for_each(|(x, column)| span(x, 0, column, out));
    shape.w as u32
}

/// One span: where it lies, then its pixels coded.
#[optimize(speed)]
fn span(x: usize, start: usize, pixels: &[u16], out: &mut Vec<u8>) {
    out.extend_from_slice(&(x as u16).to_le_bytes());
    out.extend([start as u8, (pixels.len() - 1) as u8]);
    pack(pixels, out);
}

/// Codes `pixels` as runs and literals.
#[optimize(speed)]
fn pack(pixels: &[u16], out: &mut Vec<u8>) {
    let mut rest = pixels;
    while let Some(&first) = rest.first() {
        let run = rest.iter().take(MOST_RUN).take_while(|pixel| **pixel == first).count();
        let taken = if run >= LEAST_RUN {
            out.push((run + RUN_BIAS) as u8);
            out.extend_from_slice(&first.to_le_bytes());
            run
        } else {
            let literals = literal_length(rest);
            out.push((literals - 1) as u8);
            rest[..literals].iter().for_each(|pixel| out.extend_from_slice(&pixel.to_le_bytes()));
            literals
        };
        rest = &rest[taken..];
    }
}

/// Pixels before the next equal pair; one at least.
#[optimize(speed)]
fn literal_length(pixels: &[u16]) -> usize {
    let limit = pixels.len().min(MOST_LITERALS);
    (1..limit).find(|&at| pixels.get(at + 1) == Some(&pixels[at])).unwrap_or(limit)
}
