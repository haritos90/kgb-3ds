//! One touch, press to lift: a tap, drag or glide.

use std::time::{Duration, Instant};

use super::bottom::{hit, pan_area, scroller};
use super::debounce::Finger;
use super::playing;
use super::rows::Scroller;
use crate::lang::Locale;
use crate::model::controls::music;
use crate::model::{Bottom, BottomScreen, Glide, Held, Touch, Trail};

/// Movement that turns a press into a drag.
const TAP_SLOP: i32 = 8;

/// A point on the touch screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// One touch; elements act when it lifts where it began.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Press {
    state: State,
    rest: Option<Rest>,
}

/// A finger resting on a key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Rest {
    row: usize,
    /// When it acts next.
    next: Instant,
    /// It has acted, so the lift does not.
    is_spent: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum State {
    #[default]
    Up,
    /// Down, answering nothing until it lifts.
    Spent,
    /// Down and still; `list` on rows, `pans` on a picture.
    Down { start: Point, last: Point, target: Option<Touch>, list: Option<Scroller>, pans: bool },
    /// The finger drags a picture; `last` is where it was.
    Panning { last: Point },
    /// The rows follow the finger; `shown` is the offset drawn.
    Rows { start: Point, list: Scroller, shown: i32, trail: Trail },
    /// The thumb follows the finger.
    Bar { list: Scroller, shown: i32 },
    /// Latched to the seek bar until lift, ignoring vertical drift.
    Seeking { permille: u16 },
    /// Latched to the volume bar until lift, updating live.
    Volume { level: u8 },
    /// The rows move on after a flick.
    Gliding { list: Scroller, glide: Glide },
}

/// A drag's offset, unless already shown.
fn scroll_to(offset: i32, shown: i32) -> Option<Touch> {
    (offset != shown).then_some(Touch::Scroll(offset))
}

/// Whether the finger left the slop around `start`.
fn is_far(start: Point, at: Point) -> bool {
    (at.x - start.x).abs().max((at.y - start.y).abs()) >= TAP_SLOP
}

impl Press {
    /// Follows the finger, none once lifted; what to act on.
    pub fn follow(&mut self, screen: Option<&BottomScreen>, locale: Locale, at: Option<Point>) -> Option<Touch> {
        let (state, touch) = match (self.state, at) {
            (State::Up, Some(at)) => press(screen, locale, at),
            // A press that stops a glide taps nothing.
            (State::Gliding { .. }, Some(at)) => match press(screen, locale, at) {
                (State::Down { start, last, list, pans, .. }, touch) => {
                    (State::Down { start, last, target: None, list, pans }, touch)
                }
                pressed => pressed,
            },
            (State::Gliding { list, glide }, None) => glide_on(screen, list, glide),
            (State::Spent, Some(_)) => (State::Spent, None),
            (State::Down { start, last, list, pans, .. }, Some(at)) if is_far(start, at) => match list {
                Some(list) => follow_rows(start, list, list.offset(), Trail::new(last.y), at),
                None if pans => follow_pan(start, at),
                None => (State::Spent, None),
            },
            (State::Down { start, target, list, pans, .. }, Some(at)) => {
                (State::Down { start, last: at, target, list, pans }, None)
            }
            (State::Seeking { .. }, Some(at)) => {
                if is_player_open(screen) {
                    (State::Seeking { permille: playing::seek_at(at.x) }, None)
                } else {
                    (State::Spent, None)
                }
            }
            (State::Seeking { permille }, None) => {
                let commit = is_player_open(screen).then_some(Touch::Seek(u32::from(permille)));
                (State::Up, commit)
            }
            (State::Volume { level }, Some(at)) => {
                if is_player_open(screen) {
                    let next = playing::volume_at(at.x);
                    (State::Volume { level: next }, (next != level).then_some(Touch::Volume(next)))
                } else {
                    (State::Spent, None)
                }
            }
            (State::Panning { last }, Some(at)) => follow_pan(last, at),
            (State::Down { last, target, .. }, None) => (State::Up, lift(screen, locale, last, target)),
            (State::Rows { start, list, shown, trail }, Some(at)) => follow_rows(start, list, shown, trail, at),
            (State::Rows { list, shown, trail, .. }, None) => match Glide::new(shown, trail.speed()) {
                Some(glide) => (State::Gliding { list, glide }, None),
                None => (State::Up, None),
            },
            (State::Bar { list, shown }, Some(at)) => {
                let offset = list.offset_at(at.x, at.y);
                (State::Bar { list, shown: offset }, scroll_to(offset, shown))
            }
            (_, None) => (State::Up, None),
        };
        let spent = self.rest.filter(|rest| rest.is_spent);
        self.state = state;
        if !matches!(state, State::Down { .. }) {
            self.rest = None;
        }
        // A key that repeated or held ignores the lift.
        touch.filter(|touch| spent.is_none_or(|rest| *touch != Touch::Row(rest.row)))
    }

    /// Follows a debounced finger; a lost one changes nothing yet.
    pub fn follow_finger(&mut self, screen: Option<&BottomScreen>, locale: Locale, finger: Finger) -> Option<Touch> {
        match finger {
            Finger::At(at) => self.follow(screen, locale, Some(at)),
            Finger::Lost => None,
            Finger::Up => self.follow(screen, locale, None),
        }
    }

    /// A finger resting `after` repeats its key `every`.
    pub fn rest(
        &mut self,
        screen: Option<&BottomScreen>,
        now: Instant,
        (after, every): (Duration, Duration),
    ) -> Option<Touch> {
        let State::Down { target: Some(Touch::Row(row)), .. } = self.state else {
            self.rest = None;
            return None;
        };
        let Some(Bottom::Keyboard(board)) = screen.map(|screen| &screen.body) else { return None };
        let spot = board.spots().get(row).copied()?;
        let Some(rest) = self.rest.filter(|rest| rest.row == row) else {
            self.rest = Some(Rest { row, next: now + after, is_spent: false });
            return None;
        };
        if now < rest.next {
            return None;
        }
        if board.repeats(spot) {
            self.rest = Some(Rest { next: now + every, is_spent: true, ..rest });
            return Some(Touch::Row(row));
        }
        if !rest.is_spent && board.can_hold(spot) {
            self.rest = Some(Rest { is_spent: true, ..rest });
            return Some(Touch::Hold(row));
        }
        None
    }

    /// The keyboard key under a resting finger.
    pub fn spot(&self, screen: Option<&BottomScreen>) -> Option<usize> {
        let State::Down { target: Some(Touch::Row(row)), .. } = self.state else { return None };
        screen.filter(|shown| matches!(shown.body, Bottom::Keyboard(_))).map(|_| row)
    }

    /// The control or tab under a finger still on it.
    pub fn held(&self) -> Option<Held> {
        match self.state {
            State::Down { target: Some(Touch::Key(key)), .. } => Some(Held::Key(key)),
            State::Down { target: Some(Touch::Tab(tab)), .. } => Some(Held::Tab(tab)),
            State::Down { target: Some(Touch::WhenDone), .. } => Some(Held::WhenDone),
            State::Down { target: Some(Touch::Playing), .. } => Some(Held::Key(music::NOW_PLAYING.key)),
            _ => None,
        }
    }

    /// Live seek bar preview while dragging, 0 to 1000.
    pub fn seeking(&self) -> Option<u16> {
        match self.state {
            State::Seeking { permille } => Some(permille),
            _ => None,
        }
    }

    /// Drops the touch in progress; it acts on nothing.
    pub fn forget(&mut self) {
        self.state = State::Spent;
        self.rest = None;
    }

    /// Ends a glide, as a button press does.
    pub fn stop(&mut self) {
        if let State::Gliding { .. } = self.state {
            self.state = State::Up;
        }
    }
}

/// The bar answers at once, other targets on the lift.
fn press(screen: Option<&BottomScreen>, locale: Locale, at: Point) -> (State, Option<Touch>) {
    let Some(screen) = screen else { return (State::Spent, None) };
    let target = hit(screen, locale, at.x, at.y);
    if let Some(Touch::Seek(permille)) = target {
        return (State::Seeking { permille: permille.min(1000) as u16 }, None);
    }
    if let Some(Touch::Volume(level)) = target {
        return (State::Volume { level }, Some(Touch::Volume(level)));
    }
    let list = scroller(screen);
    if let (Some(Touch::Scroll(offset)), Some(list)) = (target, list) {
        return (State::Bar { list, shown: offset }, scroll_to(offset, list.offset()));
    }
    let list = list.filter(|list| list.band().has(at.x, at.y));
    // A window moves only by a press on no control.
    let pans = target.is_none() && pan_area(screen).is_some_and(|area| area.has(at.x, at.y));
    (State::Down { start: at, last: at, target, list, pans }, None)
}

/// A drag from `last` to `at`; the window goes against.
fn follow_pan(last: Point, at: Point) -> (State, Option<Touch>) {
    let moved = (last.x != at.x || last.y != at.y).then_some(Touch::Pan { x: last.x - at.x, y: last.y - at.y });
    (State::Panning { last: at }, moved)
}

fn follow_rows(start: Point, list: Scroller, shown: i32, trail: Trail, at: Point) -> (State, Option<Touch>) {
    let offset = list.offset_after(start.y - at.y);
    (State::Rows { start, list, shown: offset, trail: trail.with(at.y) }, scroll_to(offset, shown))
}

/// The next glide step, while its list is on screen.
fn glide_on(screen: Option<&BottomScreen>, list: Scroller, mut glide: Glide) -> (State, Option<Touch>) {
    let is_shown = screen.and_then(scroller).is_some_and(|now| now.is_same_list(list));
    match glide.step(list.end()).filter(|_| is_shown) {
        Some(offset) => (State::Gliding { list, glide }, Some(Touch::Scroll(offset))),
        None => (State::Up, None),
    }
}

/// Whether the touch screen currently shows an uncovered player panel.
fn is_player_open(screen: Option<&BottomScreen>) -> bool {
    screen.is_some_and(|shown| shown.prompt.is_none() && matches!(shown.body, Bottom::Player(_)))
}

/// The pressed element, when the finger lifts on it.
fn lift(screen: Option<&BottomScreen>, locale: Locale, last: Point, target: Option<Touch>) -> Option<Touch> {
    let under = hit(screen?, locale, last.x, last.y);
    target.filter(|pressed| under == Some(*pressed))
}
