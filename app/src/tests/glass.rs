//! Screens in memory that note each picture shown on them.

use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;

use ui::palette::MATTE;
use ui::picture::Picture;
use ui::slide::Run;
use ui::{Canvas, bmp};

use crate::screen::{Glass, Side};

/// One call: its screen, runs, pixels and their digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub side: Side,
    pub runs: usize,
    pub pixels: usize,
    pub digest: u64,
}

/// A digest of runs, each a place and its pixels.
pub fn digest(runs: &[(usize, &[u16])]) -> u64 {
    let mut hasher = DefaultHasher::new();
    runs.hash(&mut hasher);
    hasher.finish()
}

/// The file of a screenshot of both screens.
pub fn file_of(top: &Canvas, bottom: &Canvas) -> Vec<u8> {
    let (picture, mut file) = (Picture::from_screens(top, bottom, MATTE).unwrap(), Vec::new());
    bmp::write(&picture, |strip| file.write_all(strip)).unwrap();
    file
}

#[derive(Default)]
pub struct Recorder {
    shown: RefCell<Vec<Shown>>,
}

impl Recorder {
    /// The calls since the last look.
    pub fn take(&self) -> Vec<Shown> {
        self.shown.take()
    }
}

impl Glass for Recorder {
    fn show<'a>(&self, side: Side, runs: impl Iterator<Item = Run<'a>>) {
        let runs: Vec<(usize, &[u16])> = runs.map(|run| (run.at, run.pixels)).collect();
        let pixels = runs.iter().map(|(_, pixels)| pixels.len()).sum();
        let shown = Shown { side, runs: runs.len(), pixels, digest: digest(&runs) };
        self.shown.borrow_mut().push(shown);
    }
}
