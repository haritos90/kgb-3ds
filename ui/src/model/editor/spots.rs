//! Zero-allocation keyboard spot indexing and iteration.

use super::{Keyboard, ROW_KEYS, Spot};

/// Zero-allocation iterator over a keyboard's tap spots.
#[derive(Clone, Debug)]
pub struct Spots {
    strip: usize,
    clear: bool,
    words: usize,
    rows: [usize; ROW_KEYS],
    index: usize,
}

impl Spots {
    pub(super) fn of(board: &Keyboard) -> Spots {
        Spots {
            strip: board.strip_keys().len(),
            clear: board.strip_line().is_some(),
            words: board.strip_words().len(),
            rows: board.rows().map(|row| row.keys.len()),
            index: 0,
        }
    }

    pub(super) fn at(&self, mut rest: usize) -> Option<Spot> {
        if rest < self.strip {
            return Some(Spot::Strip(rest));
        }
        rest -= self.strip;
        if self.clear {
            if rest == 0 {
                return Some(Spot::Clear);
            }
            rest -= 1;
        }
        if rest < self.words {
            return Some(Spot::Word(rest));
        }
        rest -= self.words;
        for (row, &len) in self.rows.iter().enumerate() {
            if rest < len {
                return Some(Spot::Key { row, index: rest });
            }
            rest -= len;
        }
        None
    }

    pub(super) fn index_of(&self, target: Spot) -> Option<usize> {
        let clear = usize::from(self.clear);
        match target {
            Spot::Strip(at) => (at < self.strip).then_some(at),
            Spot::Clear => self.clear.then_some(self.strip),
            Spot::Word(at) => (at < self.words).then_some(self.strip + clear + at),
            Spot::Key { row, index } => {
                if index >= *self.rows.get(row)? {
                    return None;
                }
                let mut before = 0;
                for &len in &self.rows[..row] {
                    before += len;
                }
                Some(self.strip + clear + self.words + before + index)
            }
        }
    }
}

impl Iterator for Spots {
    type Item = Spot;

    fn next(&mut self) -> Option<Spot> {
        let spot = self.at(self.index)?;
        self.index += 1;
        Some(spot)
    }
}
