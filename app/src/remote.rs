//! Presses from watching pages, joined with the console's own.

use std::time::Instant;

use server::state::{PageKey, Press, State};
use ui::model::{BottomScreen, Key, Touch};
use ui::screens::{Finger, Point, Press as Follower};

use crate::buttons::Buttons;
use crate::language;
use crate::lights::{self, Input};
use crate::period::{KEY_HOLD_AFTER, KEY_HOLD_EVERY, PAGE_REPEAT_DELAY, PAGE_REPEAT_INTERVAL};

#[cfg(test)]
mod tests;

/// A page's Circle Pad tilted past this is a direction.
const STICK_DIRECTION: i16 = 40;

/// Who made a pass's new presses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Console,
    Page,
}

/// The console's key for a page's.
pub fn key(key: PageKey) -> Key {
    match key {
        PageKey::A => Key::A,
        PageKey::B => Key::B,
        PageKey::X => Key::X,
        PageKey::Y => Key::Y,
        PageKey::L => Key::L,
        PageKey::R => Key::R,
        PageKey::Zl => Key::ZL,
        PageKey::Zr => Key::ZR,
        PageKey::Start => Key::Start,
        PageKey::Select => Key::Select,
        PageKey::Up => Key::Up,
        PageKey::Down => Key::Down,
        PageKey::Left => Key::Left,
        PageKey::Right => Key::Right,
    }
}

/// The Circle Pad directions of a tilt.
fn directions((x, y): (i16, i16)) -> Buttons {
    let mut found = Buttons::empty();
    found.set(Buttons::CPAD_RIGHT, x > STICK_DIRECTION);
    found.set(Buttons::CPAD_LEFT, x < -STICK_DIRECTION);
    found.set(Buttons::CPAD_UP, y > STICK_DIRECTION);
    found.set(Buttons::CPAD_DOWN, y < -STICK_DIRECTION);
    found
}

/// Keys pressed, let go, repeating and held in one pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Read {
    pub down: Buttons,
    pub up: Buttons,
    pub repeat: Buttons,
    pub held: Buttons,
}

impl Read {
    /// Whether a key came, went or repeated.
    pub fn is_new(&self) -> bool {
        !(self.down.is_empty() && self.up.is_empty() && self.repeat.is_empty())
    }

    /// This pass, with what an earlier one held back.
    pub fn after(self, kept: Read) -> Read {
        Read { down: kept.down | self.down, up: kept.up | self.up, repeat: kept.repeat | self.repeat, held: self.held }
    }
}

/// Both sides' keys; one the console holds is its own.
pub fn merge(console: Read, page: Read) -> Read {
    let join = |own: Buttons, pages: Buttons| own | (pages - console.held);
    Read {
        down: join(console.down, page.down),
        up: join(console.up, page.up),
        repeat: join(console.repeat, page.repeat),
        held: console.held | page.held,
    }
}

/// A page's input in one pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Pass {
    keys: Read,
    finger: Option<Point>,
    /// The Circle Pad's height, up positive.
    stick: i16,
    /// The finger came or moved; it lifted.
    touched: bool,
    lifted: bool,
}

impl Pass {
    fn is_new(&self) -> bool {
        self.keys.is_new() || self.touched || self.lifted
    }
}

/// What pages hold, and their own key repeat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PageInput {
    held: Buttons,
    finger: Option<Point>,
    stick: (i16, i16),
    /// When held keys repeat next; a new key restarts it.
    repeat_at: Option<Instant>,
    /// The console finger came: the page's waits for its lift.
    is_finger_spent: bool,
}

impl PageInput {
    fn holds(&self) -> bool {
        !self.held.is_empty() || self.finger.is_some() || self.stick != (0, 0)
    }

    /// What is held, with nothing new.
    fn held(&self) -> Pass {
        let keys = Read { held: self.held, ..Read::default() };
        Pass { keys, finger: self.finger.filter(|_| !self.is_finger_spent), stick: self.stick.1, ..Pass::default() }
    }

    /// Presses due by `now`, up to one undoing this pass.
    fn take(&mut self, state: &State, now: Instant) -> Pass {
        let mut pass = Pass::default();
        state.take_presses(now, &mut |press| self.apply(press, &mut pass));
        if !pass.keys.down.is_empty() {
            self.repeat_at = Some(now + PAGE_REPEAT_DELAY);
            pass.keys.repeat = pass.keys.down;
        } else if self.held.is_empty() {
            self.repeat_at = None;
        } else if self.repeat_at.is_some_and(|at| now >= at) {
            self.repeat_at = Some(now + PAGE_REPEAT_INTERVAL);
            pass.keys.repeat = self.held;
        }
        let held = self.held();
        Pass { keys: Read { held: self.held, ..pass.keys }, finger: held.finger, stick: held.stick, ..pass }
    }

    fn apply(&mut self, press: Press, pass: &mut Pass) -> bool {
        match press {
            Press::Down(pressed) => self.change(Buttons::from(key(pressed)), Buttons::empty(), pass),
            Press::Up(let_go) => self.change(Buttons::empty(), Buttons::from(key(let_go)), pass),
            // A finger stays down a pass before it lifts.
            Press::Touch { .. } if pass.lifted => false,
            Press::Touch { x, y } => {
                (self.finger, pass.touched) = (Some(Point { x: i32::from(x), y: i32::from(y) }), true);
                true
            }
            Press::Lift if pass.touched => false,
            Press::Lift => {
                (self.finger, self.is_finger_spent, pass.lifted) = (None, false, true);
                true
            }
            Press::Stick { x, y } => {
                let (was, is) = (directions(self.stick), directions((x, y)));
                let is_changed = self.change(is - was, was - is, pass);
                if is_changed {
                    self.stick = (x, y);
                }
                is_changed
            }
        }
    }

    /// Presses `on`, lets go of `off`, unless undoing this pass.
    fn change(&mut self, on: Buttons, off: Buttons, pass: &mut Pass) -> bool {
        if pass.keys.up.intersects(on) || pass.keys.down.intersects(off) {
            return false;
        }
        pass.keys.down |= on - self.held;
        pass.keys.up |= off - (off - self.held);
        self.held = (self.held | on) - off;
        true
    }
}

/// The console's own reading of a pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Console {
    pub keys: Read,
    /// Its finger, held a moment when briefly lost.
    pub finger: Finger,
    pub stick: i16,
}

/// One pass of both, as the loop acts on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Joined {
    pub keys: Read,
    /// The keys the console itself holds.
    pub own: Buttons,
    pub source: Source,
    /// What the touch follower follows.
    pub finger: Finger,
    /// That finger is a page's.
    is_page_finger: bool,
    /// The console took the touch screen from a page's finger.
    pub is_finger_taken: bool,
    /// The Circle Pad's height, up positive.
    pub stick: i16,
    /// What the console alone did, which the lights follow.
    pub console: Input,
}

impl Joined {
    /// What the finger touches on `screen`, and by whom.
    pub fn touch(&mut self, press: &mut Follower, screen: Option<&BottomScreen>, now: Instant) -> Option<Touch> {
        // The console goes first; a page's finger waits a pass.
        if self.is_page_finger && self.console.is_any {
            return None;
        }
        let touch = press.follow_finger(screen, language::locale(), self.finger);
        // A finger kept on a key repeats or holds it.
        let touch = touch.or_else(|| press.rest(screen, now, (KEY_HOLD_AFTER, KEY_HOLD_EVERY)));
        if self.is_page_finger && touch.is_some() {
            self.source = Source::Page;
        }
        touch
    }

    /// What the backlight hears of `is_any`: the console alone.
    pub fn lights(&self, is_any: bool) -> Input {
        Input { is_any: is_any && self.console.is_any, ..self.console }
    }
}

/// The pages' presses beside the console's, pass after pass.
#[derive(Default)]
pub struct Inputs {
    page: PageInput,
    /// The touch follower last followed a page's finger.
    is_page_finger: bool,
}

impl Inputs {
    /// Whether a page holds a key, finger or Circle Pad.
    pub fn holds(&self) -> bool {
        self.page.holds()
    }

    /// Joins `console` with page presses due by `now`.
    pub fn join(&mut self, console: Console, state: &State, now: Instant, takes_presses: bool) -> Joined {
        let is_console = console.keys.is_new() || console.finger != Finger::Up;
        let page = if !state.has_presses() && !self.page.holds() {
            Pass::default()
        } else if takes_presses {
            // Key sequences are pressed on the console alone.
            state.take_presses(now, &mut |_| true);
            self.page = PageInput::default();
            Pass::default()
        } else if is_console {
            // The console goes first; the page's wait a pass.
            self.page.held()
        } else {
            self.page.take(state, now)
        };
        let (finger, is_finger_taken) = self.finger(console.finger, page.finger);
        Joined {
            keys: merge(console.keys, page.keys),
            own: console.keys.held,
            source: if page.is_new() { Source::Page } else { Source::Console },
            finger,
            is_page_finger: self.is_page_finger,
            is_finger_taken,
            stick: if console.stick.abs() >= page.stick.abs() { console.stick } else { page.stick },
            console: Input {
                wakes: !console.keys.down.is_empty(),
                opens: lights::opens_lid(console.keys.down, console.keys.held),
                is_any: is_console,
            },
        }
    }

    /// The console's finger, else a page's; true on taking over.
    fn finger(&mut self, console: Finger, page: Option<Point>) -> (Finger, bool) {
        if console != Finger::Up {
            self.page.is_finger_spent = self.page.finger.is_some();
            return (console, std::mem::take(&mut self.is_page_finger));
        }
        self.is_page_finger = page.is_some();
        (page.map_or(Finger::Up, Finger::At), false)
    }
}
