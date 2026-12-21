//! The reader in samples: any source, size and seam.

use ui::lang::Label;
use ui::model::{Bottom, BottomScreen, ReaderRow, ReaderSize, Tab, Top, TopScreen};
use ui::screens::{ReaderText, reader_bottom, reader_layout, reader_rows, reader_top};

use super::pager::LOG;
use super::status;
use super::texts::fill;

/// Past the end; the column stops at its last row.
pub const END: i32 = i32::MAX / 2;

/// Both screens of `rows` at `offset` pixels in `size`.
pub fn screens(rows: &[ReaderRow], (offset, size): (i32, ReaderSize), tab: Tab) -> (TopScreen, BottomScreen) {
    let row = |i: usize| rows[i].clone();
    let (above, below) = (reader_top(rows.len(), offset, size, row), reader_bottom(rows.len(), offset, size, row));
    let top = TopScreen {
        status: status(),
        body: Top::Reader(above),
        hints: Vec::new(),
        has_tabs: false,
        screenshot: None,
        held: None,
    };
    (top, BottomScreen { tab, body: Bottom::Reader(below), prompt: None, flow: None, held: None })
}

/// Partway into a wrapped row at the seam.
pub fn seam(total: usize, size: ReaderSize, continues: impl Fn(usize) -> bool) -> i32 {
    let layout = reader_layout(size);
    let on_seam = |first: &usize| {
        let split = first + layout.top_rows;
        continues(split) || split.checked_sub(1).is_some_and(&continues)
    };
    let first = (1..total).find(on_seam).unwrap_or(0);
    first as i32 * layout.pitch + layout.pitch / 2
}

/// The log file four times over: long enough to scroll.
pub fn long_log() -> String {
    [LOG; 4].join("\n").replace('\t', "    ")
}

/// The long log at `size`; `is_cut` adds why it ends.
pub fn text_rows(size: ReaderSize, is_cut: bool) -> Vec<ReaderRow> {
    let body = long_log();
    let rows = reader_rows(&body, size);
    let tail = is_cut.then(|| fill(Label::ReaderCut, &["256.0 KB"]));
    let text = ReaderText { body: &body, rows: &rows, tail };
    (0..text.total()).map(|i| text.row(i)).collect()
}

/// The text at `size`, a wrapped line on the seam.
fn text_seam(size: ReaderSize) -> (TopScreen, BottomScreen) {
    let body = long_log();
    let rows = reader_rows(&body, size);
    let continues = |i: usize| i + 1 < rows.len() && body.as_bytes().get(rows[i].end as usize) != Some(&b'\n');
    let offset = seam(rows.len(), size, continues);
    screens(&text_rows(size, false), (offset, size), Tab::Files)
}

/// A text in the reader: start, seam, end, other sizes.
pub fn reader_pages() -> Vec<(&'static str, (TopScreen, BottomScreen))> {
    let medium = ReaderSize::Medium;
    vec![
        ("reader-text-start", screens(&text_rows(medium, false), (0, medium), Tab::Files)),
        ("reader-text-mid", text_seam(medium)),
        ("reader-text-end", screens(&text_rows(medium, true), (END, medium), Tab::Files)),
        ("reader-text-smallest", text_seam(ReaderSize::Smallest)),
        ("reader-text-smaller", text_seam(ReaderSize::Smaller)),
        ("reader-text-small", text_seam(ReaderSize::Small)),
        ("reader-text-large", text_seam(ReaderSize::Large)),
        ("reader-text-larger", text_seam(ReaderSize::Larger)),
        ("reader-text-largest", text_seam(ReaderSize::Largest)),
    ]
}

/// Every reader sample but the notes: text, then log.
pub fn pages() -> Vec<(&'static str, (TopScreen, BottomScreen))> {
    reader_pages().into_iter().chain(super::log::reader_pages()).collect()
}
