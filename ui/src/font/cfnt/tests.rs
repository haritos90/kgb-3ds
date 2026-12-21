use super::*;
use crate::font::synthetic;
use crate::font::system::SystemFont;

/// Where the info names the width chain, then the maps.
const WIDTHS_POINTER: usize = 0x28;
const MAPS_POINTER: usize = 0x2C;
const SHEET_FORMAT: usize = 0x3C + 10;
/// Cells across a sheet, then lines of them.
const SHEET_GRID: usize = 0x3C + 12;

fn read(bytes: &[u8]) -> Result<Cfnt, Refusal> {
    Cfnt::read(&bytes.to_vec())
}

fn index(bytes: &[u8], character: char) -> Option<u16> {
    read(bytes).unwrap().glyph_index(&bytes.to_vec(), character as u16)
}

fn put_u32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn get_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// Every code point a test font might be asked for.
fn asked() -> impl Iterator<Item = char> {
    "\u{3000}\u{3011}ぁあ\u{3094}ゖァカヺ！～｡ﾟ个漢한汉Aé\u{FFFF}".chars()
}

/// Reads `bytes` and asks it everything, decoding at three sizes.
fn exercise(bytes: &[u8]) {
    let Ok(font) = SystemFont::read(Box::new(bytes.to_vec())) else { return };
    for character in asked() {
        font.has(character);
        [11, 13, 16, 255].iter().for_each(|size| _ = font.glyph(*size, character));
    }
}

#[test]
fn the_synthetic_font_reads_with_every_kind_of_map() {
    let bytes = synthetic::font();
    let font = read(&bytes).unwrap();
    assert_eq!((font.sheet.cell_w, font.sheet.cell_h, font.sheet.baseline), (10, 12, 10));
    assert_eq!((font.sheet.w, font.sheet.h, font.sheet.count, font.sheet.format), (64, 64, 2, Format::A4));
    assert_eq!(index(&bytes, '\u{3000}'), Some(0));
    assert_eq!(index(&bytes, '」'), Some(0x0D));
    assert_eq!(index(&bytes, 'あ'), Some(18 + 0x3042 % 10));
    assert_eq!(index(&bytes, synthetic::HOLE), None);
    assert!(index(&bytes, 'カ').is_some() && index(&bytes, '漢').is_some() && index(&bytes, 'ｱ').is_some());
    assert_eq!([index(&bytes, '한'), index(&bytes, '汉'), index(&bytes, 'A')], [None, None, None]);
    let table = u32::from(synthetic::TABLE.1) - u32::from(synthetic::TABLE.0);
    let scanned: u32 = synthetic::SCANNED.iter().map(|(first, last)| u32::from(*last) - u32::from(*first) + 1).sum();
    let han = synthetic::HAN.chars().count() as u32;
    assert_eq!(font.characters, 18 + table + scanned + han);
}

#[test]
fn widths_come_from_their_block_or_the_defaults() {
    let bytes = synthetic::font();
    let font = read(&bytes).unwrap();
    assert_eq!(font.widths(&bytes, 0), Some(Widths { left: 0, glyph_w: 0, advance: synthetic::EM }));
    assert_eq!(font.widths(&bytes, 25), Some(Widths { left: 1, glyph_w: 9, advance: synthetic::EM }));
    assert_eq!(font.widths(&bytes, 39), Some(Widths { left: 1, glyph_w: 9, advance: synthetic::EM }));
}

#[test]
fn pointers_counted_from_memory_read_as_from_a_file() {
    let (file, mapped) = (synthetic::font(), synthetic::font_at(0x1820_0000));
    let (from_file, from_memory) = (read(&file).unwrap(), read(&mapped).unwrap());
    assert_eq!(from_file.sheet, from_memory.sheet);
    for character in asked() {
        assert_eq!(index(&file, character), index(&mapped, character), "{character}");
    }
}

#[test]
fn every_cut_of_the_font_is_refused_or_read_without_harm() {
    let bytes = synthetic::font();
    let mut read_whole = 0;
    for len in 0..bytes.len() {
        let cut = &bytes[..len];
        if read(cut).is_ok() {
            read_whole += 1;
        }
        exercise(cut);
    }
    // Only the scan map's padding may go.
    assert!(read_whole <= 3, "{read_whole} cut fonts read");
}

#[test]
fn flipped_bytes_never_harm_the_reader() {
    let bytes = synthetic::font();
    let mut state: u32 = 0x9E37_79B9;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    for _ in 0..3000 {
        let mut changed = bytes.clone();
        for _ in 0..=next() % 4 {
            // Mostly facts and maps: the sheets' pixels are harmless.
            let at = if next() % 4 == 0 { next() as usize % 0x80 } else { next() as usize % changed.len() };
            changed[at] ^= 1 << (next() % 8);
        }
        exercise(&changed);
    }
}

#[test]
fn a_grid_past_every_sheet_draws_nothing() {
    let mut bytes = synthetic::font();
    bytes[SHEET_GRID..SHEET_GRID + 4].fill(0xFF);
    exercise(&bytes);
    let font = SystemFont::read(Box::new(bytes)).unwrap();
    assert!(font.glyph(13, 'あ').is_none());
}

#[test]
fn looping_chains_are_refused() {
    let mut bytes = synthetic::font();
    let first_map = get_u32(&bytes, MAPS_POINTER);
    put_u32(&mut bytes, first_map as usize + 8, first_map);
    assert_eq!(read(&bytes).err(), Some(Refusal::Maps));
    let mut bytes = synthetic::font();
    let first_block = get_u32(&bytes, WIDTHS_POINTER);
    put_u32(&mut bytes, first_block as usize + 4, first_block);
    assert_eq!(read(&bytes).err(), Some(Refusal::Widths));
}

#[test]
fn an_unsorted_scan_map_is_searched_in_full() {
    let mut bytes = synthetic::font();
    let mut map = get_u32(&bytes, MAPS_POINTER) as usize;
    while u16::from_le_bytes([bytes[map + 4], bytes[map + 5]]) != SCAN {
        map = get_u32(&bytes, map + 8) as usize;
    }
    let first = map + MAP_HEAD_BYTES + TABLE_ENTRY_BYTES;
    let (one, two) = (get_u32(&bytes, first), get_u32(&bytes, first + SCAN_ENTRY_BYTES));
    put_u32(&mut bytes, first, two);
    put_u32(&mut bytes, first + SCAN_ENTRY_BYTES, one);
    let glyph = |entry: u32| Some((entry >> 16) as u16);
    let code = |entry: u32| char::from_u32(entry & 0xFFFF).unwrap();
    assert_eq!((index(&bytes, code(one)), index(&bytes, code(two))), (glyph(one), glyph(two)));
}

#[test]
fn each_refusal_names_its_part() {
    let mut bytes = synthetic::font();
    bytes[3] = b'U';
    assert!(read(&bytes).is_ok(), "the console's fixed-up name");
    bytes[4] = 0xFE;
    assert_eq!(read(&bytes).err(), Some(Refusal::Header));
    let mut bytes = synthetic::font();
    bytes[SHEET_FORMAT] = 0;
    assert_eq!(read(&bytes).err().map(|refusal| refusal.to_string()), Some("sheetFmt=0".to_string()));
    let names = [Refusal::Header, Refusal::Info, Refusal::Sheets, Refusal::Widths, Refusal::Maps]
        .map(|refusal| refusal.to_string());
    assert_eq!(names, ["CFNT", "FINF", "TGLP", "CWDH", "CMAP"]);
}
