use super::*;
use crate::font::synthetic;

fn font() -> SystemFont {
    SystemFont::read(Box::new(synthetic::font())).unwrap()
}

/// The glyph the synthetic table gives `character`.
fn table_glyph(character: char) -> u16 {
    18 + (u32::from(character) % 10) as u16
}

/// Unpacks four-bit levels, high half first.
fn levels(decoded: &Decoded) -> Vec<u8> {
    let count = usize::from(decoded.glyph.w) * usize::from(decoded.glyph.h);
    decoded.pixels.iter().flat_map(|pair| [pair >> 4, pair & 0xF]).take(count).collect()
}

#[test]
fn at_the_font_s_own_size_a_glyph_keeps_its_pixels_and_place() {
    let decoded = font().glyph(i32::from(synthetic::EM), 'あ').unwrap();
    let glyph = decoded.glyph;
    assert_eq!((glyph.ch, glyph.w, glyph.h, glyph.left, glyph.top), (0x3042, 9, 9, 1, 9));
    assert_eq!(glyph.advance, u16::from(synthetic::EM) * 16);
    let index = table_glyph('あ');
    let expected: Vec<u8> = (1..10).flat_map(|y| (0..9).map(move |x| synthetic::level(index, x, y))).collect();
    assert_eq!(levels(&decoded), expected);
}

#[test]
fn a_larger_size_scales_the_glyph_about_the_pen_and_baseline() {
    let decoded = font().glyph(2 * i32::from(synthetic::EM), 'あ').unwrap();
    let glyph = decoded.glyph;
    assert_eq!((glyph.w, glyph.h, glyph.left, glyph.top), (18, 18, 2, 18));
    assert_eq!(glyph.advance, 2 * u16::from(synthetic::EM) * 16);
    // Each source pixel becomes a full two by two block.
    let small = levels(&font().glyph(i32::from(synthetic::EM), 'あ').unwrap());
    let large = levels(&decoded);
    assert!((0..18 * 18).all(|i| large[i] == small[(i / 18 / 2) * 9 + (i % 18) / 2]));
}

#[test]
fn the_em_space_is_blank_but_advances() {
    let decoded = font().glyph(13, '\u{3000}').unwrap();
    assert_eq!((decoded.glyph.w, decoded.glyph.h, decoded.pixels.len()), (0, 0, 0));
    assert_eq!(decoded.glyph.advance, 13 * 16);
}

#[test]
fn what_the_font_lacks_or_cannot_draw_is_nothing() {
    let font = font();
    assert!(font.glyph(13, '한').is_none() && font.glyph(13, synthetic::HOLE).is_none());
    assert!(font.glyph(13, '\u{1F600}').is_none() && font.glyph(-1, 'あ').is_none());
    assert!(font.glyph(300, 'あ').is_none(), "past a byte");
    assert!(font.glyph(255, 'あ').is_none(), "past the widest glyph drawn");
    assert!(font.has('あ') && font.has('个') && !font.has('汉'));
}

#[test]
fn a_glyph_is_decoded_once_then_kept() {
    let font = font();
    for _ in 0..3 {
        font.glyph(13, 'あ');
        font.glyph(13, '한');
    }
    assert_eq!(font.decodes(), 1);
    font.glyph(16, 'あ');
    assert_eq!(font.decodes(), 2);
}

#[test]
fn the_caches_stay_within_their_bytes() {
    assert_eq!(LOOKUP_SLOTS * size_of::<Slot>(), 4 * 1024);
    assert_eq!(GLYPH_CACHE_BYTES, 48 * 1024);
    let font = font();
    assert_eq!(font.held_bytes(), 0, "nothing is held before the first glyph");
    let ranges = [synthetic::DIRECT, synthetic::TABLE].into_iter().chain(synthetic::SCANNED);
    let characters: Vec<char> = ranges.flat_map(|(first, last)| first..=last).chain(synthetic::HAN.chars()).collect();
    for size in [11, 13, 16, 24, 32, 40, 48] {
        characters.iter().for_each(|character| _ = font.glyph(size, *character));
        assert!(font.held_bytes() <= GLYPH_CACHE_BYTES + LOOKUP_SLOTS * size_of::<Slot>());
    }
    let decodes = font.decodes();
    assert!(decodes > 1000, "{decodes} decodes");
    // The latest glyph is kept; the earliest went first.
    font.glyph(48, '漢');
    assert_eq!(font.decodes(), decodes);
    font.glyph(11, 'ア');
    assert_eq!(font.decodes(), decodes + 1);
}

#[test]
fn an_installed_font_answers_for_the_faces() {
    let summary = install(Box::new(synthetic::font())).unwrap();
    assert_eq!(installed(), Some(summary));
    assert_eq!((summary.cell_w, summary.cell_h, summary.sheets, summary.format), (10, 12, 2, Format::A4));
    assert!(has('あ') && !has('한'));
    assert!(glyph(13, 'あ').is_some());
    assert!(install(Box::new(Vec::new())).is_err());
    assert_eq!(installed(), Some(summary), "the first font stays");
}
