//! Raw motion words as g and degrees per second.

use ui::model::{Axes, Motion};

use crate::period::MOTION_SILENT_FRAMES;
use crate::platform::{MotionReading, Raw};

/// Raw accelerometer units in one g.
const ACCEL_PER_G: f32 = 512.0;

/// A sensor's last real word, and frames since it spoke.
#[derive(Default)]
struct Line {
    last: Option<Raw>,
    silent: u32,
}

impl Line {
    /// Silence keeps the last word for a while.
    fn follow(&mut self, reading: Option<Raw>) -> Option<Raw> {
        match reading {
            None => *self = Line::default(),
            Some(raw) if raw.is_silent() => {
                self.silent = self.silent.saturating_add(1);
                if self.silent > MOTION_SILENT_FRAMES {
                    self.last = None;
                }
            }
            Some(raw) => *self = Line { last: Some(raw), silent: 0 },
        }
        self.last
    }
}

/// Both sensors, from the frame the test opened.
#[derive(Default)]
pub(super) struct Sensors {
    accel: Line,
    gyro: Line,
}

fn axes(raw: Raw, per_unit: f32) -> Axes {
    let along = |word: i16| f32::from(word) / per_unit;
    Axes { x: along(raw.x), y: along(raw.y), z: along(raw.z) }
}

impl Sensors {
    /// What the page shows for this frame's readings.
    pub(super) fn follow(&mut self, reading: &MotionReading) -> Motion {
        let accel = self.accel.follow(reading.accel).map(|raw| axes(raw, ACCEL_PER_G));
        let per_degree = reading.gyro.map(|gyro| gyro.per_degree);
        let gyro = self.gyro.follow(reading.gyro.map(|gyro| gyro.raw));
        Motion { accel, gyro: gyro.zip(per_degree).map(|(raw, per)| axes(raw, per)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Gyro;

    const PER_DEGREE: f32 = 14.375;

    fn heard(words: [i16; 3]) -> MotionReading {
        let raw = Raw { x: words[0], y: words[1], z: words[2] };
        MotionReading { accel: Some(raw), gyro: Some(Gyro { raw, per_degree: PER_DEGREE }) }
    }

    fn silent() -> MotionReading {
        heard([0, 0, 0])
    }

    #[test]
    fn raw_words_become_g_and_degrees_per_second() {
        let motion = Sensors::default().follow(&heard([512, -256, 1024]));
        assert_eq!(motion.accel, Some(Axes { x: 1.0, y: -0.5, z: 2.0 }));
        let gyro = motion.gyro.unwrap();
        assert!((gyro.x - 512.0 / PER_DEGREE).abs() < 1e-4 && (gyro.y + 256.0 / PER_DEGREE).abs() < 1e-4);
    }

    #[test]
    fn the_largest_words_convert_without_loss_of_sign() {
        let motion = Sensors::default().follow(&heard([i16::MAX, i16::MIN, 1]));
        let accel = motion.accel.unwrap();
        assert!((accel.x - 63.998).abs() < 1e-3 && (accel.y + 64.0).abs() < 1e-6);
        assert!(motion.gyro.is_some_and(|gyro| gyro.x > 2279.0 && gyro.y < -2279.0));
    }

    #[test]
    fn a_sensor_that_never_spoke_is_unknown_not_zero() {
        let mut sensors = Sensors::default();
        assert_eq!(sensors.follow(&silent()), Motion::default());
        assert_eq!(sensors.follow(&MotionReading::default()), Motion::default());
    }

    #[test]
    fn a_refused_sensor_is_unknown_while_the_other_reads() {
        let reading = MotionReading { gyro: None, ..heard([0, 0, 512]) };
        let motion = Sensors::default().follow(&reading);
        assert_eq!(motion.accel, Some(Axes { x: 0.0, y: 0.0, z: 1.0 }));
        assert_eq!(motion.gyro, None);
    }

    #[test]
    fn a_short_silence_keeps_the_last_figures_and_a_long_one_clears_them() {
        let mut sensors = Sensors::default();
        let spoken = sensors.follow(&heard([10, 20, 30]));
        for _ in 0..MOTION_SILENT_FRAMES {
            assert_eq!(sensors.follow(&silent()), spoken);
        }
        assert_eq!(sensors.follow(&silent()), Motion::default());
        // Speaking again shows at once.
        assert_eq!(sensors.follow(&heard([10, 20, 30])), spoken);
    }

    #[test]
    fn losing_a_sensor_clears_it_at_once() {
        let mut sensors = Sensors::default();
        sensors.follow(&heard([10, 20, 30]));
        assert_eq!(sensors.follow(&MotionReading::default()), Motion::default());
    }
}
