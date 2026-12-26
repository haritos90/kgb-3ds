//! The bundled faces; `text` picks one per kind of text.

mod breaks;
mod cfnt;
mod ink;
mod sheet;
#[cfg(not(target_os = "horizon"))]
pub mod synthetic;
pub mod system;

use std::sync::Arc;

pub(crate) use breaks::stays_with_previous;

use crate::canvas::note_shortened;

/// ASCII glyphs lead every face, found by position.
const ASCII_FIRST: u32 = 0x20;
const ASCII_LAST: u32 = 0x7E;
/// Alpha of a full four-bit level, in eight bits.
const NIBBLE_SCALE: u8 = 17;

#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    pub ch: u16,
    pub w: u8,
    pub h: u8,
    pub left: i8,
    /// Top edge above the baseline.
    pub top: i8,
    /// In 1/16 pixel; every digit has the widest digit's.
    pub advance: u16,
    /// Pen shift before drawing, in 1/16 pixel: centres a digit.
    pub inset: u8,
    /// Where its pixels start in the face's data.
    pub off: u32,
}

/// A character of text with its glyph and place.
pub struct Placed<'a> {
    pub glyph: Glyph,
    /// In 1/16 pixel.
    pub advance: i32,
    /// Pen shift before drawing, in 1/16 pixel.
    pub inset: i32,
    pixels: Pixels<'a>,
}

/// A glyph's pixels: a face's own, or the console font's.
enum Pixels<'a> {
    Baked(&'a [u8]),
    System(Arc<[u8]>),
}

impl Placed<'_> {
    /// Pixel `index`, row by row, as 8-bit alpha.
    pub fn alpha(&self, index: usize) -> u8 {
        let pixels = match &self.pixels {
            Pixels::Baked(pixels) => pixels,
            Pixels::System(pixels) => &pixels[..],
        };
        let pair = pixels.get(index / 2).copied().unwrap_or(0);
        (if index % 2 == 0 { pair >> 4 } else { pair & 0xF }) * NIBBLE_SCALE
    }
}

impl Glyph {
    /// Its top left with the pen `pen` sixteenths along.
    pub fn corner(&self, pen: i32, baseline: i32) -> (i32, i32) {
        ((pen + 8) / 16 + i32::from(self.left), baseline - i32::from(self.top))
    }

    /// Its advance and pen shift; digits beside letters stay narrow.
    fn placed(&self, is_beside_letter: bool) -> (i32, i32) {
        let (advance, inset) = (i32::from(self.advance), i32::from(self.inset));
        if is_beside_letter { (advance - 2 * inset, 0) } else { (advance, inset) }
    }

    /// Room its ink takes past the pen, in 1/16 pixel.
    fn reach(&self, inset: i32) -> i32 {
        // `corner` moves the pen right half a pixel at most.
        inset + (i32::from(self.left) + i32::from(self.w)) * 16 - 7
    }
}

/// A character's room in a wrapped row, in 1/16 pixel.
#[derive(Clone, Copy)]
pub struct Span {
    pub advance: i32,
    /// Its advance as a row's first.
    pub first: i32,
    /// Its room as a row's last, ink included.
    pub last: i32,
}

impl Span {
    /// The same wherever it stands, its ink inside.
    pub fn even(advance: i32) -> Span {
        Span { advance, first: advance, last: advance }
    }
}

/// How far glyphs reach from the pen and baseline.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Extent {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Extent {
    pub fn width(self) -> i32 {
        self.right - self.left
    }

    pub fn height(self) -> i32 {
        self.bottom - self.top
    }

    /// The smallest extent holding both.
    pub(crate) fn joined(self, other: Extent) -> Extent {
        Extent {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

/// Where a text wider than its room is cut.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cut {
    /// Its start kept, as a sentence's.
    End,
    /// Both ends kept, as a file name's.
    Middle,
}

/// Where a face finds the characters it lacks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fallback {
    /// Its `?`.
    Mark,
    /// The console's font, then its `?`.
    System,
}

pub struct Face {
    /// Nominal size in pixels.
    pub size_px: i32,
    pub ascent: i32,
    pub line: i32,
    pub data: &'static [u8],
    pub glyphs: &'static [Glyph],
    pub fallback: Fallback,
}

include!(concat!(env!("OUT_DIR"), "/faces.rs"));

/// Each character, and whether letters stand before and after.
fn beside_letters(text: &str) -> impl Iterator<Item = (char, (bool, bool))> + '_ {
    let mut chars = text.chars().peekable();
    let mut is_letter = chars.peek().is_some_and(|character| character.is_alphabetic());
    let mut before = false;
    std::iter::from_fn(move || {
        let character = chars.next()?;
        let after = chars.peek().is_some_and(|character| character.is_alphabetic());
        let beside = (before, after);
        (before, is_letter) = (is_letter, after);
        Some((character, beside))
    })
}

/// The faces by the names the label table gives them.
pub const BIG: &Face = &SEMIBOLD_24;
pub const TITLE: &Face = &SEMIBOLD_16;
pub const BOLD: &Face = &SEMIBOLD_13;
pub const BODY: &Face = &REGULAR_13;
/// The reader's sizes beside `SMALL` and `BODY`.
pub const READ_10: &Face = &REGULAR_10;
pub const READ_12: &Face = &REGULAR_12;
pub const READ_15: &Face = &REGULAR_15;
pub const READ_18: &Face = &REGULAR_18;
pub const READ_21: &Face = &REGULAR_21;
pub const LABEL: &Face = &SEMIBOLD_11;
pub const SMALL: &Face = &REGULAR_11;
pub const FINE: &Face = &SEMIBOLD_10;
pub const TINY: &Face = &SEMIBOLD_9;
/// `SMALL`, `BODY` and `TITLE`, used by the font test screen.
pub const BORROWING: [&Face; 3] = [SMALL, BODY, TITLE];

impl Face {
    pub fn glyph(&self, character: char) -> Glyph {
        self.look(character).0
    }

    /// `character`'s glyph and pixels, from wherever this face finds them.
    fn look(&self, character: char) -> (Glyph, Pixels<'_>) {
        let baked = |glyph: &Glyph| (*glyph, Pixels::Baked(self.data.get(glyph.off as usize..).unwrap_or_default()));
        if let Some(glyph) = self.find(character) {
            return baked(glyph);
        }
        let borrowed = (self.fallback == Fallback::System).then(|| system::glyph(self.size_px, character)).flatten();
        if let Some(decoded) = borrowed {
            return (decoded.glyph, Pixels::System(decoded.pixels));
        }
        baked(self.find('?').unwrap_or(&self.glyphs[0]))
    }

    fn find(&self, character: char) -> Option<&Glyph> {
        let code = character as u32;
        if (ASCII_FIRST..=ASCII_LAST).contains(&code) {
            return self.glyphs.get((code - ASCII_FIRST) as usize);
        }
        let ch = u16::try_from(code).ok()?;
        self.glyphs.binary_search_by_key(&ch, |glyph| glyph.ch).ok().map(|i| &self.glyphs[i])
    }

    /// Each character of `text` with its place.
    pub fn advances<'a>(&'a self, text: &'a str) -> impl Iterator<Item = Placed<'a>> + 'a {
        beside_letters(text).map(|(character, (before, after))| {
            let (glyph, pixels) = self.look(character);
            let (advance, inset) = glyph.placed(before || after);
            Placed { glyph, advance, inset, pixels }
        })
    }

    /// Each character of `text` as a wrap measures it.
    pub fn spans<'a>(&'a self, text: &'a str) -> impl Iterator<Item = Span> + 'a {
        beside_letters(text).map(|(character, (before, after))| {
            let glyph = self.glyph(character);
            // A row's edge takes the letter beyond it away.
            let (advance, inset) = glyph.placed(before);
            Span {
                advance: glyph.placed(before || after).0,
                first: glyph.placed(after).0,
                last: advance.max(glyph.reach(inset)),
            }
        })
    }

    /// Where the glyphs of `text` reach; none when nothing shows.
    pub fn extent(&self, text: &str) -> Option<Extent> {
        let mut pen = 0;
        let mut reach: Option<Extent> = None;
        for placed in self.advances(text) {
            let placed_glyph = placed.glyph;
            let (left, top) = placed_glyph.corner(pen + placed.inset, 0);
            let glyph =
                Extent { left, top, right: left + i32::from(placed_glyph.w), bottom: top + i32::from(placed_glyph.h) };
            if glyph.width() > 0 && glyph.height() > 0 {
                reach = Some(reach.map_or(glyph, |extent| extent.joined(glyph)));
            }
            pen += placed.advance;
        }
        reach
    }

    pub fn width(&self, text: &str) -> i32 {
        (self.advances(text).map(|placed| placed.advance).sum::<i32>() + 8) / 16
    }

    /// Whether `text` and its ink end within `max` pixels.
    pub fn holds(&self, text: &str, max: i32) -> bool {
        let mut pen = 0;
        self.advances(text).all(|placed| {
            let is_inside = pen + placed.glyph.reach(placed.inset) <= max * 16;
            pen += placed.advance;
            is_inside
        }) && (pen + 8) / 16 <= max
    }

    /// Shortens `text` to `max` pixels where `cut` says.
    pub fn fit(&self, text: &str, max: i32, cut: Cut) -> String {
        if self.holds(text, max) {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let widths: Vec<i32> = self.advances(text).map(|placed| placed.advance).collect();
        let room = max * 16 - i32::from(self.glyph('…').advance) - 8;
        let (mut head, mut tail) = (0, 0);
        let mut used = 0;
        while head + tail < chars.len() {
            let take_tail = cut == Cut::Middle && tail < head;
            let next = if take_tail { chars.len() - 1 - tail } else { head };
            let w = widths[next];
            if used + w > room {
                break;
            }
            used += w;
            if take_tail {
                tail += 1;
            } else {
                head += 1;
            }
        }
        let shown = |head: usize, tail: usize| -> String {
            chars[..head].iter().chain(&['…']).chain(&chars[chars.len() - tail..]).collect()
        };
        let mut out = shown(head, tail);
        // A digit cut from its letters widens.
        while head > 0 && !self.holds(&out, max) {
            if tail < head {
                head -= 1;
            } else {
                tail -= 1;
            }
            out = shown(head, tail);
        }
        note_shortened(text, &out);
        out
    }

    /// Breaks `text` into lines within `max`, a long word whole.
    pub fn wrap(&self, text: &str, max: i32) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        for piece in breaks::pieces(text) {
            let gap = if piece.is_spaced && !line.is_empty() { " " } else { "" };
            let candidate = format!("{line}{gap}{}", piece.text);
            if line.is_empty() || self.holds(&candidate, max) {
                line = candidate;
            } else {
                lines.push(std::mem::replace(&mut line, piece.text.to_string()));
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }
}
