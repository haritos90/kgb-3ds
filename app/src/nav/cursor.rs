//! A cursor in a list longer than the screen.

use ui::model::{List, wrap};

/// Steps `by` items from `current`, wrapping; absent counts as first.
pub fn cycle<T: Copy + PartialEq>(list: &[T], current: T, by: i32) -> T {
    let at = list.iter().position(|item| *item == current).unwrap_or(0) as i32;
    list[(at + by).rem_euclid(list.len() as i32) as usize]
}

/// A cursor and the first visible row of a list.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct RowCursor {
    cursor: usize,
    first: usize,
}

impl RowCursor {
    pub fn cursor(self) -> usize {
        self.cursor
    }

    pub fn first(self) -> usize {
        self.first
    }

    /// Steps `by` rows, wrapping, in view.
    pub fn step(&mut self, by: i32, total: usize, rows: usize) {
        self.cursor = wrap(self.cursor, by, total);
        self.fit(total, rows);
    }

    /// Moves `by` pages of `rows`, stopping at ends.
    pub fn page(&mut self, by: i32, total: usize, rows: usize) {
        if by != 0 && total > 0 {
            let at = self.cursor.min(total - 1) as i64 + i64::from(by) * rows as i64;
            self.cursor = at.clamp(0, total as i64 - 1) as usize;
        }
        self.fit(total, rows);
    }

    /// Moves the cursor to `at`, in view.
    pub fn jump(&mut self, at: usize, total: usize, rows: usize) {
        self.cursor = at;
        self.fit(total, rows);
    }

    /// Moves to `at`, keeping any heading above in view.
    pub fn jump_headed(&mut self, at: usize, total: usize, rows: usize, is_headed: bool) {
        self.cursor = at;
        self.fit_headed(total, rows, is_headed);
    }

    /// Moves the cursor to `at`, the window with it.
    pub fn follow(&mut self, at: usize, total: usize, rows: usize) {
        self.first = self.first.saturating_add(at).saturating_sub(self.cursor);
        self.cursor = at;
        self.fit(total, rows);
    }

    pub fn fit(&mut self, total: usize, rows: usize) {
        self.fit_headed(total, rows, false);
    }

    fn fit_headed(&mut self, total: usize, rows: usize, is_headed: bool) {
        self.cursor = self.cursor.min(total.saturating_sub(1));
        if rows == 0 {
            self.first = self.cursor;
            return;
        }
        let top = if is_headed { self.cursor.saturating_sub(1) } else { self.cursor };
        if top < self.first {
            self.first = top;
        }
        if self.cursor >= self.first + rows {
            self.first = self.cursor + 1 - rows;
        }
        self.first = self.first.min(total.saturating_sub(rows));
    }

    /// Builds only the visible rows.
    pub fn list<T>(&self, total: usize, rows: usize, row: impl FnMut(usize) -> T) -> List<T> {
        let mut shown = *self;
        shown.fit(total, rows);
        let first = shown.first;
        List {
            rows: (first..total.min(first + rows)).map(row).collect(),
            cursor: (total > 0).then(|| shown.cursor - first),
            first,
            total,
        }
    }
}

#[cfg(test)]
mod tests;
