//! The reader's thread: newest picture in, what it saw out.

use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use server::lock::{CondvarExt, LockExt};
use ui::model::Corner;
use ui::qr::{Grey, NoCode, Point, Polarity, Scanner};

use crate::period::SCAN_PATIENCE;
use crate::platform::{HEIGHT, PIXELS, Picture, WIDTH, luminance};

#[cfg(test)]
mod tests;

/// How each line of links starts, in any letter case.
const LINK_STARTS: [&str; 2] = ["http://", "https://"];

/// What one read of a picture saw, weakest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Seen {
    NotFound,
    /// Marks found, but the code did not read.
    Unreadable,
    /// A code whose content the reader does not take.
    Refused,
    /// A code read whose text is not links alone.
    NoLink,
}

impl Seen {
    /// The hint a read gives; none for a dropped read.
    pub fn of(no_code: NoCode) -> Option<Seen> {
        match no_code {
            NoCode::Stopped => None,
            NoCode::Refused(_) => Some(Seen::Refused),
            NoCode::Unreadable => Some(Seen::Unreadable),
            NoCode::NotFound | NoCode::Unfit => Some(Seen::NotFound),
        }
    }
}

/// Whether every line but blank ones starts as a link.
pub fn holds_links(text: &str) -> bool {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty()).peekable();
    let is_link = |line: &str| {
        LINK_STARTS.iter().any(|start| line.get(..start.len()).is_some_and(|head| head.eq_ignore_ascii_case(start)))
    };
    lines.peek().is_some() && lines.all(is_link)
}

/// A code read: its text, its corners and its picture.
#[derive(Clone, Debug)]
pub struct Found {
    pub text: String,
    pub corners: [Corner; 4],
    pub picture: Picture,
}

/// A reader's point as a pixel of the top screen.
pub fn corner(point: Point) -> Corner {
    Corner { x: point.x.round() as i32, y: point.y.round() as i32 }
}

/// Which polarity reads next.
#[derive(Default)]
pub struct Cadence {
    is_light_next: bool,
}

impl Cadence {
    pub fn polarity(&self) -> Polarity {
        if self.is_light_next { Polarity::LightOnDark } else { Polarity::DarkOnLight }
    }

    /// A read ended: the other polarity reads next.
    pub fn finished(&mut self) {
        self.is_light_next = !self.is_light_next;
    }
}

/// Whether a read goes on, `read_for` after it began.
pub fn keeps_going(is_leaving: bool, has_newer: bool, read_for: Duration) -> bool {
    !is_leaving && (!has_newer || read_for < SCAN_PATIENCE)
}

/// What the screen and the reader's thread share.
#[derive(Default)]
pub struct Exchange {
    slot: Mutex<Slot>,
    /// Wakes the reader: a picture came, or the screen left.
    wake: Condvar,
}

#[derive(Default)]
struct Slot {
    /// The newest picture not yet read.
    waiting: Option<Picture>,
    is_leaving: bool,
    /// Last seen per polarity: dark on light, light on dark.
    seen: [Option<Seen>; 2],
    found: Option<Found>,
    /// Reads finished, so the screen knows to draw.
    reads: u64,
}

impl Exchange {
    /// Offers the newest picture; an unread older one gives way.
    pub fn offer(&self, picture: Picture) {
        self.slot.locked().waiting = Some(picture);
        self.wake.notify_all();
    }

    /// Ends the reader; it lets go of everything.
    pub fn leave(&self) {
        let mut slot = self.slot.locked();
        (slot.is_leaving, slot.waiting) = (true, None);
        drop(slot);
        self.wake.notify_all();
    }

    pub fn is_leaving(&self) -> bool {
        self.slot.locked().is_leaving
    }

    /// The next picture to read; none once leaving.
    pub fn next(&self) -> Option<Picture> {
        let mut slot = self.slot.locked();
        while !slot.is_leaving && slot.waiting.is_none() {
            slot = self.wake.wait_locked(slot);
        }
        slot.waiting.take().filter(|_| !slot.is_leaving)
    }

    fn keeps_going(&self, began: Instant) -> bool {
        let slot = self.slot.locked();
        keeps_going(slot.is_leaving, slot.waiting.is_some(), began.elapsed())
    }

    /// Keeps what a finished read of `polarity` gave.
    pub fn tell(&self, polarity: Polarity, outcome: Result<Found, Seen>) {
        let mut slot = self.slot.locked();
        match outcome {
            Ok(found) => slot.found = Some(found),
            Err(seen) => {
                let last = &mut slot.seen[usize::from(polarity == Polarity::LightOnDark)];
                // A blurred read of the same code keeps its hint.
                if !(seen == Seen::Unreadable && *last == Some(Seen::NoLink)) {
                    *last = Some(seen);
                }
            }
        }
        slot.reads += 1;
    }

    /// The strongest of what each polarity saw last.
    pub fn hint(&self) -> Option<Seen> {
        self.slot.locked().seen.into_iter().flatten().max()
    }

    pub fn take_found(&self) -> Option<Found> {
        self.slot.locked().found.take()
    }

    pub fn reads(&self) -> u64 {
        self.slot.locked().reads
    }
}

/// Reads pictures until a code reads or the screen leaves.
pub fn read(exchange: &Exchange) {
    let mut scanner = Scanner::new(WIDTH, HEIGHT);
    let mut grey = vec![0; PIXELS];
    let mut cadence = Cadence::default();
    while let Some(picture) = exchange.next() {
        luminance(&picture.pixels, &mut grey);
        let (polarity, began) = (cadence.polarity(), Instant::now());
        let shown = Grey { pixels: &grey, width: WIDTH, height: HEIGHT };
        let outcome = match scanner.scan_while(shown, polarity, &mut || exchange.keeps_going(began)) {
            Ok(code) if holds_links(code.text) => {
                Ok(Found { text: code.text.to_string(), corners: code.corners.map(corner), picture })
            }
            // Its text goes no further than this thread.
            Ok(_) => Err(Seen::NoLink),
            Err(no_code) => match Seen::of(no_code) {
                Some(seen) => Err(seen),
                // Dropped for a newer picture: the same polarity reads it.
                None => continue,
            },
        };
        let is_found = outcome.is_ok();
        exchange.tell(polarity, outcome);
        if is_found {
            return;
        }
        cadence.finished();
    }
}
