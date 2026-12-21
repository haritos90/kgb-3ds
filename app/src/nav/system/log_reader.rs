//! The log in the reader: one column down both screens.

use server::message::Level;
use server::state::{LOG_BYTES, LOG_LINES, State};
use ui::model::{ReaderSize, ReaderView, Scroll};
use ui::screens::{LogBounds, LogRows, reader_window};

use crate::language;
use crate::nav::Keys;
use crate::nav::reader::{self, Outcome};
use crate::view::log_line;

/// The column keeps as much as the log itself.
const BOUNDS: LogBounds = LogBounds { lines: LOG_LINES, bytes: LOG_BYTES };

/// The log's lines while the reader is open.
pub(super) struct LogReader {
    rows: LogRows,
    scroll: Scroll,
    size: ReaderSize,
    /// The log's sequence number read last, and the level shown.
    seq: u64,
    level: Level,
    /// True once any console-only line entered the reader.
    has_console_only: bool,
}

impl LogReader {
    /// The lines `level` shows at `size`, `from_end` before the newest.
    pub(super) fn open(state: &State, (level, size): (Level, ReaderSize), from_end: Option<usize>) -> LogReader {
        let rows = LogRows::new(size);
        let mut column = LogReader { rows, scroll: Scroll::default(), size, seq: 0, level, has_console_only: false };
        column.pull(state);
        let total = column.rows.total();
        let offset = match from_end {
            Some(back) => i32::try_from(column.rows.row_from_end(back)).unwrap_or(i32::MAX),
            // Following the newest: the end.
            None => i32::try_from(total).unwrap_or(i32::MAX),
        };
        let window = reader_window(size);
        column.scroll.set(window.clamp(offset.saturating_mul(window.pitch), total));
        column
    }

    /// Adds lines logged since the last read; whether any came.
    fn pull(&mut self, state: &State) -> bool {
        let level = self.level;
        let mut arrived = Vec::new();
        // Copied under the log's lock, laid out after it.
        self.seq = state.with_log_since(self.seq, |fresh| {
            let seq = fresh.seq;
            arrived.extend(fresh.shown(level).map(log_line));
            seq
        });
        let language = language::current();
        self.has_console_only |= arrived.iter().any(|line| line.is_console_only);
        arrived.iter().for_each(|line| self.rows.push(line, language));
        !arrived.is_empty()
    }

    /// Whether any console-only line entered the reader.
    pub(super) fn has_console_only(&self) -> bool {
        self.has_console_only
    }

    /// New lines join the end; a view there follows.
    pub(super) fn input(&mut self, state: &State, keys: &Keys) -> Outcome {
        let window = reader_window(self.size);
        let end = window.end(self.rows.total());
        let came = self.pull(state);
        self.scroll.extend(end, window.end(self.rows.total()));
        let outcome = reader::input(&mut self.rows, (&mut self.scroll, &mut self.size), keys, reader::CLOSES);
        // A drag or flick holds the place its finger set.
        let trimmed = keys.scroll.is_none() && self.rows.trim(&mut self.scroll, BOUNDS);
        match outcome {
            Outcome::Still if came || trimmed => Outcome::Moved,
            outcome => outcome,
        }
    }

    /// Lines from the view's first to the newest; none there.
    pub(super) fn first_from_end(&self) -> Option<usize> {
        let (offset, window) = (self.scroll.offset(), reader_window(self.size));
        (offset < window.end(self.rows.total())).then(|| self.rows.from_end(window.first(offset)))
    }

    /// Both screens' parts of the column.
    pub(super) fn views(&self) -> (ReaderView, ReaderView) {
        self.rows.views(self.scroll.offset())
    }
}
