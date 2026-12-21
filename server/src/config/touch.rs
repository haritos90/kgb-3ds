//! The touch delay: how long a lost touch stays down.

use std::time::Duration;

use crate::period::TOUCH_DELAY_STEP;

/// Hundredths of a second, and the settings file's word.
const STEPS: [(u8, &str); 12] = [
    (0, "off"),
    (10, "0.1"),
    (15, "0.15"),
    (20, "0.2"),
    (30, "0.3"),
    (40, "0.4"),
    (50, "0.5"),
    (60, "0.6"),
    (70, "0.7"),
    (80, "0.8"),
    (90, "0.9"),
    (100, "1.0"),
];

/// How long a lost finger counts as still touching.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TouchDelay {
    /// Its place in `STEPS`.
    step: u8,
}

impl TouchDelay {
    pub const OFF: TouchDelay = TouchDelay { step: 0 };
    /// In the order of the setting's options.
    pub const ALL: [TouchDelay; STEPS.len()] = {
        let mut all = [TouchDelay::OFF; STEPS.len()];
        let mut step = 0;
        while step < all.len() {
            all[step] = TouchDelay { step: step as u8 };
            step += 1;
        }
        all
    };
    const DEFAULT: TouchDelay = TouchDelay { step: 2 };

    /// Hundredths of a second; zero is off.
    pub fn hundredths(self) -> u32 {
        u32::from(STEPS[usize::from(self.step)].0)
    }

    /// How long a lost touch stays down; zero is off.
    pub fn after(self) -> Duration {
        TOUCH_DELAY_STEP * self.hundredths()
    }

    pub(super) fn word(self) -> &'static str {
        STEPS[usize::from(self.step)].1
    }
}

impl Default for TouchDelay {
    fn default() -> TouchDelay {
        TouchDelay::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use crate::time::Formats;

    fn parse(text: &str) -> TouchDelay {
        Settings::parse(text, Formats::default()).touch_delay
    }

    fn serialize(delay: TouchDelay) -> String {
        Settings { touch_delay: delay, ..Settings::default() }.serialize(Formats::default())
    }

    #[test]
    fn delays_rise_from_off_to_a_second_with_a_hundredth_beside_a_tenth() {
        let millis = TouchDelay::ALL.map(|delay| delay.after().as_millis());
        assert_eq!(millis, [0, 100, 150, 200, 300, 400, 500, 600, 700, 800, 900, 1000]);
        assert_eq!(TouchDelay::ALL.map(TouchDelay::hundredths), [0, 10, 15, 20, 30, 40, 50, 60, 70, 80, 90, 100]);
        assert_eq!((TouchDelay::OFF.after(), TouchDelay::ALL[11].after()), (Duration::ZERO, Duration::from_secs(1)));
        assert_eq!(TouchDelay::default(), TouchDelay::ALL[2]);
        assert_eq!(TouchDelay::default().after(), Duration::from_millis(150));
    }

    #[test]
    fn a_file_without_the_key_means_the_default_and_the_default_is_left_out() {
        assert_eq!(parse("theme=dark"), TouchDelay::ALL[2]);
        assert_eq!((TouchDelay::default().hundredths(), TouchDelay::default().word()), (15, "0.15"));
        assert!(!serialize(TouchDelay::default()).contains("touch_delay"));
    }

    #[test]
    fn a_delay_chosen_before_the_default_moved_is_kept_and_written_back() {
        assert_eq!(parse("touch_delay=0.1"), TouchDelay::ALL[1]);
        assert!(serialize(parse("touch_delay=0.1")).contains("touch_delay=0.1\n"));
        for (at, word) in [(0, "off"), (2, "0.15"), (3, "0.2"), (11, "1.0")] {
            assert_eq!(parse(&format!("touch_delay={word}")), TouchDelay::ALL[at], "{word}");
        }
        assert!(serialize(TouchDelay::ALL[3]).contains("touch_delay=0.2\n"));
        assert!(serialize(TouchDelay::OFF).contains("touch_delay=off\n"));
    }

    #[test]
    fn a_word_that_is_not_a_step_falls_back_to_the_default() {
        for text in ["touch_delay=0.25", "touch_delay=0.12", "touch_delay=2", "touch_delay=", ""] {
            assert_eq!(parse(text), TouchDelay::default(), "{text:?}");
        }
    }
}
