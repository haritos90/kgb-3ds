//! Text shortened, cut or left out, noted on the host.

use std::cell::RefCell;

use super::{Bounds, Canvas};
use crate::font::Face;

/// How a text lost part of itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Loss {
    /// Ended with an ellipsis, or emptied.
    Shortened,
    /// Glyphs past its area's side or off the screen.
    Cut,
    /// Left out for want of room.
    Dropped,
}

/// A text that lost part of itself, and where.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Clip {
    pub loss: Loss,
    /// What it should have shown.
    pub whole: String,
    /// What it showed.
    pub shown: String,
    /// Edges of its glyphs, or its pen without glyphs.
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// A text as drawn: face, pen, glyphs' right edge.
#[derive(Clone)]
pub struct Drawn {
    pub face: &'static Face,
    pub text: String,
    pub x: i32,
    pub y: i32,
    pub right: i32,
}

/// A shortening waiting for the text that shows it.
struct Shortening {
    whole: String,
    shown: String,
}

/// A text drawn inside a narrower area than the screen.
#[derive(Clone)]
struct Part {
    pen: (i32, i32),
    shown: String,
    area: Bounds,
}

/// Glyphs past their area, kept until split draws are joined.
struct Spill {
    clip: Clip,
    reach: Bounds,
    part: Part,
}

#[derive(Default)]
struct Notes {
    waiting: Vec<Shortening>,
    clips: Vec<Clip>,
    spills: Vec<Spill>,
    parts: Vec<Part>,
    texts: Vec<Drawn>,
}

impl Notes {
    /// The whole text `shown` stands for, if it was shortened.
    fn whole_of(&mut self, shown: &str) -> Option<String> {
        let is_in = |shortening: &Shortening| {
            if shortening.shown.is_empty() { shown.is_empty() } else { shown.contains(&shortening.shown) }
        };
        let whole = self.waiting.iter().rposition(is_in).map(|at| self.waiting.remove(at).whole);
        // An emptied text shows only in the next draw.
        self.waiting.retain(|shortening| !shortening.shown.is_empty());
        whole
    }
}

thread_local! {
    static NOTES: RefCell<Option<Notes>> = const { RefCell::new(None) };
}

/// Starts noting on this thread, from a clean slate.
pub fn start() {
    NOTES.set(Some(Notes::default()));
}

/// Stops noting; returns what lost part of itself since `start`.
pub fn finish() -> Vec<Clip> {
    finish_with_texts().0
}

/// Stops noting; returns losses and every text drawn.
pub fn finish_with_texts() -> (Vec<Clip>, Vec<Drawn>) {
    let Notes { clips, spills, parts, texts, .. } = NOTES.take().unwrap_or_default();
    let is_twin = |left: &Part, right: &Part| left.pen == right.pen && left.shown == right.shown;
    let first = spills
        .iter()
        .enumerate()
        .filter(|(i, candidate)| !spills[..*i].iter().any(|seen| is_twin(&seen.part, &candidate.part)));
    // A split draw, as the battery's level, is whole.
    let areas = |spill: &Spill| -> Vec<Bounds> {
        let twins = parts.iter().filter(|part| is_twin(part, &spill.part));
        twins.chain([&spill.part]).map(|part| part.area).collect()
    };
    let cut = first.filter(|(_, spill)| !covers(&areas(spill), spill.reach)).map(|(_, spill)| spill.clip.clone());
    (clips.into_iter().chain(cut).collect(), texts)
}

/// Runs `draw` noting nothing, the notes so far kept.
pub(super) fn set_aside(draw: impl FnOnce()) {
    let kept = NOTES.take();
    draw();
    NOTES.set(kept);
}

fn note(write: impl FnOnce(&mut Notes)) {
    NOTES.with_borrow_mut(|notes| {
        if let Some(notes) = notes {
            write(notes);
        }
    });
}

/// Notes that `whole` was shortened to `shown`; empty loses nothing.
pub(crate) fn shortened(whole: &str, shown: &str) {
    if !whole.is_empty() {
        note(|notes| notes.waiting.push(Shortening { whole: whole.into(), shown: shown.into() }));
    }
}

/// Notes `text` left out where its pen would have started.
pub(crate) fn dropped(face: &Face, x: i32, y: i32, text: &str) {
    let clip = Clip { loss: Loss::Dropped, whole: text.into(), shown: String::new(), ..pen(face, x, y) };
    note(|notes| notes.clips.push(clip));
}

/// A clip with no text, at the pen.
fn pen(face: &Face, x: i32, y: i32) -> Clip {
    let (whole, shown) = (String::new(), String::new());
    Clip { loss: Loss::Shortened, whole, shown, left: x, top: y - face.ascent, right: x, bottom: y }
}

/// Notes `s`, drawn at `x`, `y`, if shortened or cut.
pub(super) fn drawn(canvas: &Canvas, face: &'static Face, x: i32, y: i32, text: &str) {
    note(|notes| {
        let reach = reach(face, x, y, text);
        let right = reach.map_or(x, |bounds| bounds.right);
        notes.texts.push(Drawn { face, text: text.into(), x, y, right });
        let at = reach.map_or_else(
            || pen(face, x, y),
            |bounds| Clip {
                left: bounds.left,
                top: bounds.top,
                right: bounds.right,
                bottom: bounds.bottom,
                ..pen(face, x, y)
            },
        );
        let shown = || Clip { shown: text.into(), ..at.clone() };
        if let Some(whole) = notes.whole_of(text) {
            notes.clips.push(Clip { whole, ..shown() });
        }
        let part = Part { pen: (x, y), shown: text.into(), area: canvas.bounds };
        if let Some(reach) = reach.filter(|reach| spills(canvas, *reach)) {
            let clip = Clip { loss: Loss::Cut, whole: text.into(), ..shown() };
            notes.spills.push(Spill { clip, reach, part: part.clone() });
        }
        if !canvas.is_whole(part.area) {
            notes.parts.push(part);
        }
    });
}

/// Whether glyphs pass their area's sides or leave the screen.
fn spills(canvas: &Canvas, reach: Bounds) -> bool {
    let area = canvas.bounds;
    // Rows scrolled part way clip at a list's ends.
    reach.left < area.left || reach.right > area.right || reach.top < 0 || reach.bottom > canvas.h
}

/// Where glyphs of `s` drawn at `x`, `y` reach.
fn reach(face: &Face, x: i32, y: i32, text: &str) -> Option<Bounds> {
    let extent = face.extent(text)?;
    Some(Bounds { left: x + extent.left, top: y + extent.top, right: x + extent.right, bottom: y + extent.bottom })
}

/// Whether `areas` together cover `reach`.
fn covers(areas: &[Bounds], reach: Bounds) -> bool {
    if reach.left >= reach.right || reach.top >= reach.bottom {
        return true;
    }
    let Some((area, rest)) = areas.split_first() else { return false };
    let (left, right) = (reach.left.max(area.left), reach.right.min(area.right));
    let outside = [
        Bounds { right: reach.right.min(area.left), ..reach },
        Bounds { left: reach.left.max(area.right), ..reach },
        Bounds { left, right, bottom: reach.bottom.min(area.top), ..reach },
        Bounds { left, right, top: reach.top.max(area.bottom), ..reach },
    ];
    outside.into_iter().all(|piece| covers(rest, piece))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::{Cut, SMALL};
    use crate::text::Text;

    const fn edges(left: i32, top: i32, right: i32, bottom: i32) -> Bounds {
        Bounds { left, top, right, bottom }
    }

    fn losses(clips: &[Clip]) -> Vec<(Loss, &str, &str)> {
        clips.iter().map(|clip| (clip.loss, clip.whole.as_str(), clip.shown.as_str())).collect()
    }

    #[test]
    fn areas_side_by_side_cover_what_spans_them() {
        let reach = edges(10, 10, 30, 20);
        assert!(covers(&[edges(0, 0, 20, 40), edges(20, 0, 40, 40)], reach));
        assert!(!covers(&[edges(0, 0, 20, 40), edges(21, 0, 40, 40)], reach));
        assert!(!covers(&[edges(0, 0, 40, 15)], reach));
        assert!(covers(&[], edges(5, 5, 5, 9)));
    }

    #[test]
    fn a_side_or_the_screen_cuts_but_a_scrolled_row_does_not() {
        let mut canvas = Canvas::new(100, 40);
        start();
        canvas.text(Text::Caption.inked(0), 80, 20, "Wide");
        canvas.text(Text::Caption.inked(0), 10, 44, "Low");
        canvas.clipped(0, 0, 50, 40, |canvas| {
            canvas.text(Text::Caption.inked(0), 40, 20, "Side");
        });
        canvas.clipped(0, 10, 100, 8, |canvas| {
            canvas.text(Text::Caption.inked(0), 10, 20, "Row");
        });
        let found = finish();
        let cut = [(Loss::Cut, "Wide", "Wide"), (Loss::Cut, "Low", "Low"), (Loss::Cut, "Side", "Side")];
        assert_eq!(losses(&found), cut);
        assert_eq!((found[0].left, found[0].right > 100), (80, true));
    }

    #[test]
    fn a_text_drawn_in_two_parts_is_whole() {
        let mut canvas = Canvas::new(100, 40);
        start();
        canvas.clipped(0, 0, 13, 40, |canvas| {
            canvas.text(Text::Caption.inked(0), 10, 20, "12");
        });
        canvas.clipped(13, 0, 87, 40, |canvas| {
            canvas.text(Text::Caption.inked(0), 10, 20, "12");
        });
        canvas.clipped(0, 0, 11, 40, |canvas| {
            canvas.text(Text::Caption.inked(0), 10, 30, "34");
        });
        assert_eq!(losses(&finish()), [(Loss::Cut, "34", "34")]);
    }

    #[test]
    fn a_shortened_text_is_noted_where_it_is_drawn() {
        let mut canvas = Canvas::new(200, 40);
        start();
        let shown = SMALL.fit("A name far too long for its place", 60, Cut::End);
        let measured = SMALL.fit("Measured but never drawn at all", 40, Cut::End);
        canvas.text(Text::Caption.inked(0), 5, 20, "Plain");
        canvas.text(Text::Caption.inked(0), 5, 30, &format!("{shown} 1.0"));
        shortened("Label", "");
        canvas.text(Text::Caption.inked(0), 7, 12, "");
        let found = finish();
        let whole = "A name far too long for its place";
        let tail = format!("{shown} 1.0");
        assert_eq!(losses(&found), [(Loss::Shortened, whole, tail.as_str()), (Loss::Shortened, "Label", "")]);
        assert_eq!((found[0].left, found[1].left, found[1].right), (5, 7, 7));
        assert!(measured.ends_with('…'));
    }

    #[test]
    fn nothing_is_noted_unless_started() {
        let mut canvas = Canvas::new(50, 20);
        canvas.text(Text::Caption.inked(0), 40, 10, "Wide words");
        dropped(SMALL, 0, 10, "Left out");
        assert!(finish().is_empty());
        start();
        dropped(SMALL, 3, 10, "Left out");
        assert_eq!(losses(&finish()), [(Loss::Dropped, "Left out", "")]);
    }
}
