//! A key cap: a button's name in an outlined pill.

use super::measure::HAIRLINE;
use super::parts::{Rect, rect, shadowed};
use super::writing::put_mid;
use crate::canvas::{Canvas, mix};
use crate::model::Key;
use crate::palette::Palette;
use crate::text::Text;

/// A cap's height, and from its edge to its label.
pub(super) const HEIGHT: i32 = 14;
pub(super) const GAP: i32 = 6;
/// A cap's width beyond its word, chord or letter.
const WORD_PADDING: i32 = 10;
const CHORD_PADDING: i32 = 8;
const LETTER_PADDING: i32 = 6;

/// The name a key's cap shows.
pub(super) fn label(key: Key) -> &'static str {
    match key {
        Key::A => "A",
        Key::B => "B",
        Key::X => "X",
        Key::Y => "Y",
        Key::L => "L",
        Key::R => "R",
        Key::Left => "←",
        Key::Right => "→",
        Key::Up => "↑",
        Key::Down => "↓",
        Key::Select => "SELECT",
        Key::Start => "START",
        Key::ZL => "ZL",
        Key::ZR => "ZR",
    }
}

/// Keys joined by `+`, such as `"L+R"` or `"ZL+ZR"`.
fn chord_label(keys: &[Key]) -> String {
    let mut out = String::new();
    for (i, key) in keys.iter().enumerate() {
        if i > 0 {
            out.push('+');
        }
        out.push_str(label(*key));
    }
    out
}

pub(super) fn width(key: Key) -> i32 {
    let label = label(key);
    // A word needs more room than a letter.
    let pad = if label.len() > 1 && label.is_ascii() { WORD_PADDING } else { LETTER_PADDING };
    (Text::Compact.width(label) + pad).max(HEIGHT)
}

/// Width of one pill holding `keys` joined with `+`.
pub(super) fn chord_width(keys: &[Key]) -> i32 {
    (Text::Compact.width(&chord_label(keys)) + CHORD_PADDING).max(HEIGHT)
}

/// A cap's fill and the letter on it.
#[derive(Clone, Copy)]
pub(super) struct Cap {
    pub fill: u32,
    pub letter: u32,
}

impl Cap {
    /// A face's mark: its ink, lettered in the face's fill.
    pub(super) fn on_face(colors: &Palette, fill: u32, ink: u32) -> Cap {
        Cap { fill: mix(fill, ink, colors.badge_share), letter: fill }
    }

    /// A face key's cap, moved toward the theme's own.
    pub(super) fn for_key(self, colors: &Palette, key: Key) -> Cap {
        let share = face_share(colors, key);
        Cap { fill: mix(self.fill, colors.face_key, share), letter: mix(self.letter, colors.on_face_key, share) }
    }

    /// Face-key colours when every key is a face key.
    pub(super) fn for_chord(self, colors: &Palette, keys: &[Key]) -> Cap {
        let is_face = !keys.is_empty() && keys.iter().all(|key| key.is_face());
        let share = if is_face { colors.face_key_share } else { 0 };
        Cap { fill: mix(self.fill, colors.face_key, share), letter: mix(self.letter, colors.on_face_key, share) }
    }

    pub(super) fn map(self, change: impl Fn(u32) -> u32) -> Cap {
        Cap { fill: change(self.fill), letter: change(self.letter) }
    }

    /// Its rim: the fill turned toward the letter.
    pub(super) fn rim(self, colors: &Palette) -> u32 {
        mix(self.fill, self.letter, colors.key_rim_share)
    }

    /// A held key's cap, as on a held face.
    fn lit(colors: &Palette) -> Cap {
        Cap { fill: colors.warning, letter: colors.on_warning }
    }
}

/// How far `key`'s cap takes the face keys' colours.
fn face_share(colors: &Palette, key: Key) -> u32 {
    if key.is_face() { colors.face_key_share } else { 0 }
}

/// A cap that answers `key`, lit while it is held.
pub(super) fn answering(canvas: &mut Canvas, x: i32, y: i32, key: Key, cap: Cap) -> i32 {
    let is_lit = canvas.lights(&[key], x, y, width(key), HEIGHT);
    draw(canvas, x, y, key, if is_lit { Cap::lit(canvas.palette) } else { cap })
}

/// An outlined key cap; returns its end.
pub(super) fn draw(canvas: &mut Canvas, x: i32, y: i32, key: Key, cap: Cap) -> i32 {
    let rect = outline(canvas, x, y, key, cap);
    put_mid(canvas, Text::Compact.inked(cap.letter), rect, label(key));
    rect.right()
}

/// One outlined pill holding `keys` joined with `+`.
pub(super) fn draw_chord(canvas: &mut Canvas, x: i32, y: i32, keys: &[Key], cap: Cap) -> i32 {
    let text = chord_label(keys);
    let rect = rect(x, y, (Text::Compact.width(&text) + CHORD_PADDING).max(HEIGHT), HEIGHT);
    pill(canvas, rect, cap);
    put_mid(canvas, Text::Compact.inked(cap.letter), rect, &text);
    rect.right()
}

/// A raised face's cap, letter shadowed; returns its end.
pub(super) fn raised(canvas: &mut Canvas, x: i32, y: i32, key: Key, cap: Cap) -> i32 {
    let rect = outline(canvas, x, y, key, cap);
    shadowed(canvas, (cap.fill, cap.letter), |canvas, ink, drop| {
        put_mid(canvas, Text::Compact.inked(ink), rect.lowered(drop), label(key));
    });
    rect.right()
}

/// A raised face's chord pill, label shadowed; returns its end.
pub(super) fn raised_chord(canvas: &mut Canvas, x: i32, y: i32, keys: &[Key], cap: Cap) -> i32 {
    let text = chord_label(keys);
    let rect = rect(x, y, (Text::Compact.width(&text) + CHORD_PADDING).max(HEIGHT), HEIGHT);
    pill(canvas, rect, cap);
    shadowed(canvas, (cap.fill, cap.letter), |canvas, ink, drop| {
        put_mid(canvas, Text::Compact.inked(ink), rect.lowered(drop), &text);
    });
    rect.right()
}

/// A cap's rim and fill; returns where it lies.
fn outline(canvas: &mut Canvas, x: i32, y: i32, key: Key, cap: Cap) -> Rect {
    let rect = rect(x, y, width(key), HEIGHT);
    pill(canvas, rect, cap);
    rect
}

/// A cap's rim and fill over `rect`, its ends round.
pub(super) fn pill(canvas: &mut Canvas, rect: Rect, cap: Cap) {
    let (radius, inner) = (rect.h / 2, rect.inset(HAIRLINE));
    canvas.round_rect(rect.x, rect.y, rect.w, rect.h, radius, cap.rim(canvas.palette));
    canvas.round_rect(inner.x, inner.y, inner.w, inner.h, radius - HAIRLINE, cap.fill);
}

#[cfg(test)]
mod tests {
    use super::super::measure::TIGHT_GAP;
    use super::*;
    use crate::palette::DARK;

    #[test]
    fn chord_pill_is_narrower_than_separate_caps() {
        for pair in [[Key::L, Key::R], [Key::X, Key::Y], [Key::ZL, Key::ZR]] {
            let separate = width(pair[0]) + TIGHT_GAP + width(pair[1]);
            let merged = chord_width(&pair);
            assert!(merged < separate, "{pair:?}: merged {merged} vs separate {separate}");
        }
    }

    #[test]
    fn chord_cap_colours_face_keys_only() {
        let colors = Palette { face_key_share: 255, ..DARK };
        let base = Cap { fill: colors.bar_key, letter: colors.text };
        let face = base.for_key(&colors, Key::X);
        let xy = base.for_chord(&colors, &[Key::X, Key::Y]);
        assert_ne!((xy.fill, xy.letter), (base.fill, base.letter));
        assert_eq!((xy.fill, xy.letter), (face.fill, face.letter));
        for keys in [&[Key::L, Key::R][..], &[Key::ZL, Key::ZR][..], &[Key::L, Key::X][..], &[][..]] {
            let cap = base.for_chord(&colors, keys);
            assert_eq!((cap.fill, cap.letter), (base.fill, base.letter), "{keys:?}");
        }
    }
}
