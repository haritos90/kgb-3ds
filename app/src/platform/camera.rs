//! The outer camera as the scan screen sees it.

use std::sync::Arc;

use server::failure::Fault;

/// A picture's size: the top screen's.
pub const WIDTH: usize = 400;
pub const HEIGHT: usize = 240;
pub const PIXELS: usize = WIDTH * HEIGHT;
/// Buffer errors in a row the camera recovers from.
pub const RECOVERIES: u32 = 8;

/// A whole picture as RGB565 rows, numbered from one.
#[derive(Clone, Debug)]
pub struct Picture {
    pub seq: u64,
    pub pixels: Arc<[u16]>,
}

/// Why the camera stopped by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// HOME, sleep or the app's exit stopped it.
    Halted,
    Failed(Fault),
}

/// The running outer camera; dropping it stops the camera.
pub trait Camera: Send {
    /// The newest whole picture, once one came.
    fn newest(&self) -> Option<Picture>;
    /// Why it stopped, once it did.
    fn ended(&self) -> Option<Ended>;
}

/// Buffer errors since the last whole picture.
#[derive(Default)]
pub struct Recoveries {
    in_a_row: u32,
}

impl Recoveries {
    /// A picture came whole.
    pub fn received(&mut self) {
        self.in_a_row = 0;
    }

    /// A buffer error: whether to recover once more.
    pub fn may_recover(&mut self) -> bool {
        self.in_a_row += 1;
        self.in_a_row <= RECOVERIES
    }
}

/// Rec. 601 luma weights, scaled so that white gives 255.
const RED: u32 = 630;
const GREEN: u32 = 608;
const BLUE: u32 = 240;

/// Each RGB565 pixel's luminance byte.
#[optimize(speed)]
pub fn luminance(pixels: &[u16], grey: &mut [u8]) {
    for (shade, pixel) in grey.iter_mut().zip(pixels) {
        let pixel = u32::from(*pixel);
        let (red, green, blue) = (pixel >> 11, (pixel >> 5) & 0x3F, pixel & 0x1F);
        *shade = ((RED * red + GREEN * green + BLUE * blue + 128) >> 8) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb565(red: u16, green: u16, blue: u16) -> u16 {
        red << 11 | green << 5 | blue
    }

    fn shade(pixel: u16) -> u8 {
        let mut grey = [0];
        luminance(&[pixel], &mut grey);
        grey[0]
    }

    #[test]
    fn white_and_black_take_the_whole_range() {
        assert_eq!(shade(rgb565(31, 63, 31)), 255);
        assert_eq!(shade(0), 0);
    }

    #[test]
    fn green_weighs_most_and_blue_least() {
        let (red, green, blue) = (shade(rgb565(31, 0, 0)), shade(rgb565(0, 63, 0)), shade(rgb565(0, 0, 31)));
        assert_eq!((red, green, blue), (76, 150, 29));
    }

    #[test]
    fn a_grey_ramp_stays_in_order_and_close_to_its_level() {
        let mut last = 0;
        for level in 0..32u16 {
            let value = shade(rgb565(level, level * 2, level));
            assert!(value >= last, "{level}");
            let expected = i32::from(level) * 255 / 31;
            assert!((i32::from(value) - expected).abs() <= 3, "{level}: {value} against {expected}");
            last = value;
        }
    }

    #[test]
    fn every_pixel_gets_its_own_byte() {
        let pixels = [rgb565(31, 63, 31), 0, rgb565(0, 63, 0)];
        let mut grey = [7; 3];
        luminance(&pixels, &mut grey);
        assert_eq!(grey, [255, 0, 150]);
    }

    #[test]
    fn recovery_stops_after_the_limit_and_a_picture_resets_it() {
        let mut recoveries = Recoveries::default();
        assert!((0..RECOVERIES).all(|_| recoveries.may_recover()));
        assert!(!recoveries.may_recover());
        recoveries.received();
        assert!(recoveries.may_recover());
    }

    #[test]
    fn errors_between_pictures_never_add_up() {
        let mut recoveries = Recoveries::default();
        for _ in 0..10 * RECOVERIES {
            assert!(recoveries.may_recover());
            recoveries.received();
        }
    }
}
