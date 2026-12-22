//! Pictures of both screens, laid out as screenshots save them.

use std::sync::Arc;

use super::Picture;
use crate::screens::{BOTTOM, TOP};

const TOP_WIDTH: usize = TOP.0 as usize;
const TOP_HEIGHT: usize = TOP.1 as usize;
const TOP_PIXELS: usize = TOP_WIDTH * TOP_HEIGHT;
const BOTTOM_WIDTH: usize = BOTTOM.0 as usize;
const BOTTOM_HEIGHT: usize = BOTTOM.1 as usize;
const BOTTOM_PIXELS: usize = BOTTOM_WIDTH * BOTTOM_HEIGHT;
/// Each bar beside the narrower bottom screen.
const BAR_WIDTH: usize = (TOP_WIDTH - BOTTOM_WIDTH) / 2;

/// Each screen of a picture of both, as RGB565 rows.
#[derive(Debug)]
pub struct Screens {
    pub top: Arc<[u16]>,
    pub bottom: Arc<[u16]>,
}

impl Screens {
    /// Each screen of a pair saved apart, both filling theirs.
    pub fn of_pair(top: &Picture, bottom: &Picture) -> Option<Screens> {
        let pixels = |picture: &Picture| Arc::from(picture.pixels.as_slice());
        (top.is_size(TOP) && bottom.is_size(BOTTOM)).then(|| Screens { top: pixels(top), bottom: pixels(bottom) })
    }
}

impl Picture {
    /// Whether it is `w` by `h` pixels, as a screen.
    pub fn is_size(&self, (w, h): (i32, i32)) -> bool {
        (self.width, self.height) == (w as usize, h as usize)
    }

    /// Whether it holds both screens as `from_screens` lays them out.
    pub fn is_screens(&self) -> bool {
        let is_sized = (self.width, self.height) == (TOP_WIDTH, TOP_HEIGHT + BOTTOM_HEIGHT);
        // Both bars are one colour, as nothing else draws there.
        let color = self.pixels.get(TOP_PIXELS);
        let mut bars =
            self.rows().skip(TOP_HEIGHT).flat_map(|row| [&row[..BAR_WIDTH], &row[BAR_WIDTH + BOTTOM_WIDTH..]]);
        is_sized && bars.all(|bar| bar.iter().all(|pixel| Some(pixel) == color))
    }

    /// Each screen's rows; a picture not of both comes back.
    pub fn into_screens(mut self) -> Result<Screens, Picture> {
        if !self.is_screens() {
            return Err(self);
        }
        // The bottom screen's rows close up behind the top's.
        for y in 0..BOTTOM_HEIGHT {
            let from = TOP_PIXELS + y * TOP_WIDTH + BAR_WIDTH;
            self.pixels.copy_within(from..from + BOTTOM_WIDTH, TOP_PIXELS + y * BOTTOM_WIDTH);
        }
        let (top, bottom) = self.pixels.split_at(TOP_PIXELS);
        Ok(Screens { top: top.into(), bottom: bottom[..BOTTOM_PIXELS].into() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{Canvas, pack};

    const MATTE: u32 = 0x202020;
    const SKY: u32 = 0x3070C0;
    const GRASS: u32 = 0x40A040;

    /// Two screens, each with a mark in its corners.
    fn screens() -> (Canvas, Canvas) {
        let (mut top, mut bottom) = (Canvas::new(TOP.0, TOP.1), Canvas::new(BOTTOM.0, BOTTOM.1));
        top.clear(SKY);
        bottom.clear(GRASS);
        for canvas in [&mut top, &mut bottom] {
            canvas.rect(0, 0, 3, 2, MATTE);
            canvas.rect(canvas.w - 2, canvas.h - 3, 2, 3, SKY ^ GRASS);
        }
        (top, bottom)
    }

    /// A screen's pixels, row after row from the top.
    fn rows(canvas: &Canvas) -> Vec<u16> {
        (0..canvas.h).flat_map(|y| (0..canvas.w).map(move |x| canvas.pixel(x, y))).collect()
    }

    #[test]
    fn a_screenshot_of_both_splits_into_each_screen() {
        let (top, bottom) = screens();
        // Bars of any one colour, such as black or grey.
        for bars in [MATTE, 0x000000, 0x7F7F7F] {
            let screens = Picture::from_screens(&top, &bottom, bars).unwrap().into_screens().unwrap();
            assert_eq!(*screens.top, *rows(&top));
            assert_eq!(*screens.bottom, *rows(&bottom));
        }
    }

    #[test]
    fn a_pair_saved_apart_makes_both_screens_when_each_fills_its_own() {
        let (top, bottom) = screens();
        let alone = |canvas: &Canvas| Picture::from_screens(canvas, &Canvas::new(canvas.w, 0), MATTE).unwrap();
        let screens = Screens::of_pair(&alone(&top), &alone(&bottom)).unwrap();
        assert_eq!((&*screens.top, &*screens.bottom), (&*rows(&top), &*rows(&bottom)));
        assert!(Screens::of_pair(&alone(&bottom), &alone(&top)).is_none());
        assert!(Screens::of_pair(&alone(&top), &alone(&top)).is_none());
    }

    #[test]
    fn other_pictures_stay_whole() {
        let (top, bottom) = screens();
        let mut both = Picture::from_screens(&top, &bottom, MATTE).unwrap();
        assert!(both.is_screens());
        // A bar in two colours is part of a picture.
        for at in [TOP_PIXELS + 3 * TOP_WIDTH + 1, both.pixels.len() - 1] {
            let kept = std::mem::replace(&mut both.pixels[at], pack(SKY));
            assert!(!both.is_screens(), "a mark at {at}");
            both.pixels[at] = kept;
        }
        let single = Picture::from_screens(&top, &Canvas::new(TOP.0, 0), MATTE).unwrap();
        let wider = Picture::from_screens(&top, &Canvas::new(TOP.0 + 2, BOTTOM.1), MATTE).unwrap();
        for picture in [single, wider] {
            let size = (picture.width, picture.height);
            assert_eq!(picture.into_screens().unwrap_err().width, size.0, "{size:?}");
        }
    }
}
