//! A small font in the console's format, for tests.

use super::sheet::stored_at;

/// Cells, their baseline, and the sheets that hold them.
const CELL_W: u8 = 10;
const CELL_H: u8 = 12;
const BASELINE: u8 = 10;
const SHEET_SIDE: u16 = 64;
const PER_ROW: u16 = 5;
const ROWS: u16 = 4;
const SHEETS: u16 = 2;
/// Two pixels a byte, as the A4 format keeps them.
const SHEET_BYTES: usize = SHEET_SIDE as usize * SHEET_SIDE as usize / 2;
const GPU_A4: u16 = 11;
const FULL_LEVEL: u8 = 15;
/// The full-width advance; the em space has it.
pub const EM: u8 = 12;
/// The table map's first glyph, then the scan map's.
const TABLE_GLYPHS: u16 = 18;
const SCAN_GLYPHS: u16 = 28;
pub const GLYPHS: u16 = 40;
/// Glyphs past this one take the default widths.
const LAST_WIDTH: u16 = 38;
/// Marks, brackets and spaces, mapped directly.
pub const DIRECT: (char, char) = ('\u{3000}', '\u{3011}');
/// Hiragana, mapped by a table with one hole.
pub const TABLE: (char, char) = ('\u{3041}', '\u{3096}');
pub const HOLE: char = '\u{3094}';
/// Katakana, full-width and half-width forms, and some Han.
pub const SCANNED: [(char, char); 3] = [('\u{30A1}', '\u{30FA}'), ('\u{FF01}', '\u{FF5D}'), ('\u{FF61}', '\u{FF9F}')];
pub const HAN: &str = "个中京体字文東漢";
/// Sheet facts follow the header, the info and a head.
const SHEET_FACTS_AT: usize = 0x3C;
const SHEETS_AT: usize = 0x80;
/// A section's name and size, before its data.
const HEAD: usize = 8;
/// Where a width block's link sits, and a map's.
const WIDTH_LINK: usize = 4;
const MAP_LINK: usize = 8;
const ALIGN: usize = 4;

/// The font with pointers counted from the file's start.
pub fn font() -> Vec<u8> {
    font_at(0)
}

/// The font with pointers counted from `base`, as in memory.
pub fn font_at(base: u32) -> Vec<u8> {
    let pointer = |at: usize| base + at as u32;
    let chains = [
        (b"CWDH", WIDTH_LINK, vec![widths(0, 20), widths(21, LAST_WIDTH)]),
        (b"CMAP", MAP_LINK, vec![map(DIRECT, 0, &0u16.to_le_bytes()), map(TABLE, 1, &table()), scan()]),
    ];
    let mut file = vec![0; SHEETS_AT];
    file.extend(sheets());
    let mut firsts = Vec::new();
    for (name, link, mut parts) in chains {
        let mut at = file.len();
        let starts: Vec<usize> = parts
            .iter()
            .map(|data| {
                let start = at + HEAD;
                at = start + data.len().next_multiple_of(ALIGN);
                start
            })
            .collect();
        for (i, data) in parts.iter_mut().enumerate() {
            let next = starts.get(i + 1).map_or(0, |start| pointer(*start));
            data[link..link + 4].copy_from_slice(&next.to_le_bytes());
        }
        firsts.push(pointer(starts[0]));
        for data in parts {
            file.extend(name);
            file.extend(((HEAD + data.len().next_multiple_of(ALIGN)) as u32).to_le_bytes());
            file.extend(&data);
            file.resize(file.len().next_multiple_of(ALIGN), 0);
        }
    }
    let mut head = header(file.len(), pointer(SHEET_FACTS_AT), firsts[0], firsts[1]);
    head.extend(sheet_facts(pointer(SHEETS_AT)));
    file[..head.len()].copy_from_slice(&head);
    file
}

/// The header and info, naming the sheets, widths and maps.
fn header(size: usize, sheets: u32, widths: u32, maps: u32) -> Vec<u8> {
    let mut bytes = b"CFNT".to_vec();
    bytes.extend(0xFEFFu16.to_le_bytes());
    bytes.extend(0x14u16.to_le_bytes());
    bytes.extend(0x0300_0000u32.to_le_bytes());
    bytes.extend((size as u32).to_le_bytes());
    bytes.extend(8u32.to_le_bytes());
    bytes.extend(b"FINF");
    bytes.extend(0x20u32.to_le_bytes());
    // Type, line feed, stand-in glyph, default widths, encoding.
    bytes.extend([1, CELL_H + 1, 0, 0, 1, CELL_W - 1, EM, 1]);
    [sheets, widths, maps].iter().for_each(|pointer| bytes.extend(pointer.to_le_bytes()));
    bytes.extend([CELL_H, CELL_W, BASELINE, 0]);
    bytes.extend(b"TGLP");
    bytes.extend(0x20u32.to_le_bytes());
    bytes
}

fn sheet_facts(sheets: u32) -> Vec<u8> {
    let mut bytes = vec![CELL_W, CELL_H, BASELINE, CELL_W];
    bytes.extend((SHEET_BYTES as u32).to_le_bytes());
    [SHEETS, GPU_A4, PER_ROW, ROWS, SHEET_SIDE, SHEET_SIDE].iter().for_each(|n| bytes.extend(n.to_le_bytes()));
    bytes.extend(sheets.to_le_bytes());
    bytes
}

/// Glyph `index`'s width; the em space has none.
pub fn glyph_w(index: u16) -> u8 {
    match index {
        0 => 0,
        1 | 2 => 4,
        _ => CELL_W - 1,
    }
}

/// Boxes on the baseline with a bar; odd ones stemmed.
pub fn level(index: u16, x: u8, y: u8) -> u8 {
    let w = glyph_w(index);
    let is_edge = x == 0 || x + 1 == w || y == 1 || y + 1 == BASELINE;
    let is_bar = y == 3 + (index % 5) as u8 || (index % 2 == 1 && x == w / 2);
    if x < w && (1..BASELINE).contains(&y) && (is_edge || is_bar) { FULL_LEVEL } else { 0 }
}

/// Every glyph in its cell, laid out as the console's.
fn sheets() -> Vec<u8> {
    let mut bytes = vec![0; usize::from(SHEETS) * SHEET_BYTES];
    let side = u32::from(SHEET_SIDE);
    for index in 0..GLYPHS {
        let (sheet, within) = (index / (PER_ROW * ROWS), index % (PER_ROW * ROWS));
        let left = u32::from(within % PER_ROW) * (u32::from(CELL_W) + 1) + 1;
        let top = u32::from(within / PER_ROW) * (u32::from(CELL_H) + 1) + 1;
        for (x, y) in (0..CELL_H).flat_map(|y| (0..CELL_W).map(move |x| (x, y))) {
            let place = stored_at(left + u32::from(x), top + u32::from(y), side, side) as usize;
            let byte = &mut bytes[usize::from(sheet) * SHEET_BYTES + place / 2];
            *byte |= level(index, x, y) << (4 * (place % 2));
        }
    }
    bytes
}

/// A width block for glyphs `first` to `last`, unlinked.
fn widths(first: u16, last: u16) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend(first.to_le_bytes());
    bytes.extend(last.to_le_bytes());
    bytes.extend([0; 4]);
    (first..=last).for_each(|index| bytes.extend([u8::from(index > 0), glyph_w(index), EM]));
    bytes
}

/// A map: its range and method, unlinked, then `rest`.
fn map((first, last): (char, char), method: u16, rest: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    [first as u16, last as u16, method, 0].iter().for_each(|n| bytes.extend(n.to_le_bytes()));
    bytes.extend([0; 4]);
    bytes.extend(rest);
    bytes
}

/// The table's glyphs: ten shapes in turn, and the hole.
fn table() -> Vec<u8> {
    let glyph = |code: u32| if code == HOLE as u32 { 0xFFFF } else { TABLE_GLYPHS + (code % 10) as u16 };
    (TABLE.0 as u32..=TABLE.1 as u32).flat_map(|code| glyph(code).to_le_bytes()).collect()
}

/// Every scanned code point, sorted, the last shapes in turn.
fn scan() -> Vec<u8> {
    let ranges = SCANNED.iter().flat_map(|&(first, last)| first..=last);
    let mut codes: Vec<char> = ranges.chain(HAN.chars()).collect();
    codes.sort_unstable();
    let mut rest = (codes.len() as u16).to_le_bytes().to_vec();
    for (i, code) in codes.iter().enumerate() {
        rest.extend((*code as u16).to_le_bytes());
        rest.extend((SCAN_GLYPHS + (i % usize::from(GLYPHS - SCAN_GLYPHS)) as u16).to_le_bytes());
    }
    let range = (codes.first().copied().unwrap_or_default(), codes.last().copied().unwrap_or_default());
    map(range, 2, &rest)
}
