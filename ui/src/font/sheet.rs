//! Glyph sheets: where pixels are kept; one cell read out.

use super::cfnt::FontBytes;

// Read off files of this format; the console's may differ.
const LOW_NIBBLE_FIRST: bool = true;
const TOP_ROW_FIRST: bool = true;
/// Pixels sit in square tiles, the tiles row by row.
pub const TILE_SIDE: u32 = 8;
const TILE_PIXELS: u32 = TILE_SIDE * TILE_SIDE;
/// Bits of a pixel's place inside a tile, per axis.
const TILE_BITS: u32 = TILE_SIDE.trailing_zeros();

/// A sheet format's number in the GPU's list.
const GPU_A8: u16 = 8;
const GPU_A4: u16 = 11;
/// Alpha of a full four-bit level, in eight bits.
const NIBBLE_SCALE: u8 = 17;
const NIBBLE_MASK: u8 = 0xF;

/// Pixel `x`, `y`'s place in its tile: the Z curve.
pub fn within_tile(x: u32, y: u32) -> u32 {
    (0..TILE_BITS).fold(0, |place, bit| place | ((x >> bit) & 1) << (2 * bit) | ((y >> bit) & 1) << (2 * bit + 1))
}

/// Pixel `x`, `y`'s place in a `w` by `h` sheet.
pub fn stored_at(x: u32, y: u32, w: u32, h: u32) -> u32 {
    let row = if TOP_ROW_FIRST { y } else { h.saturating_sub(y + 1) };
    let tile = (row / TILE_SIDE) * (w / TILE_SIDE) + x / TILE_SIDE;
    tile * TILE_PIXELS + within_tile(x % TILE_SIDE, row % TILE_SIDE)
}

/// The alpha-only formats sheets come in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    A8,
    A4,
}

impl Format {
    /// The format of GPU number `number`; none for colour formats.
    pub fn of(number: u16) -> Option<Format> {
        match number {
            GPU_A8 => Some(Format::A8),
            GPU_A4 => Some(Format::A4),
            _ => None,
        }
    }

    pub fn bits(self) -> u32 {
        match self {
            Format::A8 => 8,
            Format::A4 => 4,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Format::A8 => "A8",
            Format::A4 => "A4",
        }
    }

    /// The alpha of the pixel at `place`, from its byte.
    fn alpha(self, byte: u8, place: u32) -> u8 {
        let is_low = (place % 2 == 0) == LOW_NIBBLE_FIRST;
        match self {
            Format::A8 => byte,
            Format::A4 if is_low => (byte & NIBBLE_MASK) * NIBBLE_SCALE,
            Format::A4 => (byte >> 4) * NIBBLE_SCALE,
        }
    }
}

/// The sheets' facts, checked when read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sheet {
    pub cell_w: u8,
    pub cell_h: u8,
    /// From a cell's top row down to its baseline.
    pub baseline: u8,
    /// Each sheet's size.
    pub bytes: u32,
    pub count: u16,
    pub format: Format,
    /// Cells across a sheet, and lines of them down it.
    pub per_row: u16,
    pub rows: u16,
    pub w: u16,
    pub h: u16,
    /// Where the first sheet starts.
    pub at: usize,
}

/// Where a glyph's cell lies.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cell {
    pub sheet: u32,
    pub x: u32,
    pub y: u32,
}

impl Sheet {
    /// Cells on every sheet together.
    pub fn cells(&self) -> u64 {
        u64::from(self.per_row) * u64::from(self.rows) * u64::from(self.count)
    }

    /// Glyph `index`'s cell, past a one-pixel gap on each side.
    pub fn cell(&self, index: u16) -> Option<Cell> {
        let per_sheet = u32::from(self.per_row) * u32::from(self.rows);
        let index = u32::from(index);
        let within = index.checked_rem(per_sheet)?;
        (u64::from(index) < self.cells()).then(|| Cell {
            sheet: index / per_sheet,
            x: within % u32::from(self.per_row) * (u32::from(self.cell_w) + 1) + 1,
            y: within / u32::from(self.per_row) * (u32::from(self.cell_h) + 1) + 1,
        })
    }

    /// The cell's first `w` columns as alpha, row by row.
    pub fn alpha(&self, bytes: &dyn FontBytes, cell: Cell, w: u32) -> Option<Vec<u8>> {
        let (sheet_w, sheet_h, h) = (u32::from(self.w), u32::from(self.h), u32::from(self.cell_h));
        let fits = cell.sheet < u32::from(self.count) && cell.x + w <= sheet_w && cell.y + h <= sheet_h;
        if !fits {
            return None;
        }
        let start = self.at.checked_add(usize::try_from(cell.sheet).ok()?.checked_mul(self.bytes as usize)?)?;
        let bits = self.format.bits();
        let mut pixels = Vec::with_capacity((w * h) as usize);
        // Two four-bit pixels share a byte: read it once.
        let mut last: Option<(usize, u8)> = None;
        for y in cell.y..cell.y + h {
            for x in cell.x..cell.x + w {
                let place = stored_at(x, y, sheet_w, sheet_h);
                let at = start.checked_add((place * bits / 8) as usize)?;
                let byte = match last {
                    Some((read, byte)) if read == at => byte,
                    _ => {
                        let mut one = [0];
                        bytes.read_at(at, &mut one).then_some(one[0])?
                    }
                };
                last = Some((at, byte));
                pixels.push(self.format.alpha(byte, place));
            }
        }
        Some(pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pixel_of_a_sheet_has_its_own_place() {
        let (w, h) = (24, 16);
        let mut places: Vec<u32> = (0..h).flat_map(|y| (0..w).map(move |x| stored_at(x, y, w, h))).collect();
        places.sort_unstable();
        assert_eq!(places, (0..w * h).collect::<Vec<_>>());
    }

    /// The layout read off the reference files, byte by byte.
    #[test]
    fn a_tile_keeps_its_pixels_as_the_reference_files_do() {
        assert_eq!(
            [(0, 0), (1, 0), (0, 1), (1, 1), (2, 0), (0, 2)].map(|(x, y)| within_tile(x, y)),
            [0, 1, 2, 3, 4, 8]
        );
        // The second tile of the top row follows the first.
        assert_eq!(stored_at(8, 0, 16, 16), TILE_PIXELS);
        assert_eq!(stored_at(0, 8, 16, 16), 2 * TILE_PIXELS);
        assert_eq!((Format::A4.alpha(0x2F, 0), Format::A4.alpha(0x2F, 1)), (255, 34));
    }

    #[test]
    fn a_cell_past_its_sheet_reads_as_nothing() {
        let sheet = Sheet {
            cell_w: 6,
            cell_h: 6,
            baseline: 5,
            bytes: 32,
            count: 1,
            format: Format::A4,
            per_row: 1,
            rows: 1,
            w: 8,
            h: 8,
            at: 0,
        };
        let bytes = vec![0x11; 32];
        assert_eq!(sheet.cell(1), None);
        let cell = sheet.cell(0).unwrap();
        assert_eq!(cell, Cell { sheet: 0, x: 1, y: 1 });
        assert_eq!(sheet.alpha(&bytes, cell, 6).map(|alpha| alpha.len()), Some(36));
        assert_eq!(sheet.alpha(&bytes, cell, 8), None);
        assert_eq!(sheet.alpha(&bytes[..8].to_vec(), cell, 6), None);
    }
}
