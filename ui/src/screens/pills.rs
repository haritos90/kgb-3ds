//! Rows of pills: a sliding run, and a chip strip.

use super::BOTTOM;
use super::keycap::{self, Cap};
use super::parts::{Rect, rect};
use super::pill::{self, CHIP_HEIGHT};
use crate::canvas::Canvas;
use crate::model::{Key, Touch};

/// How much of a hidden neighbour peeks in beside.
const PEEK: i32 = 14;
/// How far past a strip's ends its arrow keys reach.
const KEY_REACH: i32 = 8;

/// Pills side by side in a room, slid along.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Run {
    /// The room's left edge and width.
    left: i32,
    room: i32,
    gap: i32,
    widths: Vec<i32>,
}

/// A pill as drawn: its index and place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Placed {
    pub i: usize,
    pub rect: Rect,
}

impl Run {
    /// `widths` from the room's left edge, `gap` apart.
    pub(super) fn new((left, room): (i32, i32), gap: i32, widths: Vec<i32>) -> Run {
        Run { left, room: room.max(0), gap, widths }
    }

    /// The room as a rect `y` down, `h` high.
    pub(super) fn room(&self, y: i32, h: i32) -> Rect {
        rect(self.left, y, self.room, h)
    }

    /// Pill `i`'s start and end, from the run's start.
    fn span(&self, i: usize) -> (i32, i32) {
        let start = self.widths[..i].iter().map(|w| w + self.gap).sum::<i32>();
        (start, start + self.widths[i])
    }

    /// The farthest the run slides; none when it fits.
    pub(super) fn end(&self) -> i32 {
        let total = self.widths.iter().map(|w| w + self.gap).sum::<i32>() - self.gap;
        (total - self.room).max(0)
    }

    /// Whether pills lie hidden before and after the room.
    pub(super) fn sides(&self, shift: i32) -> (bool, bool) {
        let shift = shift.clamp(0, self.end());
        (shift > 0, shift < self.end())
    }

    /// `shift` moved only as far as shows pill `on` whole.
    pub(super) fn rest(&self, on: usize, shift: i32) -> i32 {
        let Some(last) = self.widths.len().checked_sub(1) else { return 0 };
        let on = on.min(last);
        let (start, end) = self.span(on);
        // A neighbour peeks in where one is and room allows.
        let before = if on > 0 { PEEK } else { 0 };
        let after = if on < last { PEEK } else { 0 };
        let roomy = end - start + before + after <= self.room;
        let (low, high) = if roomy { (start - before, end + after) } else { (start, end) };
        shift.max(high - self.room).min(low).clamp(0, self.end())
    }

    /// Each pill that shows at `shift`, cut ones too.
    pub(super) fn placed(&self, shift: i32, y: i32, h: i32) -> Vec<Placed> {
        let shift = shift.clamp(0, self.end());
        let right = self.left + self.room;
        let place = |i: usize| {
            let (start, end) = self.span(i);
            Placed { i, rect: rect(self.left + start - shift, y, end - start, h) }
        };
        (0..self.widths.len())
            .map(place)
            .filter(|placed| placed.rect.right() > self.left && placed.rect.x < right)
            .collect()
    }
}

/// Two arrow keys around a run of chips.
pub(super) struct Strip<'a> {
    pub(super) left: Rect,
    pub(super) chips: Vec<(usize, Rect, &'a str)>,
    pub(super) right: Rect,
    pub(super) gap: i32,
    /// Where slid chips show, cut at its ends.
    room: Option<Rect>,
}

/// A chip's width with its padding.
fn chip_w(label: &str, pad: i32) -> i32 {
    pill::chip_label_w(label) + 2 * pad
}

impl<'a> Strip<'a> {
    /// Lays the strip out from `x`; chips start at `y`.
    pub(super) fn new(x: i32, y: i32, gap: i32, pad: i32, labels: &[(usize, &'a str)]) -> Strip<'a> {
        let key_y = y + (CHIP_HEIGHT - keycap::HEIGHT) / 2;
        let left = rect(x, key_y, keycap::width(Key::Left), keycap::HEIGHT);
        let mut at = left.right() + gap;
        let chips = labels.iter().map(|(i, text)| {
            let rect = rect(at, y, chip_w(text, pad), CHIP_HEIGHT);
            at = rect.right() + gap;
            (*i, rect, *text)
        });
        let chips = chips.collect();
        Strip { left, chips, right: rect(at, key_y, keycap::width(Key::Right), keycap::HEIGHT), gap, room: None }
    }

    /// The strip's width, key edge to key edge.
    fn width_of(gap: i32, pad: i32, labels: &[(usize, &str)]) -> i32 {
        let chips: i32 = labels.iter().map(|(_, text)| chip_w(text, pad) + gap).sum();
        keycap::width(Key::Left) + gap + chips + keycap::width(Key::Right)
    }

    /// Keys at the ends; between, chips slid `shift` and cut.
    pub(super) fn slid(
        (x, w): (i32, i32),
        y: i32,
        gap: i32,
        pad: i32,
        labels: &[(usize, &'a str)],
        shift: i32,
    ) -> Strip<'a> {
        let run = chip_run((x, w), gap, pad, labels);
        let mut strip = if run.end() == 0 {
            Strip::centred((x, w), y, gap, pad, labels)
        } else {
            let placed = run.placed(shift, y, CHIP_HEIGHT).into_iter();
            let chips = placed.map(|chip| (labels[chip.i].0, chip.rect, labels[chip.i].1)).collect();
            let room = Some(run.room(y, CHIP_HEIGHT));
            Strip { chips, room, ..Strip::new(x, y, gap, pad, &[]) }
        };
        let key_y = strip.left.y;
        let (left, right) = (keycap::width(Key::Left), keycap::width(Key::Right));
        strip.left = rect(x, key_y, left, keycap::HEIGHT);
        strip.right = rect(x + w - right, key_y, right, keycap::HEIGHT);
        strip
    }

    /// Lays the strip out centred in `(x, w)`.
    pub(super) fn centred((x, w): (i32, i32), y: i32, gap: i32, pad: i32, labels: &[(usize, &'a str)]) -> Strip<'a> {
        let width = Strip::width_of(gap, pad, labels);
        Strip::new(x + (w - width) / 2, y, gap, pad, labels)
    }

    /// Draws the chips, `on` lit, between the keys.
    pub(super) fn draw(&self, canvas: &mut Canvas, on: Option<usize>) {
        let colors = canvas.palette;
        let room = self.room.unwrap_or(rect(0, 0, BOTTOM.0, BOTTOM.1));
        canvas.clipped(room.x, room.y, room.w, room.h, |canvas| {
            let look = |i: usize| pill::chip(colors, Some(i) == on, colors.chip);
            self.chips.iter().for_each(|(i, rect, label)| pill::draw(canvas, *rect, label, look(*i)));
        });
        let cap = Cap { fill: colors.bar_key, letter: colors.text };
        keycap::answering(canvas, self.left.x, self.left.y, Key::Left, cap);
        keycap::answering(canvas, self.right.x, self.right.y, Key::Right, cap);
    }

    /// What a tap between `top` and `bottom` lands on.
    pub(super) fn hit(&self, (top, bottom): (i32, i32), x: i32, y: i32) -> Option<Touch> {
        let (near, far) = (self.gap / 2, self.gap - self.gap / 2);
        if y < top || y >= bottom {
            None
        } else if x >= self.left.x - KEY_REACH && x < self.left.right() + far {
            Some(Touch::Key(Key::Left))
        } else if x >= self.right.x - near && x < self.right.right() + KEY_REACH {
            Some(Touch::Key(Key::Right))
        } else {
            let is_shown = self.room.is_none_or(|room| x >= room.x - near && x < room.right() + far);
            let found = self.chips.iter().find(|(_, rect, _)| x >= rect.x - near && x < rect.right() + far);
            found.filter(|_| is_shown).map(|(i, ..)| Touch::Filter(*i))
        }
    }
}

/// The chips' run between two arrow keys across `(x, w)`.
pub(super) fn chip_run((x, w): (i32, i32), gap: i32, pad: i32, labels: &[(usize, &str)]) -> Run {
    let left = x + keycap::width(Key::Left) + gap;
    let right = x + w - keycap::width(Key::Right) - gap;
    Run::new((left, right - left), gap, labels.iter().map(|(_, text)| chip_w(text, pad)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Six pills 40 wide, 5 apart, in 150 from 10.
    fn run() -> Run {
        Run::new((10, 150), 5, vec![40; 6])
    }

    #[test]
    fn a_run_that_fits_never_slides() {
        let fits = Run::new((10, 300), 5, vec![40; 6]);
        assert_eq!(fits.end(), 0);
        assert!((0..6).all(|on| fits.rest(on, 0) == 0 && fits.rest(on, 90) == 0));
    }

    #[test]
    fn the_pill_in_use_rests_whole_with_a_neighbour_peeking() {
        let run = run();
        assert_eq!(run.end(), 6 * 45 - 5 - 150);
        for on in 0..6 {
            for shift in [0, 37, 80, run.end()] {
                let rest = run.rest(on, shift);
                let pill = run.placed(rest, 0, 16).into_iter().find(|placed| placed.i == on).unwrap();
                assert!(pill.rect.x >= 10 && pill.rect.right() <= 160, "{on} from {shift}: {pill:?}");
            }
        }
        // The fourth pill ends 14 short of the room's end.
        assert_eq!(run.rest(3, 0), 3 * 45 + 40 + PEEK - 150);
    }

    #[test]
    fn a_whole_pill_keeps_the_run_where_it_is() {
        let run = run();
        let rest = run.rest(4, 0);
        assert_eq!(run.rest(3, rest), rest);
        // The third moves only so far the second peeks.
        assert_eq!(run.rest(2, rest), 2 * 45 - PEEK);
        assert_eq!(run.rest(1, 2 * 45 - PEEK), 45 - PEEK);
        assert_eq!(run.rest(0, rest), 0);
    }

    #[test]
    fn cut_pills_show_at_the_ends_of_the_room() {
        let run = run();
        let shown: Vec<(usize, i32, i32)> =
            run.placed(20, 0, 16).iter().map(|placed| (placed.i, placed.rect.x, placed.rect.right())).collect();
        // The first shows 20 of its 40; the fourth 35.
        assert_eq!(shown, [(0, -10, 30), (1, 35, 75), (2, 80, 120), (3, 125, 165)]);
        assert_eq!(run.placed(-5, 0, 16), run.placed(0, 0, 16));
        assert_eq!(run.placed(500, 0, 16), run.placed(run.end(), 0, 16));
    }
}
