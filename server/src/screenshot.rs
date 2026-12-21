//! The files a screenshot makes, named by the time.

use std::io;
use std::time::Instant;

use crate::config::Screenshots;
use crate::failure::Failure;
use crate::period::{SCREENSHOT_BUSY_SHOWN, SLOW_SCREENSHOT};

/// Most files one second can name.
const COUNTERS: usize = 99;

/// What one picture holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Both,
    Top,
    Bottom,
}

impl Part {
    fn suffix(self) -> &'static str {
        match self {
            Part::Both => "",
            Part::Top => "_top",
            Part::Bottom => "_bot",
        }
    }
}

/// A picture of a pair saved apart, and its partner.
#[derive(Debug, PartialEq, Eq)]
pub struct Paired {
    pub part: Part,
    pub partner: String,
}

/// The pair `name` belongs to, by its `_top` or `_bot`.
pub fn paired(name: &str) -> Option<Paired> {
    let (stem, extension) = name.rsplit_once('.')?;
    [(Part::Top, Part::Bottom), (Part::Bottom, Part::Top)].into_iter().find_map(|(part, other)| {
        let base = stem.strip_suffix(part.suffix()).filter(|base| !base.is_empty())?;
        Some(Paired { part, partner: format!("{base}{}.{extension}", other.suffix()) })
    })
}

/// The pictures one screenshot saves, in order.
pub fn parts(layout: Screenshots) -> &'static [Part] {
    match layout {
        Screenshots::Merged => &[Part::Both],
        Screenshots::Apart => &[Part::Top, Part::Bottom],
    }
}

/// The names of the `counter`th screenshot taken at `stamp`.
fn names(stamp: &str, counter: usize, layout: Screenshots) -> Vec<String> {
    let counted = if counter == 1 { stamp.to_string() } else { format!("{stamp}-{counter}") };
    parts(layout).iter().map(|part| format!("{counted}{}.bmp", part.suffix())).collect()
}

/// The first names for `layout` that none of `is_taken` holds.
pub fn free_names(stamp: &str, layout: Screenshots, is_taken: impl Fn(&str) -> bool) -> io::Result<Vec<String>> {
    (1..=COUNTERS)
        .map(|counter| names(stamp, counter, layout))
        .find(|set| !set.iter().any(|name| is_taken(name)))
        .ok_or_else(|| Failure::Exists.io(io::ErrorKind::AlreadyExists))
}

/// What a screenshot press does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Start,
    /// The last screenshot is still being written.
    Busy,
}

/// What the notes say while a screenshot is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Saving,
    Busy,
}

/// The screenshot being written, and a press that met it.
#[derive(Default)]
pub struct Progress {
    /// When the write began.
    started: Option<Instant>,
    busy_until: Option<Instant>,
}

impl Progress {
    pub fn press(&mut self, now: Instant) -> Press {
        if self.started.is_some() {
            self.busy_until = Some(now + SCREENSHOT_BUSY_SHOWN);
            return Press::Busy;
        }
        self.started = Some(now);
        Press::Start
    }

    /// The write ended, or never began.
    pub fn finish(&mut self) {
        *self = Progress::default();
    }

    pub fn wait(&self, now: Instant) -> Option<Wait> {
        match self.busy_until {
            Some(until) if now < until => Some(Wait::Busy),
            _ => self.started.filter(|started| now >= *started + SLOW_SCREENSHOT).map(|_| Wait::Saving),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAMP: &str = "20261127-101500";

    fn free(layout: Screenshots, taken: &[String]) -> io::Result<Vec<String>> {
        free_names(STAMP, layout, |name| taken.iter().any(|used| used == name))
    }

    #[test]
    fn one_picture_takes_the_stamp() {
        assert_eq!(free(Screenshots::Merged, &[]).unwrap(), ["20261127-101500.bmp"]);
    }

    #[test]
    fn a_pair_shares_the_stamp() {
        assert_eq!(free(Screenshots::Apart, &[]).unwrap(), ["20261127-101500_top.bmp", "20261127-101500_bot.bmp"]);
    }

    #[test]
    fn the_counter_counts_past_ten() {
        let taken: Vec<String> = (1..=12).flat_map(|n| names(STAMP, n, Screenshots::Merged)).collect();
        assert_eq!(free(Screenshots::Merged, &taken).unwrap(), ["20261127-101500-13.bmp"]);
        assert_eq!(names(STAMP, 2, Screenshots::Apart), ["20261127-101500-2_top.bmp", "20261127-101500-2_bot.bmp"]);
    }

    #[test]
    fn a_pair_moves_on_when_either_name_is_taken() {
        let taken = ["20261127-101500_bot.bmp".to_string()];
        assert_eq!(free(Screenshots::Apart, &taken).unwrap()[0], "20261127-101500-2_top.bmp");
    }

    #[test]
    fn each_picture_of_a_pair_names_the_other() {
        let [top, bottom] = <[String; 2]>::try_from(free(Screenshots::Apart, &[]).unwrap()).unwrap();
        assert_eq!(paired(&top), Some(Paired { part: Part::Top, partner: bottom.clone() }));
        assert_eq!(paired(&bottom), Some(Paired { part: Part::Bottom, partner: top }));
        for alone in ["20261127-101500.bmp", "_top.bmp", "laptop.bmp", "top_bot", "a_top_left.bmp"] {
            assert_eq!(paired(alone), None, "{alone}");
        }
    }

    #[test]
    fn a_full_second_fails_without_overwriting() {
        let taken: Vec<String> = (1..=COUNTERS).flat_map(|n| names(STAMP, n, Screenshots::Merged)).collect();
        let error = free(Screenshots::Merged, &taken).unwrap_err();
        assert_eq!(Failure::of_io(&error), Failure::Exists);
    }

    #[test]
    fn a_press_while_saving_is_busy_for_a_moment() {
        let (mut progress, start) = (Progress::default(), Instant::now());
        assert_eq!(progress.wait(start), None);
        assert_eq!(progress.press(start), Press::Start);
        // A quick save shows no saving note.
        assert_eq!(progress.wait(start), None);
        assert_eq!(progress.wait(start + SLOW_SCREENSHOT), Some(Wait::Saving));
        assert_eq!(progress.press(start), Press::Busy);
        assert_eq!(progress.wait(start), Some(Wait::Busy));
        assert_eq!(progress.wait(start + SCREENSHOT_BUSY_SHOWN), Some(Wait::Saving));
        progress.finish();
        assert_eq!(progress.wait(start), None);
        assert_eq!(progress.press(start), Press::Start);
    }
}
