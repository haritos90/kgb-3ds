//! What a watching page gets: the screens compared, coded, kept.

use std::time::{Duration, Instant};

use server::mirror::{self, Coded, ConsoleOnly, Marks, Picture, Readout, Shape, Slide, Withheld};
use server::state::{Due, State};
use ui::screens::Cover;
use ui::slide::Toward;

use crate::screen::Side;

const SIDES: [Side; 2] = [Side::Top, Side::Bottom];

impl Side {
    fn at(self) -> usize {
        self as usize
    }

    fn shape(self) -> Shape {
        match self {
            Side::Top => mirror::TOP,
            Side::Bottom => mirror::BOTTOM,
        }
    }

    fn is_withheld(self, withheld: Withheld) -> bool {
        match self {
            Side::Top => withheld.top,
            Side::Bottom => withheld.bottom,
        }
    }
}

/// How a frame draws: shown, for pages alone, or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawing {
    Shown,
    /// Into the canvases only: the screens are dark.
    Unseen,
    Nothing,
}

/// How a frame draws, as lights and pages allow.
pub fn drawing(is_fading: bool, is_lit: bool, is_watched: bool) -> Drawing {
    match (is_fading, is_lit, is_watched) {
        (true, _, _) | (false, false, false) => Drawing::Nothing,
        (false, true, _) => Drawing::Shown,
        (false, false, true) => Drawing::Unseen,
    }
}

/// What a picture says besides its pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub withheld: Withheld,
    pub is_dark: bool,
    pub is_closing: bool,
    pub console_only: ConsoleOnly,
}

impl Seen {
    fn marks(self) -> Marks {
        Marks { withheld: self.withheld, is_dark: self.is_dark, is_closing: self.is_closing }
    }
}

fn micros(took: Duration) -> u32 {
    u32::try_from(took.as_micros()).unwrap_or(u32::MAX)
}

fn size(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.len()).unwrap_or(u32::MAX)
}

/// `mirror::encode_changes` as if `cover` lay over `canvas`.
fn covered_changes(
    shape: Shape,
    (kept, canvas): (&mut [u16], &[u16]),
    cover: &Cover,
    columns: &[u16],
    out: &mut Vec<u8>,
) -> u32 {
    let h = shape.h;
    if kept.len() != shape.pixels() || canvas.len() != shape.pixels() || h > mirror::MOST_ROWS {
        return 0;
    }
    let mut covered = [0; mirror::MOST_ROWS];
    let covered = &mut covered[..h];
    let columns = columns.iter().map(|x| usize::from(*x)).filter(|x| *x < shape.w);
    columns
        .map(|x| {
            let (was, mut now) = (&mut kept[x * h..(x + 1) * h], &canvas[x * h..(x + 1) * h]);
            if cover.crosses(x) {
                covered.copy_from_slice(now);
                cover.paint_column(x, covered);
                now = &*covered;
            }
            mirror::encode_column(x, was, now, out)
        })
        .sum()
}

/// A copy of `side`'s screen; none when memory runs short.
fn screen(side: Side) -> Option<Vec<u16>> {
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(side.shape().pixels()).ok()?;
    pixels.resize(side.shape().pixels(), 0);
    Some(pixels)
}

#[derive(Default)]
pub struct Mirror {
    /// The screens as pages last got them, kept a while.
    shadow: Option<[Vec<u16>; 2]>,
    columns: Vec<u16>,
    coded: [Vec<u8>; 2],
    /// Screens drawn since the last picture.
    drawn: [bool; 2],
    /// Screens whose canvas holds a judged picture, not a fade.
    pictured: [bool; 2],
    /// Screens the page holds as the shadow does.
    held: [bool; 2],
    slide: Slide,
    /// What the last picture said besides pixels; whether slowed.
    said: Option<(Marks, ConsoleOnly, bool)>,
    readout: Readout,
    /// Page PIN era of the canvases; none before the first.
    pin_era: Option<u32>,
}

impl Mirror {
    /// `side`'s canvas holds a new picture, for pages once judged.
    pub fn drawn(&mut self, side: Side, is_judged: bool) {
        self.drawn[side.at()] = true;
        self.pictured[side.at()] = is_judged;
    }

    /// No canvas holds a judged picture until drawn again.
    pub fn unjudged(&mut self) {
        self.pictured = [false; 2];
    }

    /// Drawing took `took`, when it drew anything.
    pub fn drew(&mut self, took: Duration) {
        if self.drawn != [false; 2] {
            self.readout.draw_us = micros(took);
        }
    }

    /// No canvas shows its screen: no picture until drawn again.
    pub fn unshown(&mut self) {
        self.drawn = [false; 2];
        self.pictured = [false; 2];
    }

    /// The tabs turned; the page may replay the slide.
    pub fn slid(&mut self, toward: Toward) {
        self.slide = match toward {
            Toward::Left => Slide::Left,
            Toward::Right => Slide::Right,
        };
    }

    /// Bytes held for pictures.
    #[cfg(test)]
    pub fn held_bytes(&self) -> usize {
        let shadow = self.shadow.as_ref().map_or(0, |screens| screens.iter().map(Vec::capacity).sum::<usize>() * 2);
        shadow + self.columns.capacity() * 2 + self.coded.iter().map(Vec::capacity).sum::<usize>()
    }

    /// Forgets canvases drawn behind an older page PIN; whether any.
    pub fn follow_pin(&mut self, state: &State) -> bool {
        let pin_era = state.pin_era();
        let is_stale = self.pin_era.is_some_and(|era| era != pin_era) && state.keeps_pictures();
        if is_stale {
            *self = Mirror::default();
        }
        self.pin_era = Some(pin_era);
        is_stale
    }

    /// Hands pages `screens`, top covered, when due; `is_forced` sends now.
    pub fn publish(
        &mut self,
        state: &State,
        screens: [&[u16]; 2],
        cover: Option<&Cover>,
        seen: Seen,
        now: Instant,
        is_forced: bool,
    ) {
        if !state.keeps_pictures() {
            if self.shadow.is_some() {
                *self =
                    Mirror { drawn: self.drawn, pictured: self.pictured, pin_era: self.pin_era, ..Mirror::default() };
            }
            return;
        }
        if !state.is_watched() {
            return state.tidy_pictures(now);
        }
        let Some(due) = state.picture_due(now).or(is_forced.then_some(Due::Changes)) else { return };
        let is_ready = self.pictured == [true; 2];
        let wants_whole = due == Due::Whole || self.shadow.is_none();
        if wants_whole && !is_ready && !is_forced {
            return;
        }
        if self.shadow.is_none() {
            self.shadow = screen(Side::Top).zip(screen(Side::Bottom)).map(|(top, bottom)| [top, bottom]);
            self.held = [false; 2];
        }
        let is_whole = wants_whole && is_ready && self.shadow.is_some();
        self.readout = Readout { draw_us: self.readout.draw_us, ..Readout::default() };
        let covers = [cover, None];
        let spans = SIDES.map(|side| self.code(side, (screens[side.at()], covers[side.at()]), seen.withheld, is_whole));
        (self.readout.top_bytes, self.readout.bottom_bytes) = (size(&self.coded[0]), size(&self.coded[1]));
        // A transfer's start or end changes answers' flags, not pixels.
        let said = Some((seen.marks(), seen.console_only, state.is_transferring()));
        let is_new = is_whole || spans != [0; 2] || said != self.said || self.slide != Slide::None;
        self.drawn = [false; 2];
        if !is_new {
            return;
        }
        let coded = |side: Side| Coded { spans: spans[side.at()], bytes: &self.coded[side.at()] };
        let picture = Picture {
            marks: seen.marks(),
            is_whole,
            slide: self.slide,
            console_only: seen.console_only,
            readout: self.readout,
            pin_era: self.pin_era.unwrap_or_default(),
            top: coded(Side::Top),
            bottom: coded(Side::Bottom),
        };
        state.publish(&picture, now);
        (self.said, self.slide) = (said, Slide::None);
    }

    /// Codes `side`'s changes or all of it, covered; gives spans.
    fn code(
        &mut self,
        side: Side,
        (canvas, cover): (&[u16], Option<&Cover>),
        withheld: Withheld,
        is_whole: bool,
    ) -> u32 {
        let (at, shape) = (side.at(), side.shape());
        self.coded[at].clear();
        let Some(kept) = self.shadow.as_mut().map(|screens| &mut screens[at]) else { return 0 };
        if side.is_withheld(withheld) {
            self.held[at] = false;
            return 0;
        }
        if !self.pictured[at] {
            return 0;
        }
        let started = Instant::now();
        if is_whole || !self.held[at] {
            kept.copy_from_slice(canvas);
            if let Some(cover) = cover {
                cover.paint(kept, shape.h);
            }
            self.held[at] = true;
            let spans = mirror::encode_whole(shape, kept, &mut self.coded[at]);
            self.readout.encode_us = self.readout.encode_us.saturating_add(micros(started.elapsed()));
            return spans;
        }
        if !self.drawn[at] {
            return 0;
        }
        mirror::compare(shape, kept, canvas, &mut self.columns);
        let compared = Instant::now();
        let spans = match cover {
            Some(cover) => {
                // Any covered column may change once painted over.
                let base = self.columns.len();
                for x in 0..shape.w {
                    let col = x as u16;
                    if cover.crosses(x) && self.columns[..base].binary_search(&col).is_err() {
                        self.columns.push(col);
                    }
                }
                covered_changes(shape, (kept, canvas), cover, &self.columns, &mut self.coded[at])
            }
            None => mirror::encode_changes(shape, kept, canvas, &self.columns, &mut self.coded[at]),
        };
        self.readout.compare_us = self.readout.compare_us.saturating_add(micros(compared - started));
        self.readout.encode_us = self.readout.encode_us.saturating_add(micros(compared.elapsed()));
        spans
    }
}

#[cfg(test)]
mod tests;
