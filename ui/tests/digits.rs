//! Digits keep one width, so changing numbers hold still.

use ui::Canvas;
use ui::font::{BIG, BODY, BOLD, FINE, Face, LABEL, SMALL, TINY, TITLE};
use ui::palette::DARK;
use ui::text::Text;

const FACES: [&Face; 8] = [BIG, TITLE, BOLD, BODY, LABEL, SMALL, FINE, TINY];
const SIZE: (i32, i32) = (240, 40);
const BASELINE: i32 = 30;
const ANCHOR: i32 = 200;

/// `label` on a blank canvas, anchored right or centred.
fn drawn(text: Text, label: &str, is_centred: bool) -> (Canvas, i32) {
    let mut canvas = Canvas::new(SIZE.0, SIZE.1);
    canvas.clear(DARK.surface);
    let x = if is_centred {
        canvas.text_center(text.inked(DARK.text), SIZE.0 / 2, BASELINE, label)
    } else {
        canvas.text_right(text.inked(DARK.text), ANCHOR, BASELINE, label)
    };
    (canvas, x)
}

#[test]
fn every_digit_takes_the_widest_advance() {
    for face in FACES {
        let widest = ('0'..='9').map(|digit| face.glyph(digit).advance).max();
        assert!(('0'..='9').all(|digit| Some(face.glyph(digit).advance) == widest), "{} px", face.size_px);
    }
}

#[test]
fn a_time_starts_at_the_same_x_right_or_centred() {
    for text in Text::ALL {
        let face = text.face();
        for centred in [false, true] {
            let (ones, ones_x) = drawn(text, "13:11:11", centred);
            let (zeros, zeros_x) = drawn(text, "13:00:00", centred);
            assert_eq!(ones_x, zeros_x, "{} px, centred {centred}", face.size_px);
            // The hours and their colon are drawn alike.
            let same = (ones_x..ones_x + face.width("13:"))
                .all(|x| (0..SIZE.1).all(|y| ones.pixel(x, y) == zeros.pixel(x, y)));
            assert!(same, "{} px, centred {centred}", face.size_px);
        }
    }
}

#[test]
fn a_digit_inside_a_word_keeps_its_own_width() {
    for face in [BODY, LABEL, SMALL, BOLD, TITLE] {
        let one = |text: &str, at: usize| face.advances(text).nth(at).map(|placed| (placed.advance, placed.inset));
        let alone = one("1", 0).unwrap();
        let worded = one("a1d", 1).unwrap();
        assert!(worded.0 < alone.0 && worded.1 == 0, "1 in a word");
        // Numbers, times and versions stay steady.
        assert_eq!(one("21:", 1).unwrap(), alone);
        assert_eq!(one(".1.", 1).unwrap(), alone);
    }
}
