//! Pictures of both screens, laid out as screenshots save them.

use std::sync::Arc;

use super::Picture;
use crate::canvas::unpack;
use crate::screens::{BOTTOM, TOP};

const TOP_WIDTH: usize = TOP.0 as usize;
const TOP_HEIGHT: usize = TOP.1 as usize;
const TOP_PIXELS: usize = TOP_WIDTH * TOP_HEIGHT;
const BOTTOM_WIDTH: usize = BOTTOM.0 as usize;
const BOTTOM_HEIGHT: usize = BOTTOM.1 as usize;
const BOTTOM_PIXELS: usize = BOTTOM_WIDTH * BOTTOM_HEIGHT;
/// Each bar beside the narrower bottom screen.
const BAR_WIDTH: usize = (TOP_WIDTH - BOTTOM_WIDTH) / 2;
/// Rows below the top screen where chroma may bleed.
const TOP_SEAM: usize = 2;
/// Columns beside the bottom screen where chroma may bleed.
const BAR_SEAM: usize = 9;
/// Outer bar width inspected clear of the horizontal seam.
const OUTER_BAR: usize = BAR_WIDTH - BAR_SEAM;
/// Five outer-bar sample coordinates, clear of every seam.
const REF_SAMPLES: [(usize, usize); 5] = [(4, 280), (4, 360), (4, 440), (395, 320), (395, 400)];
/// Largest RGB8 channel gap allowed in outer bars.
const MAX_BAR_DIFF: u32 = 18;
/// Largest average RGB8 channel gap across outer bars.
const MAX_BAR_MEAN: u64 = 1;
/// A five-times-smaller screenshot of both 3DS screens.
const THUMB_WIDTH: usize = TOP_WIDTH / 5;
const THUMB_HEIGHT: usize = TOP_HEIGHT / 5;
const THUMB_BOTTOM_WIDTH: usize = BOTTOM_WIDTH / 5;
const THUMB_BAR_WIDTH: usize = (THUMB_WIDTH - THUMB_BOTTOM_WIDTH) / 2;
/// One screen of a stacked DS screenshot.
const DS_WIDTH: usize = 256;
const DS_HEIGHT: usize = 192;

/// Median value of five channel readings.
fn median_of_five(mut values: [u32; 5]) -> u32 {
    values.sort_unstable();
    values[2]
}

/// Largest 8-bit channel gap from a reference colour.
fn channel_gap(pixel: u16, reference: (u32, u32, u32)) -> u32 {
    let (red, green, blue) = unpack(pixel);
    red.abs_diff(reference.0).max(green.abs_diff(reference.1)).max(blue.abs_diff(reference.2))
}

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

    /// Per-channel median of five outer-bar samples.
    fn bar_reference(&self) -> (u32, u32, u32) {
        let samples = REF_SAMPLES.map(|(x, y)| unpack(self.pixels[y * TOP_WIDTH + x]));
        (
            median_of_five(samples.map(|sample| sample.0)),
            median_of_five(samples.map(|sample| sample.1)),
            median_of_five(samples.map(|sample| sample.2)),
        )
    }

    /// Whether it holds both screens as `from_screens` lays them out.
    pub fn is_screens(&self) -> bool {
        if (self.width, self.height) != (TOP_WIDTH, TOP_HEIGHT + BOTTOM_HEIGHT) {
            return false;
        }
        let reference = self.bar_reference();
        let (mut total, mut count) = (0u64, 0u64);
        for row in self.rows().skip(TOP_HEIGHT + TOP_SEAM) {
            for side in [&row[..OUTER_BAR], &row[TOP_WIDTH - OUTER_BAR..]] {
                for &pixel in side {
                    let gap = channel_gap(pixel, reference);
                    if gap > MAX_BAR_DIFF {
                        return false;
                    }
                    total += u64::from(gap);
                    count += 1;
                }
            }
        }
        if total > count * MAX_BAR_MEAN {
            return false;
        }
        let differs = |pixel: &u16| channel_gap(*pixel, reference) > MAX_BAR_DIFF;
        let has_top = self.pixels[..TOP_PIXELS].iter().any(differs);
        let has_bottom =
            self.rows().skip(TOP_HEIGHT).any(|row| row[BAR_WIDTH..BAR_WIDTH + BOTTOM_WIDTH].iter().any(differs));
        has_top || has_bottom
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

    /// A 4:2:0 JPEG of 400x480 with vivid screens.
    fn jpeg_dual_screen() -> Vec<u8> {
        let segment = |marker: u8, body: &[u8]| {
            let len = u16::try_from(body.len() + 2).unwrap().to_be_bytes();
            [&[0xFF, marker], len.as_slice(), body].concat()
        };
        let table = |class: u8, symbols: &[u8], counts: &[u8]| {
            let counts = counts.iter().copied().chain(std::iter::repeat(0)).take(16);
            segment(0xC4, &[class].into_iter().chain(counts).chain(symbols.iter().copied()).collect::<Vec<u8>>())
        };
        let mut bits: Vec<bool> = Vec::new();
        let mut push = |value: u32, count: u32| {
            (0..count).rev().for_each(|shift| bits.push((value >> shift) & 1 == 1));
        };
        let mut prev = [0i32; 3];
        let mut emit = |component: usize, level: i32| {
            let diff = level - prev[component];
            prev[component] = level;
            if diff == 0 {
                push(0, 1);
            } else {
                let category = 32 - diff.unsigned_abs().leading_zeros();
                if category < 8 {
                    push(0b1000 + category - 1, 4);
                } else {
                    push(0b11110, 5);
                }
                let coded = if diff > 0 { diff as u32 } else { (diff - 1) as u32 & ((1 << category) - 1) };
                push(coded, category);
            }
            push(0, 1);
        };
        for mcu_y in 0..30 {
            for mcu_x in 0..25 {
                let (luma, chroma) = if mcu_y < 15 {
                    ([40, 40, 40, 40], [-70, 110])
                } else if !(2..23).contains(&mcu_x) {
                    ([-128, -128, -128, -128], [0, 0])
                } else if mcu_x == 2 {
                    ([-128, 50, -128, 50], [-60, 90])
                } else if mcu_x == 22 {
                    ([50, -128, 50, -128], [-60, 90])
                } else {
                    ([50, 50, 50, 50], [-60, 90])
                };
                luma.into_iter().for_each(|val| emit(0, val));
                emit(1, chroma[0]);
                emit(2, chroma[1]);
            }
        }
        bits.resize(bits.len().next_multiple_of(8), true);
        let mut scan = Vec::new();
        for chunk in bits.chunks(8) {
            let byte = chunk.iter().fold(0u8, |acc, &bit| (acc << 1) | u8::from(bit));
            scan.push(byte);
            if byte == 0xFF {
                scan.push(0x00);
            }
        }
        let steps = [vec![0u8], vec![8; 64]].concat();
        let frame = [8, 1, 0xE0, 1, 0x90, 3, 1, 0x22, 0, 2, 0x11, 0, 3, 0x11, 0];
        [
            vec![0xFF, 0xD8],
            segment(0xDB, &steps),
            segment(0xC0, &frame),
            table(0x00, &[0, 1, 2, 3, 4, 5, 6, 7, 8], &[1, 0, 0, 7, 1]),
            table(0x10, &[0], &[1]),
            segment(0xDA, &[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]),
            scan,
            vec![0xFF, 0xD9],
        ]
        .concat()
    }

    #[test]
    fn jpeg_dual_screen_with_seam_bleed_is_recognized_and_split() {
        let picture = crate::picture::decode(&jpeg_dual_screen(), MATTE).unwrap();
        assert_eq!((picture.width, picture.height), (TOP_WIDTH, TOP_HEIGHT + BOTTOM_HEIGHT));
        // Row 240 bleeds red from the top screen.
        assert_ne!(picture.pixels[TOP_PIXELS], picture.pixels[(TOP_HEIGHT + BOTTOM_HEIGHT / 2) * TOP_WIDTH + 4]);
        assert!(picture.is_screens());
        let split = picture.into_screens().unwrap();
        assert_eq!((split.top.len(), split.bottom.len()), (TOP_PIXELS, BOTTOM_PIXELS));
    }

    #[test]
    fn non_dual_screen_pictures_of_screen_size_stay_whole() {
        let total = TOP_WIDTH * (TOP_HEIGHT + BOTTOM_HEIGHT);
        // Solid single-colour pictures are not dual-screen screenshots.
        for color in [0x000000, MATTE, SKY, 0xFFFFFF] {
            let solid = Picture::from_pixels(TOP_WIDTH, TOP_HEIGHT + BOTTOM_HEIGHT, vec![pack(color); total]).unwrap();
            assert!(!solid.is_screens(), "solid {color:06x}");
        }
        // Subtle vertical gradient inside the lower half.
        let mut grad = vec![pack(SKY); total];
        for y in TOP_HEIGHT..TOP_HEIGHT + BOTTOM_HEIGHT {
            let shade = ((y - TOP_HEIGHT) * 16 / BOTTOM_HEIGHT) as u32;
            let pixel = pack(shade << 16 | shade << 8 | shade);
            grad[y * TOP_WIDTH..(y + 1) * TOP_WIDTH].fill(pixel);
        }
        assert!(!Picture::from_pixels(TOP_WIDTH, TOP_HEIGHT + BOTTOM_HEIGHT, grad).unwrap().is_screens());
        // Different left and right sidebar colours.
        let (top, bottom) = screens();
        let mut mismatched = Picture::from_screens(&top, &bottom, MATTE).unwrap();
        for y in TOP_HEIGHT..TOP_HEIGHT + BOTTOM_HEIGHT {
            mismatched.pixels[y * TOP_WIDTH + TOP_WIDTH - BAR_WIDTH..y * TOP_WIDTH + TOP_WIDTH].fill(pack(0x282828));
        }
        assert!(!mismatched.is_screens());
    }

    #[test]
    fn bar_reference_median_tolerates_single_lsb_perturbation() {
        let (top, bottom) = screens();
        for (x, y, perturbed) in [(4, 360, 0x000400), (4, 360, 0x080000), (395, 400, 0x000400)] {
            let mut both = Picture::from_screens(&top, &bottom, 0x000000).unwrap();
            both.pixels[y * TOP_WIDTH + x] = pack(perturbed);
            assert!(both.is_screens(), "1-LSB noise at ({x}, {y}) with {perturbed:06x}");
        }
        // A drawn mark at the sample point fails.
        let mut marked = Picture::from_screens(&top, &bottom, 0x000000).unwrap();
        marked.pixels[360 * TOP_WIDTH + 4] = pack(SKY);
        assert!(!marked.is_screens());
    }
}
