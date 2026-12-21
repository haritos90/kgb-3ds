//! The notification LED's patterns, as the MCU takes them.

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

/// What the LED shows once work ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glow {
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

#[cfg(test)]
mod tests;
