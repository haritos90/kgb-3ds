//! Presses from watching pages, kept in order for the app.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

use super::State;
use crate::failure::{Failure, Fault};
use crate::lock::LockExt;
use crate::mirror::ConsoleOnly;
use crate::period::{PRESS_SILENCE, REPLAY_MOST, WATCHER_SILENCE};

/// A batch holds at most this many bytes and lines.
pub const MOST_PRESS_BYTES: usize = 1024;
pub const MOST_PRESS_LINES: usize = 64;
/// Presses the app has yet to take: four full batches.
const MOST_WAITING: usize = 4 * MOST_PRESS_LINES;
/// The bottom screen's size, and the Circle Pad's reach.
pub const TOUCH_WIDTH: u16 = 320;
pub const TOUCH_HEIGHT: u16 = 240;
pub const STICK_REACH: i16 = 156;

/// A key a page may press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(clippy::min_ident_chars, reason = "the console's button names")]
pub enum PageKey {
    A,
    B,
    X,
    Y,
    L,
    R,
    Zl,
    Zr,
    Start,
    Select,
    Up,
    Down,
    Left,
    Right,
}

impl PageKey {
    pub const ALL: [PageKey; 14] = [
        PageKey::A,
        PageKey::B,
        PageKey::X,
        PageKey::Y,
        PageKey::L,
        PageKey::R,
        PageKey::Zl,
        PageKey::Zr,
        PageKey::Start,
        PageKey::Select,
        PageKey::Up,
        PageKey::Down,
        PageKey::Left,
        PageKey::Right,
    ];

    /// Its word in a batch.
    pub fn word(self) -> &'static str {
        match self {
            PageKey::A => "A",
            PageKey::B => "B",
            PageKey::X => "X",
            PageKey::Y => "Y",
            PageKey::L => "L",
            PageKey::R => "R",
            PageKey::Zl => "ZL",
            PageKey::Zr => "ZR",
            PageKey::Start => "START",
            PageKey::Select => "SELECT",
            PageKey::Up => "UP",
            PageKey::Down => "DOWN",
            PageKey::Left => "LEFT",
            PageKey::Right => "RIGHT",
        }
    }

    fn parse(word: &str) -> Option<PageKey> {
        PageKey::ALL.into_iter().find(|key| key.word() == word)
    }

    fn bit(self) -> u16 {
        1 << self as u16
    }
}

/// What a page did, as the app replays it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Down(PageKey),
    Up(PageKey),
    /// The finger at a pixel of the bottom screen.
    Touch {
        x: u16,
        y: u16,
    },
    Lift,
    /// The Circle Pad, up and right positive.
    Stick {
        x: i16,
        y: i16,
    },
}

impl Press {
    /// Whether it lets go of something, which is never refused.
    fn lets_go(self) -> bool {
        matches!(self, Press::Up(_) | Press::Lift | Press::Stick { x: 0, y: 0 })
    }

    /// Whether `why` refuses it from a page.
    fn is_refused(self, why: ConsoleOnly) -> bool {
        match why {
            ConsoleOnly::None => false,
            // A tap on the test's own B leaves it.
            ConsoleOnly::ButtonTest => !self.lets_go() && !matches!(self, Press::Touch { .. }),
            ConsoleOnly::NandKeys | ConsoleOnly::Typing | ConsoleOnly::Scanning => !self.lets_go(),
        }
    }
}

/// One line of a batch; a keep-alive has no press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Line {
    seq: u32,
    press: Option<Press>,
    /// Its time after the batch's first line.
    ms: u32,
}

fn touch(x: &str, y: &str) -> Option<Press> {
    let (x, y) = (x.parse().ok()?, y.parse().ok()?);
    (x < TOUCH_WIDTH && y < TOUCH_HEIGHT).then_some(Press::Touch { x, y })
}

fn stick(x: &str, y: &str) -> Option<Press> {
    let (x, y): (i16, i16) = (x.parse().ok()?, y.parse().ok()?);
    (x.abs() <= STICK_REACH && y.abs() <= STICK_REACH).then_some(Press::Stick { x, y })
}

/// A line such as `19 t 120 88 40`.
fn line(text: &str) -> Option<Line> {
    let words: Vec<&str> = text.split(' ').collect();
    let (seq, kind, args) = (words.first()?.parse::<u32>().ok()?, *words.get(1)?, words.get(2..)?);
    let (press, rest) = match (kind, args) {
        ("d", [key, rest @ ..]) => (Some(Press::Down(PageKey::parse(key)?)), rest),
        ("u", [key, rest @ ..]) => (Some(Press::Up(PageKey::parse(key)?)), rest),
        ("t", [x, y, rest @ ..]) => (Some(touch(x, y)?), rest),
        ("c", [x, y, rest @ ..]) => (Some(stick(x, y)?), rest),
        ("l", rest) => (Some(Press::Lift), rest),
        ("k", rest) => (None, rest),
        _ => return None,
    };
    let [ms] = rest else { return None };
    Some(Line { seq: Some(seq).filter(|seq| *seq > 0)?, press, ms: ms.parse().ok()? })
}

/// A batch's lines, each later than the one before.
fn batch(text: &str) -> Result<Vec<Line>, Failure> {
    let mut lines: Vec<Line> = Vec::new();
    for text in text.lines().filter(|text| !text.is_empty()) {
        if lines.len() == MOST_PRESS_LINES {
            return Err(Failure::TooLarge);
        }
        let read = line(text).ok_or(Failure::InvalidRequest)?;
        if lines.last().is_some_and(|last| read.seq <= last.seq || read.ms < last.ms) {
            return Err(Failure::InvalidRequest);
        }
        lines.push(read);
    }
    Ok(lines)
}

/// What one page holds, and its newest line.
struct Page {
    id: u32,
    /// The newest line applied; a repeat is dropped.
    seq: u32,
    /// When its newest line is due.
    heard: Instant,
    keys: u16,
    stick: (i16, i16),
}

#[derive(Default)]
struct Queue {
    pages: Vec<Page>,
    /// The page whose finger is down.
    holder: Option<u32>,
    /// Presses and when each is due, merged from every page.
    waiting: VecDeque<(Instant, Press)>,
}

impl Queue {
    fn keys(&self) -> u16 {
        self.pages.iter().fold(0, |all, page| all | page.keys)
    }

    fn holds(&self, at: usize) -> bool {
        let page = &self.pages[at];
        page.keys != 0 || page.stick != (0, 0) || self.holder == Some(page.id)
    }

    /// Page `at`'s `press`, kept when it changes what is held.
    fn apply(&mut self, at: usize, press: Press, due: Instant) -> bool {
        let (id, held) = (self.pages[at].id, self.keys());
        let is_kept = match press {
            Press::Down(key) => {
                self.pages[at].keys |= key.bit();
                held & key.bit() == 0
            }
            Press::Up(key) => {
                let had = self.pages[at].keys & key.bit() != 0;
                self.pages[at].keys &= !key.bit();
                had && self.keys() & key.bit() == 0
            }
            // The first finger down keeps the touch screen.
            Press::Touch { .. } if self.holder.is_some_and(|holder| holder != id) => return false,
            Press::Touch { .. } => {
                self.holder = Some(id);
                true
            }
            Press::Lift => self.holder.take_if(|holder| *holder == id).is_some(),
            Press::Stick { x, y } => {
                self.pages[at].stick = (x, y);
                true
            }
        };
        if is_kept {
            self.waiting.push_back((due, press));
        }
        true
    }

    /// Page `at` lets go of everything it holds.
    fn release(&mut self, at: usize, due: Instant) {
        let keys = self.pages[at].keys;
        for key in PageKey::ALL.into_iter().filter(|key| keys & key.bit() != 0) {
            self.apply(at, Press::Up(key), due);
        }
        self.apply(at, Press::Lift, due);
        if self.pages[at].stick != (0, 0) {
            self.apply(at, Press::Stick { x: 0, y: 0 }, due);
        }
    }

    /// The page `id`'s place, kept from now on.
    fn page(&mut self, id: u32, now: Instant) -> usize {
        let silent = |page: &Page| now.saturating_duration_since(page.heard) >= WATCHER_SILENCE;
        let holder = self.holder;
        self.pages.retain(|page| page.id == id || !silent(page) || page.keys != 0 || holder == Some(page.id));
        if let Some(at) = self.pages.iter().position(|page| page.id == id) {
            self.pages[at].heard = self.pages[at].heard.max(now);
            return at;
        }
        self.pages.push(Page { id, seq: 0, heard: now, keys: 0, stick: (0, 0) });
        self.pages.len() - 1
    }
}

/// Presses on their way to the app.
#[derive(Default)]
pub(super) struct Presses {
    queue: Mutex<Queue>,
    /// Why the app refuses page presses now.
    console_only: AtomicU8,
    /// Presses wait, so the app takes them.
    is_waiting: AtomicBool,
}

impl Presses {
    /// Notes whether presses wait, for a look without the lock.
    fn note(&self, queue: &Queue) {
        self.is_waiting.store(!queue.waiting.is_empty(), Ordering::Relaxed);
    }
}

impl State {
    /// Notes why the app refuses page presses now.
    pub fn show_console_only(&self, why: ConsoleOnly) {
        self.presses.console_only.store(why as u8, Ordering::Relaxed);
    }

    fn console_only(&self) -> ConsoleOnly {
        ConsoleOnly::of(self.presses.console_only.load(Ordering::Relaxed)).unwrap_or_default()
    }

    /// Queues watching page `id`'s batch `text`, heard at `now`.
    pub fn press(&self, id: u32, text: &str, now: Instant) -> Result<(), Fault> {
        let lines = batch(text)?;
        if !self.is_watching(id) {
            return Err(Failure::RemoteNotWatching.into());
        }
        let why = self.console_only();
        let mut queue = self.presses.queue.locked();
        let at = queue.page(id, now);
        let fresh: Vec<Line> = lines.into_iter().filter(|line| line.seq > queue.pages[at].seq).collect();
        if queue.waiting.len() + fresh.len() > MOST_WAITING {
            return Err(Failure::PressesWaiting.into());
        }
        let (mut is_refused, mut is_touch_held) = (false, false);
        for line in fresh {
            let due = now + Duration::from_millis(line.ms.into()).min(REPLAY_MOST);
            let page = &mut queue.pages[at];
            (page.seq, page.heard) = (line.seq, page.heard.max(due));
            match line.press {
                Some(press) if press.is_refused(why) => is_refused = true,
                Some(press) => is_touch_held |= !queue.apply(at, press, due),
                None => {}
            }
        }
        self.presses.note(&queue);
        drop(queue);
        if is_refused {
            return Err(Fault { failure: Failure::ConsoleOnly, detail: Some(why.word().into()) });
        }
        if is_touch_held {
            return Err(Failure::TouchHeld.into());
        }
        Ok(())
    }

    /// Hands `take` presses due by `now` until it refuses one.
    pub fn take_presses(&self, now: Instant, take: &mut dyn FnMut(Press) -> bool) {
        let mut queue = self.presses.queue.locked();
        for at in 0..queue.pages.len() {
            if queue.holds(at) && now.saturating_duration_since(queue.pages[at].heard) >= PRESS_SILENCE {
                queue.release(at, now);
            }
        }
        while let Some(&(due, press)) = queue.waiting.front() {
            if due > now || !take(press) {
                break;
            }
            queue.waiting.pop_front();
        }
        self.presses.note(&queue);
    }

    /// Whether presses wait for the app.
    pub fn has_presses(&self) -> bool {
        self.presses.is_waiting.load(Ordering::Relaxed)
    }

    /// Page `id` left: what it held lets go at once.
    pub(super) fn release_presses(&self, id: u32) {
        let mut queue = self.presses.queue.locked();
        if let Some(at) = queue.pages.iter().position(|page| page.id == id) {
            queue.release(at, Instant::now());
            queue.pages.remove(at);
        }
        self.presses.note(&queue);
    }

    /// Bytes held for presses.
    pub fn press_bytes(&self) -> usize {
        let queue = self.presses.queue.locked();
        queue.pages.capacity() * size_of::<Page>() + queue.waiting.capacity() * size_of::<(Instant, Press)>()
    }
}

#[cfg(test)]
mod tests;
