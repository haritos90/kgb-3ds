//! The notification LED: its patterns, and who shows them.

use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use server::lock::LockExt;

/// Frames in a pattern.
pub const FRAMES: usize = 32;
/// Ticks a frame lasts, each 1/512 second.
const TICKS: u8 = 38;
/// Repeats of the last, dark frame between rounds.
const PAUSE: u8 = 32;
/// Repeats that hold the last frame for good.
const HOLD: u8 = 0xFF;
const LIT: u8 = 0xFF;
/// The green that turns red blinks amber.
const AMBER_GREEN: u8 = 0x50;
/// Frames a blink stays lit, and stays dark.
const BLINK: usize = 4;
/// Bytes the call sends: four of header, three colours.
pub const PATTERN_BYTES: usize = 4 + 3 * FRAMES;

/// What the LED shows as work ends or asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glow {
    /// An install waits for an answer: one blue blink.
    Asks,
    /// Everything went well: two green blinks.
    Done,
    /// Something failed: three amber blinks.
    Failed,
}

/// A pattern as `MCUHWC_SetInfoLedPattern` takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pattern {
    /// Ticks one frame lasts.
    pub ticks: u8,
    /// Ticks of fading between frames; none switches at once.
    pub fade: u8,
    /// Repeats of the last frame before a round starts again.
    pub repeats: u8,
    pub red: [u8; FRAMES],
    pub green: [u8; FRAMES],
    pub blue: [u8; FRAMES],
}

/// The frames of `count` blinks; the chip skips frame 0.
const fn blinks(count: usize) -> [bool; FRAMES] {
    let mut lit = [false; FRAMES];
    let mut at = 1;
    while at < 1 + count * 2 * BLINK {
        lit[at] = (at - 1) % (2 * BLINK) < BLINK;
        at += 1;
    }
    lit
}

/// `level` in the frames `lit` holds, dark in the rest.
const fn colour(lit: [bool; FRAMES], level: u8) -> [u8; FRAMES] {
    let mut frames = [0; FRAMES];
    let mut at = 0;
    while at < FRAMES {
        if lit[at] {
            frames[at] = level;
        }
        at += 1;
    }
    frames
}

impl Pattern {
    /// Dark in every frame, held for good.
    pub const OFF: Pattern =
        Pattern { ticks: TICKS, fade: 0, repeats: HOLD, red: [0; FRAMES], green: [0; FRAMES], blue: [0; FRAMES] };

    /// The pattern that shows `glow`, round after round.
    pub const fn of(glow: Glow) -> Pattern {
        let round = Pattern { repeats: PAUSE, ..Pattern::OFF };
        match glow {
            Glow::Asks => Pattern { blue: colour(blinks(1), LIT), ..round },
            Glow::Done => Pattern { green: colour(blinks(2), LIT), ..round },
            // Red alone reads as a low battery; add green.
            Glow::Failed => Pattern { red: colour(blinks(3), LIT), green: colour(blinks(3), AMBER_GREEN), ..round },
        }
    }

    /// The bytes sent: header, then red, green, blue.
    pub fn bytes(&self) -> [u8; PATTERN_BYTES] {
        let mut bytes = [0; PATTERN_BYTES];
        bytes[..4].copy_from_slice(&[self.ticks, self.fade, self.repeats, 0]);
        bytes[4..4 + FRAMES].copy_from_slice(&self.red);
        bytes[4 + FRAMES..4 + 2 * FRAMES].copy_from_slice(&self.green);
        bytes[4 + 2 * FRAMES..].copy_from_slice(&self.blue);
        bytes
    }
}

/// The pattern wanted, and the worker's calls that show it.
pub struct Led {
    /// Locked for a copy only, so the screen thread may.
    wanted: Mutex<Pattern>,
    /// The pattern last sent; locked across each call.
    shown: Mutex<Pattern>,
    /// A call failed: the worker makes no other.
    has_failed: AtomicBool,
}

impl Led {
    /// Nothing wanted, nothing shown.
    pub const fn dark() -> Led {
        Led { wanted: Mutex::new(Pattern::OFF), shown: Mutex::new(Pattern::OFF), has_failed: AtomicBool::new(false) }
    }

    /// Notes what to show; the worker's next `follow` sends it.
    pub fn want(&self, pattern: &Pattern) {
        *self.wanted.locked() = *pattern;
    }

    /// Sends a changed pattern; tells the first failure, then rests.
    pub fn follow(&self, send: impl FnOnce(&Pattern) -> io::Result<()>) -> Option<io::Error> {
        if self.has_failed.load(Ordering::Relaxed) {
            return None;
        }
        let error = self.send_changed(send).err()?;
        self.has_failed.store(true, Ordering::Relaxed);
        Some(error)
    }

    /// Puts it out now; a late `follow` lights nothing.
    pub fn clear(&self, send: impl FnOnce(&Pattern) -> io::Result<()>) {
        self.want(&Pattern::OFF);
        // Nothing is left to try.
        self.send_changed(send).ok();
    }

    fn send_changed(&self, send: impl FnOnce(&Pattern) -> io::Result<()>) -> io::Result<()> {
        let mut shown = self.shown.locked();
        let wanted = *self.wanted.locked();
        if *shown != wanted {
            send(&wanted)?;
            *shown = wanted;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
