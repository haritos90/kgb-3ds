//! Light that eases out to black over a few frames.

/// A share of 255 that paints black outright.
const WHOLE: u64 = 255;

/// A fade's frames: each darkens what is shown again.
#[derive(Clone, Debug)]
pub struct Fade {
    frames: u32,
    /// Frames already darkened.
    done: u32,
}

impl Fade {
    /// Black after `frames`, darkening fastest at the start.
    pub fn new(frames: u32) -> Fade {
        Fade { frames, done: 0 }
    }

    /// Light left after `done` frames: the frames left, squared.
    fn light(&self, done: u32) -> u64 {
        let left = u64::from(self.frames.saturating_sub(done));
        left * left
    }
}

impl Iterator for Fade {
    /// The share of 255 the next frame darkens by.
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        if self.done >= self.frames {
            return None;
        }
        let (before, after) = (self.light(self.done), self.light(self.done + 1));
        self.done += 1;
        // What the frame keeps of the light before it, rounded.
        let kept = (WHOLE * after + before / 2) / before;
        Some((WHOLE - kept) as u32)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.frames.saturating_sub(self.done) as usize;
        (left, Some(left))
    }
}

impl ExactSizeIterator for Fade {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Canvas;
    use crate::palette::DARK;

    /// Eighteen vertical blanks: about 300 ms.
    const FRAMES: u32 = 18;

    /// Every channel level of every pixel, added up.
    fn light(canvas: &Canvas) -> u64 {
        let levels = |pixel: u16| u64::from(pixel >> 11) + u64::from(pixel >> 5 & 63) + u64::from(pixel & 31);
        canvas.pixels().iter().map(|pixel| levels(*pixel)).sum()
    }

    /// A screen of text, panels and an accent.
    fn drawn() -> Canvas {
        let mut canvas = Canvas::new(40, 30);
        canvas.clear(DARK.text);
        canvas.rect(0, 0, 20, 30, DARK.accent);
        canvas.rect(10, 10, 20, 10, DARK.panel);
        canvas
    }

    #[test]
    fn a_fade_takes_its_frames_and_ends_black() {
        let mut canvas = drawn();
        let fade = Fade::new(FRAMES);
        assert_eq!(fade.len(), FRAMES as usize);
        let shares: Vec<u32> = fade.collect();
        assert_eq!(shares.len(), FRAMES as usize);
        assert_eq!(shares.last(), Some(&255));
        shares.iter().for_each(|share| canvas.dim(*share));
        assert!(canvas.pixels().iter().all(|pixel| *pixel == 0));
    }

    #[test]
    fn each_frame_is_darker_and_the_first_ones_most() {
        let mut canvas = drawn();
        let start = light(&canvas);
        let faded = Fade::new(FRAMES).map(|share| {
            canvas.dim(share);
            light(&canvas)
        });
        let lights: Vec<u64> = std::iter::once(start).chain(faded).collect();
        assert!(lights.windows(2).all(|two| two[1] < two[0] || two[1] == 0), "{lights:?}");
        // Half way the light left is near a quarter.
        let half = lights[FRAMES as usize / 2] as f64 / start as f64;
        assert!((0.2..0.3).contains(&half), "{half}");
        let drops: Vec<u64> = lights.windows(2).map(|two| two[0] - two[1]).collect();
        assert!(drops[0] > drops[FRAMES as usize - 2], "{drops:?}");
    }

    #[test]
    fn an_empty_fade_shows_nothing() {
        assert_eq!(Fade::new(0).next(), None);
        assert_eq!(Fade::new(1).collect::<Vec<_>>(), [255]);
    }
}
