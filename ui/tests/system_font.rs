//! User-text faces borrow system glyphs; key-cap `TINY` keeps `?`.

use ui::Canvas;
use ui::font::{BORROWING, Face, Fallback, TINY, synthetic, system};
use ui::palette::DARK;
use ui::text::{Pen, Text};

const BASELINE: i32 = 24;

fn borrowed() {
    let _ = system::install(Box::new(synthetic::font()));
}

fn is_mark(face: &Face, character: char) -> bool {
    face.glyph(character).ch == face.glyph('?').ch
}

/// Inked pixels of `text` drawn in `face`.
fn inked(face: &'static Face, text: &str) -> usize {
    let mut canvas = Canvas::new(200, 40);
    canvas.clear(DARK.surface);
    canvas.text(Pen::new(face, DARK.text), 4, BASELINE, text);
    let blank = canvas.pixel(0, 0);
    canvas.pixels().iter().filter(|pixel| **pixel != blank).count()
}

#[test]
fn production_user_text_faces_borrow_missing_cjk_glyphs() {
    borrowed();
    for style in Text::ALL {
        let face = style.face();
        if style == Text::Tiny {
            assert_eq!(face.fallback, Fallback::Mark);
            assert!(is_mark(face, 'あ'), "key-cap face keeps its mark");
            continue;
        }
        assert_eq!(face.fallback, Fallback::System, "{style:?} should borrow from system font");
        let glyph = face.glyph('あ');
        assert_eq!(u32::from(glyph.ch), u32::from('あ'), "{style:?} ({} px)", face.size_px);
        assert_eq!(i32::from(glyph.advance), face.size_px * 16, "{style:?}: a full-width em");
        assert_eq!(face.width("漢字"), 2 * face.size_px, "{style:?}");
        assert!(is_mark(face, '한') && !is_mark(face, 'A'), "{style:?}");
        assert!(inked(face, "あ") > 0 && inked(face, "\u{3000}") == 0, "{style:?}");
    }
    assert!(is_mark(TINY, 'あ'));
}

#[test]
fn borrowed_glyphs_sit_on_the_baseline_within_the_line() {
    borrowed();
    for face in BORROWING {
        let reach = face.extent("あ漢ア").unwrap();
        assert!(reach.top >= -face.ascent && reach.bottom <= 0, "{} px: {reach:?}", face.size_px);
    }
}

#[test]
fn wrapped_lines_break_between_characters_but_not_before_a_closer() {
    borrowed();
    let face = BORROWING[1];
    let lines = face.wrap("あいうえお。かきく", 3 * face.size_px);
    assert_eq!(lines, ["あいう", "えお。", "かきく"]);
    assert_eq!(face.wrap("Save data 漢字", 1000), ["Save data 漢字"]);
}
