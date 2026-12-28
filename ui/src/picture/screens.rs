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
/// A five-times-smaller screenshot of both 3DS screens.
const THUMB_WIDTH: usize = TOP_WIDTH / 5;
const THUMB_HEIGHT: usize = TOP_HEIGHT / 5;
const THUMB_BOTTOM_WIDTH: usize = BOTTOM_WIDTH / 5;
const THUMB_BAR_WIDTH: usize = (THUMB_WIDTH - THUMB_BOTTOM_WIDTH) / 2;
/// One screen of a stacked DS screenshot.
const DS_WIDTH: usize = 256;
const DS_HEIGHT: usize = 192;

/// A cropped rectangle within a picture.
#[derive(Clone, Copy)]
struct Area {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
}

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

    fn crop(&self, area: Area) -> Picture {
        let mut pixels = Vec::with_capacity(area.width * area.height);
        for row in self.rows().skip(area.top).take(area.height) {
            pixels.extend_from_slice(&row[area.left..area.left + area.width]);
        }
        Picture { width: area.width, height: area.height, pixels }
    }

    /// Splits a full-size 3DS screenshot into both screens.
    fn extract_screens(mut self) -> Screens {
        // The bottom screen's rows close up behind the top's.
        for y in 0..BOTTOM_HEIGHT {
            let from = TOP_PIXELS + y * TOP_WIDTH + BAR_WIDTH;
            self.pixels.copy_within(from..from + BOTTOM_WIDTH, TOP_PIXELS + y * BOTTOM_WIDTH);
        }
        let (top, bottom) = self.pixels.split_at(TOP_PIXELS);
        Screens { top: top.into(), bottom: bottom[..BOTTOM_PIXELS].into() }
    }

    /// Each screen's rows; a picture not of both comes back.
    pub fn into_screens(self) -> Result<Screens, Picture> {
        if !self.is_screens() {
            return Err(self);
        }
        Ok(self.extract_screens())
    }

    /// Splits a known 3DS screenshot, full-size or five-times shrunk.
    pub fn split_3ds(self, matte: u32) -> Result<Screens, Picture> {
        if (self.width, self.height) == (TOP_WIDTH, TOP_HEIGHT + BOTTOM_HEIGHT) {
            return Ok(self.extract_screens());
        }
        if (self.width, self.height) == (THUMB_WIDTH, THUMB_HEIGHT * 2) {
            let upper = Area { left: 0, top: 0, width: THUMB_WIDTH, height: THUMB_HEIGHT };
            let lower =
                Area { left: THUMB_BAR_WIDTH, top: THUMB_HEIGHT, width: THUMB_BOTTOM_WIDTH, height: THUMB_HEIGHT };
            let top = self.crop(upper).fill(TOP_WIDTH, TOP_HEIGHT, matte).into();
            let bottom = self.crop(lower).fill(BOTTOM_WIDTH, BOTTOM_HEIGHT, matte).into();
            return Ok(Screens { top, bottom });
        }
        Err(self)
    }

    /// Splits a stacked DS screenshot onto both 3DS screens.
    pub fn split_ds(self, matte: u32) -> Result<Screens, Picture> {
        if (self.width, self.height) != (DS_WIDTH, DS_HEIGHT * 2) {
            return Err(self);
        }
        let upper = Area { left: 0, top: 0, width: DS_WIDTH, height: DS_HEIGHT };
        let lower = Area { left: 0, top: DS_HEIGHT, width: DS_WIDTH, height: DS_HEIGHT };
        let top = self.crop(upper).fill(TOP_WIDTH, TOP_HEIGHT, matte).into();
        let bottom = self.crop(lower).fill(BOTTOM_WIDTH, BOTTOM_HEIGHT, matte).into();
        Ok(Screens { top, bottom })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{Canvas, pack};

    const MATTE: u32 = 0x202020;
    const SKY: u32 = 0x3070C0;
    const GRASS: u32 = 0x40A040;
    const SUN: u32 = 0xE0A020;
    const PLUM: u32 = 0x9030B0;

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

    #[test]
    fn split_3ds_splits_full_size_without_bar_checks() {
        let (top, bottom) = screens();
        let mut both = Picture::from_screens(&top, &bottom, 0x000000).unwrap();
        // Noisy sidebars still split when the source is 3DS.
        both.pixels[TOP_PIXELS] = pack(SUN);
        both.pixels[TOP_PIXELS + 10 * TOP_WIDTH + 5] = pack(PLUM);
        *both.pixels.last_mut().unwrap() = pack(SKY);
        let split = both.split_3ds(MATTE).unwrap();
        assert_eq!(*split.top, *rows(&top));
        assert_eq!(*split.bottom, *rows(&bottom));
    }

    #[test]
    fn split_3ds_scales_five_times_smaller_thumbnails() {
        let mut pixels = vec![pack(PLUM); 80 * 96];
        for y in 0..48 {
            for x in 0..80 {
                pixels[y * 80 + x] = pack(if x < 40 { SKY } else { SUN });
            }
        }
        for y in 48..96 {
            for x in 8..72 {
                pixels[y * 80 + x] = pack(GRASS);
            }
        }
        let thumb = Picture::from_pixels(80, 96, pixels).unwrap();
        let split = thumb.split_3ds(MATTE).unwrap();
        assert_eq!((split.top.len(), split.bottom.len()), (TOP_PIXELS, BOTTOM_PIXELS));
        assert_eq!(split.top[0], pack(SKY));
        assert_eq!(split.top[TOP_WIDTH - 1], pack(SUN));
        assert_eq!(split.top[(TOP_HEIGHT - 1) * TOP_WIDTH], pack(SKY));
        assert_eq!(split.top[TOP_PIXELS - 1], pack(SUN));
        assert!(split.bottom.iter().all(|&pixel| pixel == pack(GRASS)), "bottom excludes thumbnail bars");
    }

    #[test]
    fn split_3ds_returns_other_sizes_whole() {
        for (width, height) in [(400, 240), (320, 240), (256, 384), (402, 480)] {
            let picture = Picture::from_pixels(width, height, vec![pack(SKY); width * height]).unwrap();
            let back = picture.split_3ds(MATTE).unwrap_err();
            assert_eq!((back.width, back.height), (width, height));
        }
    }

    #[test]
    fn split_ds_frames_top_with_matte_pillars_and_fills_bottom() {
        let mut pixels = vec![0u16; 256 * 384];
        for y in 0..192 {
            for x in 0..256 {
                pixels[y * 256 + x] = pack(if x < 128 { SKY } else { SUN });
            }
        }
        for y in 192..384 {
            for x in 0..256 {
                pixels[y * 256 + x] = pack(if y < 288 { GRASS } else { PLUM });
            }
        }
        let stacked = Picture::from_pixels(256, 384, pixels).unwrap();
        let split = stacked.split_ds(MATTE).unwrap();
        assert_eq!((split.top.len(), split.bottom.len()), (TOP_PIXELS, BOTTOM_PIXELS));
        let matte = pack(MATTE);
        for y in 0..TOP_HEIGHT {
            let row = &split.top[y * TOP_WIDTH..(y + 1) * TOP_WIDTH];
            assert!(row[..BAR_WIDTH].iter().all(|&pixel| pixel == matte), "left pillar at row {y}");
            assert!(row[TOP_WIDTH - BAR_WIDTH..].iter().all(|&pixel| pixel == matte), "right pillar at row {y}");
            assert_eq!(row[BAR_WIDTH], pack(SKY), "top left edge at row {y}");
            assert_eq!(row[TOP_WIDTH - BAR_WIDTH - 1], pack(SUN), "top right edge at row {y}");
        }
        assert_eq!(split.bottom[0], pack(GRASS));
        assert_eq!(split.bottom[BOTTOM_WIDTH - 1], pack(GRASS));
        assert_eq!(split.bottom[(BOTTOM_HEIGHT - 1) * BOTTOM_WIDTH], pack(PLUM));
        assert_eq!(split.bottom[BOTTOM_PIXELS - 1], pack(PLUM));
    }

    #[test]
    fn split_ds_returns_other_sizes_whole() {
        for (width, height) in [(256, 192), (400, 480), (256, 400), (80, 96)] {
            let picture = Picture::from_pixels(width, height, vec![pack(SKY); width * height]).unwrap();
            let back = picture.split_ds(MATTE).unwrap_err();
            assert_eq!((back.width, back.height), (width, height));
        }
    }
}
