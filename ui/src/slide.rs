//! A tab change pushes both pictures aside; new ones follow.

use std::cmp::Ordering;

use crate::Canvas;

/// Where the new tab lies; pictures move the other way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Toward {
    Left,
    Right,
}

/// A change of tab: where from, where to, which key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Turn {
    pub from: usize,
    pub to: usize,
    /// Tabs rightward by L or R; zero for a touch.
    pub by: i32,
}

impl Turn {
    /// The key's way, kept through a wrap; else the tab's.
    pub fn toward(self) -> Option<Toward> {
        if self.from == self.to {
            return None;
        }
        let by = if self.by == 0 { self.to as i32 - self.from as i32 } else { self.by };
        match by.cmp(&0) {
            Ordering::Greater => Some(Toward::Right),
            Ordering::Less => Some(Toward::Left),
            Ordering::Equal => None,
        }
    }
}

/// A slide's frames, each nearer the new pictures' place.
#[derive(Clone, Debug)]
pub struct Slide {
    toward: Toward,
    frames: u32,
    /// Frames already shown.
    done: u32,
}

impl Slide {
    /// The slide `turn` makes over `frames`; none when turned off.
    pub fn after(turn: Turn, frames: u32, is_on: bool) -> Option<Slide> {
        let toward = turn.toward().filter(|_| is_on)?;
        Some(Slide { toward, frames, done: 0 })
    }

    /// Where the new tab lies.
    pub fn toward(&self) -> Toward {
        self.toward
    }

    /// Ends at once: the new pictures stand in place.
    pub fn stop(&mut self) {
        self.done = self.frames;
    }
}

/// One frame of a slide.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Step {
    toward: Toward,
    /// Frames left, of the slide's whole.
    left: u32,
    frames: u32,
}

impl Step {
    /// The new picture's left edge on a screen `width` wide.
    pub fn offset(self, width: i32) -> i32 {
        // The way left, squared: quick at first, then slowing.
        let (left, frames) = (i64::from(self.left), i64::from(self.frames).max(1));
        let away = (i64::from(width) * left * left / (frames * frames)) as i32;
        if self.toward == Toward::Right { away } else { -away }
    }
}

impl Iterator for Slide {
    type Item = Step;

    fn next(&mut self) -> Option<Step> {
        self.done = self.done.saturating_add(1);
        let left = self.frames.checked_sub(self.done).filter(|left| *left > 0)?;
        Some(Step { toward: self.toward, left, frames: self.frames })
    }
}

/// Rows left in place, from `top` to before `bottom`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rows {
    pub top: i32,
    pub bottom: i32,
}

impl Rows {
    pub const NONE: Rows = Rows { top: 0, bottom: 0 };
}

/// Pixels the screen takes whole, from its pixel `at`.
#[derive(Clone, Copy, Debug)]
pub struct Run<'a> {
    pub pixels: &'a [u16],
    pub at: usize,
}

/// One frame's runs: `old` pushed aside, `new` from `offset`.
pub fn runs<'a>(old: &'a [u16], new: &'a Canvas, kept: Rows, offset: i32) -> impl Iterator<Item = Run<'a>> {
    let (w, h) = (new.w, new.h);
    // A column runs bottom up, so kept rows sit reversed.
    let (low, high) = ((h - kept.bottom).clamp(0, h), (h - kept.top).clamp(0, h));
    (0..w).flat_map(move |x| {
        let n = x - offset;
        let (moved, from) = if (0..w).contains(&n) { (new.pixels(), n) } else { (old, n.rem_euclid(w)) };
        let parts = [(moved, from, 0, low), (new.pixels(), x, low, high), (moved, from, high, h)];
        parts.into_iter().filter(|(.., start, end)| start < end).filter_map(move |(pixels, column, start, end)| {
            let pixels = pixels.get((column * h + start) as usize..(column * h + end) as usize)?;
            Some(Run { pixels, at: (x * h + start) as usize })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Twelve vertical blanks: a fifth of a second.
    const FRAMES: u32 = 12;
    /// The screens' widths.
    const TOP: i32 = 400;
    const BOTTOM: i32 = 320;
    /// R from the second tab to the third.
    const RIGHT: Turn = Turn { from: 1, to: 2, by: 1 };
    const LEFT: Turn = Turn { from: 2, to: 1, by: -1 };

    fn offsets(turn: Turn, width: i32) -> Vec<i32> {
        Slide::after(turn, FRAMES, true).into_iter().flatten().map(|step| step.offset(width)).collect()
    }

    #[test]
    fn a_slide_enters_quickly_and_slows_to_rest() {
        for (width, first) in [(TOP, 336), (BOTTOM, 268)] {
            let all = offsets(RIGHT, width);
            // The last frame leaves the pictures whole.
            assert_eq!((all.len(), all[0], all[all.len() - 1]), (FRAMES as usize - 1, first, 2), "{width}");
            let path: Vec<i32> = std::iter::once(width).chain(all).collect();
            let drops: Vec<i32> = path.windows(2).map(|two| two[0] - two[1]).collect();
            assert!(drops.windows(2).all(|two| two[0] >= two[1] && two[1] > 0), "{drops:?}");
        }
    }

    #[test]
    fn a_tab_to_the_left_slides_the_other_way() {
        for width in [TOP, BOTTOM] {
            let mirrored: Vec<i32> = offsets(RIGHT, width).into_iter().map(|offset| -offset).collect();
            assert_eq!(offsets(LEFT, width), mirrored);
        }
    }

    #[test]
    fn a_wrap_follows_the_key_and_a_touch_the_tab() {
        let toward = |from, to, by| Turn { from, to, by }.toward();
        assert_eq!((toward(4, 0, 1), toward(0, 4, -1)), (Some(Toward::Right), Some(Toward::Left)));
        assert_eq!((toward(0, 3, 0), toward(3, 1, 0)), (Some(Toward::Right), Some(Toward::Left)));
        assert_eq!(toward(4, 4, 0), None);
    }

    #[test]
    fn slides_turned_off_show_the_new_tab_at_once() {
        assert!(Slide::after(RIGHT, FRAMES, false).is_none());
        assert!(Slide::after(Turn { from: 2, to: 2, by: 0 }, FRAMES, true).is_none());
    }

    #[test]
    fn a_press_mid_slide_ends_it_on_the_new_tab() {
        let mut slide = Slide::after(RIGHT, FRAMES, true).unwrap();
        assert_eq!(slide.by_ref().take(5).count(), 5);
        slide.stop();
        assert_eq!(slide.next(), None);
    }

    /// A 4 by 3 screen, one colour per column.
    fn striped(colours: [u32; 4]) -> Canvas {
        let mut canvas = Canvas::new(4, 3);
        colours.iter().enumerate().for_each(|(x, colour)| canvas.rect(x as i32, 0, 1, 3, *colour));
        canvas
    }

    /// The pixels `runs` show, and whether each was written once.
    fn shown(old: &Canvas, new: &Canvas, kept: Rows, offset: i32) -> Vec<u16> {
        let mut pixels = vec![0; old.pixels().len()];
        let written: usize = runs(old.pixels(), new, kept, offset)
            .map(|run| {
                pixels[run.at..run.at + run.pixels.len()].copy_from_slice(run.pixels);
                run.pixels.len()
            })
            .sum();
        assert_eq!(written, pixels.len());
        pixels
    }

    #[test]
    fn runs_show_the_old_picture_leaving_and_keep_rows_in_place() {
        let old = striped([0x100000, 0x200000, 0x300000, 0x400000]);
        let new = striped([0x001000, 0x002000, 0x003000, 0x004000]);
        let at = |pixels: &[u16], x: i32, y: i32| pixels[(x * 3 + 2 - y) as usize];
        let right = shown(&old, &new, Rows::NONE, 1);
        let columns = [old.pixel(3, 0), new.pixel(0, 0), new.pixel(1, 0), new.pixel(2, 0)];
        assert_eq!([0, 1, 2, 3].map(|x| at(&right, x, 1)), columns);
        let left = shown(&old, &new, Rows::NONE, -1);
        let columns = [new.pixel(1, 0), new.pixel(2, 0), new.pixel(3, 0), old.pixel(0, 0)];
        assert_eq!([0, 1, 2, 3].map(|x| at(&left, x, 1)), columns);
        // The lowest row stays the new picture's.
        let kept = shown(&old, &new, Rows { top: 2, bottom: 3 }, 1);
        assert_eq!([0, 1, 2, 3].map(|x| at(&kept, x, 2)), [0, 1, 2, 3].map(|x| new.pixel(x, 2)));
        assert_eq!(at(&kept, 0, 1), old.pixel(3, 1));
        assert_eq!(shown(&old, &new, Rows::NONE, 0), new.pixels());
    }
}
