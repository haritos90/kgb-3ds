//! The console's font container, read over any bytes.

use std::cmp::Ordering;
use std::fmt;

use super::sheet::{Format, Sheet, TILE_SIDE};

/// A font container's bytes, read a piece at a time.
pub trait FontBytes: Send + Sync {
    /// How many bytes it holds.
    fn size(&self) -> usize;

    /// Fills `out` from `at`; false past the end.
    fn read_at(&self, at: usize, out: &mut [u8]) -> bool;
}

impl FontBytes for Vec<u8> {
    fn size(&self) -> usize {
        self.len()
    }

    fn read_at(&self, at: usize, out: &mut [u8]) -> bool {
        let piece = at.checked_add(out.len()).and_then(|end| self.get(at..end));
        piece.inspect(|piece| out.copy_from_slice(piece)).is_some()
    }
}

/// A file's name, or the console's with its pointers fixed.
const MAGICS: [[u8; 4]; 2] = [*b"CFNT", *b"CFNU"];
/// Little-endian files only.
const BYTE_ORDER_MARK: u16 = 0xFEFF;
/// Every section opens with its name and size.
const SECTION_HEAD: usize = 8;
const INFO: [u8; 4] = *b"FINF";
const SHEETS: [u8; 4] = *b"TGLP";
const WIDTHS: [u8; 4] = *b"CWDH";
const MAP: [u8; 4] = *b"CMAP";
/// The header, and the fixed parts read whole.
const HEADER_BYTES: usize = 0x14;
const INFO_BYTES: usize = 0x20;
const SHEET_BYTES: usize = 0x18;
const WIDTH_HEAD_BYTES: usize = 8;
const MAP_HEAD_BYTES: usize = 12;
/// A width entry: left, glyph width, advance.
const WIDTH_ENTRY_BYTES: usize = 3;
/// A scan entry: code point, then glyph.
const SCAN_ENTRY_BYTES: usize = 4;
const TABLE_ENTRY_BYTES: usize = 2;
/// How a map finds glyphs, by its number.
const DIRECT: u16 = 0;
const TABLE: u16 = 1;
const SCAN: u16 = 2;
/// A map entry naming no glyph.
const NO_GLYPH: u16 = 0xFFFF;
/// Longer chains are refused, so a looping chain ends.
const MAX_MAPS: usize = 1024;
const MAX_WIDTH_BLOCKS: usize = 256;
/// Map entries are checked this many bytes at a time.
const READ_BYTES: usize = 1024;
/// The GPU's widest texture; larger sheets are refused.
const MAX_SHEET_SIDE: u16 = 1024;

/// A glyph's horizontal metrics, in the font's pixels.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Widths {
    /// From the pen to the cell's first column.
    pub left: i8,
    pub glyph_w: u8,
    pub advance: u8,
}

/// Widths of glyphs `first` to `last`, kept from `at`.
#[derive(Clone, Copy)]
struct WidthBlock {
    first: u16,
    last: u16,
    at: usize,
}

/// How a map turns a code point into a glyph.
#[derive(Clone, Copy)]
enum Mapping {
    /// Glyphs follow the code points, from glyph `first`.
    Direct { first: u16 },
    /// One glyph per code point, kept from `at`.
    Table { at: usize },
    /// Pairs of code point and glyph, kept from `at`.
    Scan { at: usize, count: u16, is_sorted: bool },
}

/// Code points `first` to `last` and how they find glyphs.
#[derive(Clone, Copy)]
struct Map {
    first: u16,
    last: u16,
    mapping: Mapping,
}

/// The part of a container that could not be trusted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    Header,
    Info,
    Sheets,
    Format(u16),
    Widths,
    Maps,
}

/// The part's own name, as the container spells it.
impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Header => f.write_str("CFNT"),
            Refusal::Info => f.write_str("FINF"),
            Refusal::Sheets => f.write_str("TGLP"),
            Refusal::Format(number) => write!(f, "sheetFmt={number}"),
            Refusal::Widths => f.write_str("CWDH"),
            Refusal::Maps => f.write_str("CMAP"),
        }
    }
}

/// A container's facts and indexes; pixels stay in its bytes.
pub struct Cfnt {
    pub sheet: Sheet,
    /// Characters its maps name.
    pub characters: u32,
    defaults: Widths,
    widths: Vec<WidthBlock>,
    maps: Vec<Map>,
}

/// Little-endian fields read in turn from one fixed piece.
struct Fields<const N: usize> {
    bytes: [u8; N],
    at: usize,
}

impl<const N: usize> Fields<N> {
    /// The piece at `at`; none past the end.
    fn read(bytes: &dyn FontBytes, at: usize) -> Option<Fields<N>> {
        let mut piece = [0; N];
        bytes.read_at(at, &mut piece).then_some(Fields { bytes: piece, at: 0 })
    }

    fn take<const M: usize>(&mut self) -> [u8; M] {
        let mut field = [0; M];
        if let Some(bytes) = self.bytes.get(self.at..self.at + M) {
            field.copy_from_slice(bytes);
        }
        self.at += M;
        field
    }

    fn skip(&mut self, count: usize) {
        self.at += count;
    }

    fn u8(&mut self) -> u8 {
        u8::from_le_bytes(self.take())
    }

    fn i8(&mut self) -> i8 {
        i8::from_le_bytes(self.take())
    }

    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }
}

/// Turns the container's pointers into checked places.
struct Places<'a> {
    bytes: &'a dyn FontBytes,
    /// Where pointers count from: zero, or an address in memory.
    base: u32,
}

impl Places<'_> {
    fn place(&self, pointer: u32) -> Option<usize> {
        usize::try_from(pointer.checked_sub(self.base)?).ok()
    }

    /// Where section `pointer`'s data starts, if it is a `name`.
    fn section(&self, pointer: u32, name: [u8; 4]) -> Option<usize> {
        let at = self.place(pointer)?;
        let mut found = [0; 4];
        (self.bytes.read_at(at.checked_sub(SECTION_HEAD)?, &mut found) && found == name).then_some(at)
    }
}

impl Cfnt {
    /// Reads and checks the facts and indexes; glyphs come later.
    pub fn read(bytes: &dyn FontBytes) -> Result<Cfnt, Refusal> {
        let mut header = Fields::<HEADER_BYTES>::read(bytes, 0).ok_or(Refusal::Header)?;
        let (magic, order, header_size) = (header.take::<4>(), header.u16(), usize::from(header.u16()));
        if !MAGICS.contains(&magic) || order != BYTE_ORDER_MARK || header_size < HEADER_BYTES {
            return Err(Refusal::Header);
        }
        let mut info = Fields::<INFO_BYTES>::read(bytes, header_size).ok_or(Refusal::Info)?;
        let (name, info_size) = (info.take::<4>(), info.u32() as usize);
        // The font's type, line feed and stand-in glyph go unused.
        info.skip(4);
        let defaults = Widths { left: info.i8(), glyph_w: info.u8(), advance: info.u8() };
        info.skip(1);
        let (sheets, widths, maps) = (info.u32(), info.u32(), info.u32());
        if name != INFO || info_size < INFO_BYTES {
            return Err(Refusal::Info);
        }
        // Sheet facts follow the info; their pointer gives the base.
        let sheets_at = header_size.checked_add(info_size).and_then(|at| at.checked_add(SECTION_HEAD));
        let base = sheets_at.and_then(|at| sheets.checked_sub(u32::try_from(at).ok()?)).ok_or(Refusal::Sheets)?;
        let places = Places { bytes, base };
        let sheet = read_sheet(&places, sheets)?;
        let widths = width_blocks(&places, widths)?;
        let (maps, characters) = read_maps(&places, maps)?;
        Ok(Cfnt { sheet, characters, defaults, widths, maps })
    }

    /// The glyph `code` maps to, if any map names it.
    pub fn glyph_index(&self, bytes: &dyn FontBytes, code: u16) -> Option<u16> {
        let named = |map: &Map| {
            let offset = code - map.first;
            let index = match map.mapping {
                Mapping::Direct { first } => first.checked_add(offset),
                Mapping::Table { at } => read_u16(bytes, at.checked_add(usize::from(offset) * TABLE_ENTRY_BYTES)?),
                Mapping::Scan { at, count, is_sorted } => scan(bytes, at, count, code, is_sorted),
            };
            index.filter(|index| *index != NO_GLYPH && u64::from(*index) < self.sheet.cells())
        };
        self.maps.iter().filter(|map| (map.first..=map.last).contains(&code)).find_map(named)
    }

    /// Glyph `index`'s widths: its block's, else the default.
    pub fn widths(&self, bytes: &dyn FontBytes, index: u16) -> Option<Widths> {
        let Some(block) = self.widths.iter().find(|block| (block.first..=block.last).contains(&index)) else {
            return Some(self.defaults);
        };
        let at = usize::from(index - block.first).checked_mul(WIDTH_ENTRY_BYTES)?.checked_add(block.at)?;
        let mut fields = Fields::<WIDTH_ENTRY_BYTES>::read(bytes, at)?;
        Some(Widths { left: fields.i8(), glyph_w: fields.u8(), advance: fields.u8() })
    }
}

/// The sheet facts, refused unless all sheets are present.
fn read_sheet(places: &Places, pointer: u32) -> Result<Sheet, Refusal> {
    let at = places.section(pointer, SHEETS).ok_or(Refusal::Sheets)?;
    let mut fields = Fields::<SHEET_BYTES>::read(places.bytes, at).ok_or(Refusal::Sheets)?;
    let (cell_w, cell_h, baseline) = (fields.u8(), fields.u8(), fields.u8());
    fields.skip(1);
    let (bytes, count, number) = (fields.u32(), fields.u16(), fields.u16());
    let (per_row, rows, w, h) = (fields.u16(), fields.u16(), fields.u16(), fields.u16());
    let format = Format::of(number).ok_or(Refusal::Format(number))?;
    let at = places.place(fields.u32()).ok_or(Refusal::Sheets)?;
    let sheet = Sheet { cell_w, cell_h, baseline, bytes, count, format, per_row, rows, w, h, at };
    let tile = TILE_SIDE as u16;
    let has_room = cell_w > 0 && cell_h > 0 && [count, per_row, rows, w, h].iter().all(|side| *side > 0);
    let is_tiled = w % tile == 0 && h % tile == 0 && w <= MAX_SHEET_SIDE && h <= MAX_SHEET_SIDE;
    let pixel_bytes = u64::from(w) * u64::from(h) * u64::from(format.bits()) / 8;
    let end = at as u64 + u64::from(bytes) * u64::from(count);
    let fits = u64::from(bytes) >= pixel_bytes && end <= places.bytes.size() as u64;
    (has_room && is_tiled && fits).then_some(sheet).ok_or(Refusal::Sheets)
}

/// The width chain; refused if it loops or runs out.
fn width_blocks(places: &Places, mut pointer: u32) -> Result<Vec<WidthBlock>, Refusal> {
    let mut blocks = Vec::new();
    while pointer != 0 {
        let at = places.section(pointer, WIDTHS).filter(|_| blocks.len() < MAX_WIDTH_BLOCKS);
        let at = at.ok_or(Refusal::Widths)?;
        let mut fields = Fields::<WIDTH_HEAD_BYTES>::read(places.bytes, at).ok_or(Refusal::Widths)?;
        let (first, last) = (fields.u16(), fields.u16());
        pointer = fields.u32();
        if first > last {
            return Err(Refusal::Widths);
        }
        blocks.push(WidthBlock { first, last, at: at + WIDTH_HEAD_BYTES });
    }
    Ok(blocks)
}

/// The map chain, and how many characters it names.
fn read_maps(places: &Places, mut pointer: u32) -> Result<(Vec<Map>, u32), Refusal> {
    let (mut maps, mut characters) = (Vec::new(), 0u32);
    while pointer != 0 {
        let at = places.section(pointer, MAP).filter(|_| maps.len() < MAX_MAPS).ok_or(Refusal::Maps)?;
        let mut fields = Fields::<MAP_HEAD_BYTES>::read(places.bytes, at).ok_or(Refusal::Maps)?;
        let (first, last, method) = (fields.u16(), fields.u16(), fields.u16());
        fields.skip(2);
        pointer = fields.u32();
        let span = last.checked_sub(first).ok_or(Refusal::Maps)?;
        let (mapping, named) = mapping(places.bytes, method, span, at + MAP_HEAD_BYTES).ok_or(Refusal::Maps)?;
        maps.push(Map { first, last, mapping });
        characters = characters.saturating_add(named);
    }
    Ok((maps, characters))
}

/// How a map finds glyphs, and the characters it names.
fn mapping(bytes: &dyn FontBytes, method: u16, span: u16, at: usize) -> Option<(Mapping, u32)> {
    let codes = usize::from(span) + 1;
    match method {
        DIRECT => Some((Mapping::Direct { first: read_u16(bytes, at)? }, codes as u32)),
        TABLE => {
            let mut named = 0;
            let is_read = each_entry::<TABLE_ENTRY_BYTES>(bytes, at, codes, |entry| {
                named += u32::from(u16::from_le_bytes(entry) != NO_GLYPH);
            });
            is_read.then_some((Mapping::Table { at }, named))
        }
        SCAN => {
            let (count, at) = (read_u16(bytes, at)?, at + TABLE_ENTRY_BYTES);
            let (mut previous, mut is_sorted) = (None, true);
            let is_read = each_entry::<SCAN_ENTRY_BYTES>(bytes, at, usize::from(count), |entry| {
                let code = u16::from_le_bytes([entry[0], entry[1]]);
                is_sorted &= previous.is_none_or(|before| before < code);
                previous = Some(code);
            });
            is_read.then_some((Mapping::Scan { at, count, is_sorted }, u32::from(count)))
        }
        _ => None,
    }
}

/// Hands `count` entries from `at` to `each`; false if cut.
fn each_entry<const N: usize>(bytes: &dyn FontBytes, at: usize, count: usize, mut each: impl FnMut([u8; N])) -> bool {
    let mut piece = [0; READ_BYTES];
    let mut done = 0;
    while done < count {
        let taken = (count - done).min(READ_BYTES / N);
        let start = done.checked_mul(N).and_then(|offset| offset.checked_add(at));
        let Some(part) = piece.get_mut(..taken * N) else { return false };
        if !start.is_some_and(|start| bytes.read_at(start, part)) {
            return false;
        }
        part.as_chunks::<N>().0.iter().copied().for_each(&mut each);
        done += taken;
    }
    true
}

fn read_u16(bytes: &dyn FontBytes, at: usize) -> Option<u16> {
    let mut field = [0; 2];
    bytes.read_at(at, &mut field).then(|| u16::from_le_bytes(field))
}

/// The glyph a scan pairs with `code`, halving when sorted.
fn scan(bytes: &dyn FontBytes, at: usize, count: u16, code: u16, is_sorted: bool) -> Option<u16> {
    let entry = |i: u16| {
        let mut fields = Fields::<SCAN_ENTRY_BYTES>::read(bytes, at.checked_add(usize::from(i) * SCAN_ENTRY_BYTES)?)?;
        Some((fields.u16(), fields.u16()))
    };
    if !is_sorted {
        return (0..count).filter_map(entry).find(|(key, _)| *key == code).map(|(_, glyph)| glyph);
    }
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = low + (high - low) / 2;
        let (key, glyph) = entry(middle)?;
        match key.cmp(&code) {
            Ordering::Less => low = middle + 1,
            Ordering::Greater => high = middle,
            Ordering::Equal => return Some(glyph),
        }
    }
    None
}

#[cfg(test)]
mod tests;
