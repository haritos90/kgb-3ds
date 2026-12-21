use super::super::pager::{row_holding, text_rows};
use super::*;
use crate::model::Release;

fn notes(releases: &[Release], size: ReaderSize) -> NoteText {
    NoteText::new(paragraphs(releases), size)
}

fn rows_of(text: &NoteText) -> Vec<ReaderRow> {
    (0..text.total()).map(|i| text.row(i)).collect()
}

#[test]
fn long_notes_wrap_inside_the_column_at_every_size() {
    let note = "Activity names each install by its version change, in aligned rows and colours, and more";
    for size in ReaderSize::ALL {
        let rows = rows_of(&notes(&[Release { version: "0.27.0", notes: &[note, "Short"] }], size));
        assert!(rows.len() > 3, "{size:?}");
        assert_eq!(rows[0], ReaderRow::Version("0.27.0".into()));
        assert!(matches!(rows[1], ReaderRow::First(_)) && matches!(rows[2], ReaderRow::More(_)));
        let text = reader_layout(size).text;
        let width = |row: &ReaderRow| match row {
            ReaderRow::First(line) | ReaderRow::More(line) => text.width(line),
            _ => 0,
        };
        assert!(rows.iter().all(|row| width(row) <= TEXT_WIDTH - NOTE_INDENT), "{size:?}");
    }
}

#[test]
fn code_marks_are_left_out_and_the_rows_measured_without_them() {
    let marked = ["Its files are `kgb.cia` and `kgb.3dsx`", "A stray `mark", "No marks"];
    let plain = ["Its files are kgb.cia and kgb.3dsx", "A stray mark", "No marks"];
    let expected = [
        ReaderRow::Version("0.34.0".into()),
        ReaderRow::First(plain[0].into()),
        ReaderRow::First(plain[1].into()),
        ReaderRow::First(plain[2].into()),
    ];
    assert_eq!(rows_of(&notes(&[Release { version: "0.34.0", notes: &marked }], ReaderSize::Medium)), expected);
    let long = "Files: Launch on a `.nds` game on the SD card starts it through `TWiLight Menu++`, as Titles does";
    let long_plain = long.replace('`', "");
    for size in ReaderSize::ALL {
        let drawn = rows_of(&notes(&[Release { version: "0.34.0", notes: &[long] }], size));
        assert_eq!(drawn, rows_of(&notes(&[Release { version: "0.34.0", notes: &[&long_plain] }], size)), "{size:?}");
    }
}

#[test]
fn every_version_has_a_heading_and_a_gap_before_the_next() {
    let two = [Release { version: "0.2.0", notes: &["One"] }, Release { version: "0.1.0", notes: &["Two"] }];
    let expected = [
        ReaderRow::Version("0.2.0".into()),
        ReaderRow::First("One".into()),
        ReaderRow::Gap,
        ReaderRow::Version("0.1.0".into()),
        ReaderRow::First("Two".into()),
    ];
    assert_eq!(rows_of(&notes(&two, ReaderSize::Medium)), expected);
}

#[test]
fn the_touch_screen_starts_where_the_top_ends_at_every_size() {
    let rows: Vec<ReaderRow> = (0..80).map(|i| ReaderRow::Line(format!("Line {i}"))).collect();
    for size in ReaderSize::ALL {
        let (layout, window) = (reader_layout(size), reader_window(size));
        let end = window.end(rows.len());
        for offset in 0..=end {
            let top = reader_top(rows.len(), offset, size, |i| rows[i].clone());
            let bottom = reader_bottom(rows.len(), offset, size, |i| rows[i].clone());
            let straddles = usize::from(offset % layout.pitch > 0);
            assert_eq!(bottom.rows.first, top.rows.first + layout.top_rows, "{size:?} {offset}");
            assert_eq!(top.rows.first + top.rows.rows.len(), bottom.rows.first + straddles, "{size:?} {offset}");
        }
        assert_eq!(reader_top(rows.len(), end + 40, size, |i| rows[i].clone()).offset, end);
    }
}

#[test]
fn the_rows_end_at_the_hinge_and_never_pass_the_foot() {
    for size in ReaderSize::ALL {
        let layout = reader_layout(size);
        assert_eq!(layout.top_area().y + layout.top_area().h, TOP.1, "{size:?}");
        assert!(layout.bottom_area().h <= BOTTOM.1 && layout.bottom_area().h + layout.pitch > BOTTOM.1);
        assert!(layout.top_column().y > STATUS_HEIGHT, "{size:?}");
    }
}

#[test]
fn the_pager_and_the_reader_keep_the_text_on_screen_between_them() {
    let text = "A first line that runs on well past the width of either page of rows\n\nshort\n".repeat(20);
    let page = text_rows(&text);
    for size in ReaderSize::ALL {
        let column = reader_rows(&text, size);
        for (index, row) in page.iter().enumerate() {
            let there = row_holding(&column, row.start);
            let held = column[there];
            assert!(held.start <= row.start && column.get(there + 1).is_none_or(|next| next.start > row.start));
            let back = row_holding(&page, held.start);
            assert!(back <= index && page[back].start <= held.start, "{size:?} {index}: {back}");
        }
    }
}

#[test]
fn short_notes_end_on_the_top_screen() {
    let text = notes(&[Release { version: "0.2.0", notes: &["One", "Two"] }], ReaderSize::Medium);
    let top = reader_top(text.total(), 30, ReaderSize::Medium, |i| text.row(i));
    let bottom = reader_bottom(text.total(), 30, ReaderSize::Medium, |i| text.row(i));
    assert_eq!((top.offset, top.rows.rows.len(), top.rows.first), (0, 3, 0));
    assert!(bottom.rows.rows.is_empty());
}

#[test]
fn sizes_step_within_three() {
    assert_eq!(ReaderSize::Medium.step(1), ReaderSize::Large);
    assert_eq!(ReaderSize::Largest.step(1), ReaderSize::Largest);
    assert_eq!(ReaderSize::Smallest.step(-1), ReaderSize::Smallest);
    assert_eq!(ReaderSize::Large.step(-2), ReaderSize::Small);
}
