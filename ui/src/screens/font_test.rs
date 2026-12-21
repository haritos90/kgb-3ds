//! The font test: mixed lines through the console's font.

use super::card::panel;
use super::measure::{CARD_PADDING, TOP_CARD};
use crate::canvas::Canvas;
use crate::font::{BORROWING, Cut};
use crate::lang::Label;
use crate::text::{Pen, Text};

/// Kana, kanji and marks; full-width and half-width forms; Korean, Simplified.
const LINES: [&str; 3] =
    ["「ひらがな」と『カタカナ』、漢字。曜鬱", "Aa 123 Ａａ１２３！？ ｶﾀｶﾅ ーっゃ", "한국어 简体中文 个 汉字"];
/// Room for each size's caption, left of its lines.
const CAPTION_ROOM: i32 = 40;
const SIZE_GAP: i32 = 6;

/// Every line at each size names use, captioned with it.
pub(super) fn draw(canvas: &mut Canvas) {
    let ink = canvas.palette.text;
    panel(canvas, TOP_CARD);
    let (left, right) = (TOP_CARD.x + CARD_PADDING, TOP_CARD.right() - CARD_PADDING);
    let (lines_left, room) = (left + CAPTION_ROOM, right - left - CAPTION_ROOM);
    let mut top = TOP_CARD.y + CARD_PADDING;
    for face in BORROWING {
        let size = canvas.language.fill(Label::UnitPx, &[&face.size_px.to_string()]);
        canvas.text(Text::Caption, left, top + face.ascent, &size);
        for line in LINES {
            canvas.text(Pen::new(face, ink), lines_left, top + face.ascent, &face.fit(line, room, Cut::End));
            top += face.line;
        }
        top += SIZE_GAP;
    }
}
