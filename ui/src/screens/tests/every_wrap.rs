//! Every wrap's rows draw whole in the room they had.

use std::ptr;

use crate::canvas::{Canvas, record};
use crate::screens::header::wrapped;
use crate::screens::pager::wrap;
use crate::screens::prompt::{balanced, wrap_rows};
use crate::screens::properties::name_lines;
use crate::screens::setup;
use crate::screens::writing::put;
use crate::text::Text;

/// Its starts put a last glyph at other pen places.
const LEADS: &str = "Pale lantern moths drift home";
/// Room beside the row: only its end is cut.
const BESIDE: i32 = 8;
const FURTHEST: usize = 16;
const HEIGHT: i32 = 60;
const BASE: i32 = 40;

/// Each wrap by name: a text's rows in a room.
type Wrap = (&'static str, fn(Text, &str, i32) -> Vec<String>);

/// Rows of several words; a lone word may be wider.
fn joined(rows: Vec<String>) -> Vec<String> {
    rows.into_iter().filter(|row| row.contains(' ')).collect()
}

const WRAPS: [Wrap; 7] = [
    ("page", |style, text, room| wrap(text, style, room).into_iter().map(|(from, to)| text[from..to].into()).collect()),
    ("words", |style, text, room| joined(style.face().wrap(text, room))),
    ("setup", |style, text, room| joined(setup::rows(style, text, room))),
    ("question", |style, text, room| wrap_rows(style, text, room, 9)),
    ("halves", balanced),
    ("header", |style, text, room| wrapped(style, text, room, 2)),
    ("name", |style, text, room| if style == Text::Value { name_lines(text, room) } else { Vec::new() }),
];

/// Draws `row` from `room`'s left; returns what was lost.
fn lost(style: Text, row: &str, room: i32) -> Option<record::Clip> {
    let mut canvas = Canvas::new(BESIDE + room, HEIGHT);
    record::start();
    put(&mut canvas, style, BESIDE, BASE, room, row);
    record::finish().pop()
}

fn all_draw_whole(name: &'static str, rows: &[String], (style, room): (Text, i32)) {
    for row in rows {
        let lost = lost(style, row, room);
        assert!(lost.is_none(), "{name} {style:?} in {room}: {lost:?}");
    }
}

/// Each face once, by a text drawn in it.
fn faces() -> impl Iterator<Item = Text> {
    let is_first =
        |(at, style): &(usize, Text)| !Text::ALL[..*at].iter().any(|seen| ptr::eq(seen.face(), style.face()));
    Text::ALL.into_iter().enumerate().filter(is_first).map(|(_, style)| style)
}

/// The characters whose ink passes their advance furthest.
fn reaching(style: Text) -> Vec<char> {
    let past = |character: char| {
        let glyph = style.face().glyph(character);
        (i32::from(glyph.left) + i32::from(glyph.w)) * 16 - i32::from(glyph.advance)
    };
    let known = style.face().glyphs.iter().filter_map(|glyph| char::from_u32(glyph.ch.into()));
    let mut found: Vec<char> = known.filter(|character| past(*character) > 0).collect();
    found.sort_by_key(|character| -past(*character));
    found.truncate(FURTHEST);
    found
}

#[test]
fn rows_ending_in_the_furthest_reaching_glyphs_draw_whole() {
    for style in faces() {
        let reaching = reaching(style);
        assert_eq!(reaching.len(), FURTHEST, "{style:?}");
        for last in reaching {
            for (at, _) in LEADS.char_indices().skip(4).step_by(3) {
                let row = format!("{}{last}", &LEADS[..at]);
                // The room its advances fill, to the pixel.
                let advances: i32 = style.face().advances(&row).map(|placed| placed.advance).sum();
                let room = (advances + 15) / 16;
                for (name, wrap) in WRAPS {
                    all_draw_whole(name, &wrap(style, &format!("{row} il il il"), room), (style, room));
                }
            }
        }
    }
}

/// Digits among letters, as a checksum has them.
const SOLID: &str = "A11B17C711D1A11B17C711D1A11B17C711D1A11B17C711D1";

#[test]
fn rows_cut_between_a_digit_and_a_letter_draw_whole() {
    for style in faces() {
        for (room, from) in (80..140).step_by(7).flat_map(|room| (0..12).map(move |from| (room, from))) {
            for (name, wrap) in WRAPS {
                all_draw_whole(name, &wrap(style, &SOLID[from..], room), (style, room));
            }
        }
    }
}
