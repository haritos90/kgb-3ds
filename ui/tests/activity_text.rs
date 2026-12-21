//! Activity rows: text and bar share a width.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::canvas::record::{self, Drawn};
use ui::font::{BODY, SMALL};
use ui::model::{JobLine, JobRow, Kind, RowSize, Top, TopScreen};
use ui::palette::{Palette, Theme, ThemePalette};
use ui::screens::{JOB_LIST_ROWS, TOP, draw_top, size};

const LIST_TOP: i32 = 51;
const HEADING_HEIGHT: i32 = 15;
const ROW_HEIGHT: i32 = 27;
/// The status column's right edge, and the gap before it.
const LIST_RIGHT: i32 = 388;
const COLUMN_GAP: i32 = 8;
/// A line through the middle of a row's bar.
const BAR_MIDDLE: i32 = 23;
/// A colour no theme uses.
const TRACER: u32 = 0xFF00FF;
/// Columns past the status column's end that are looked at.
const BAR_SLACK: i32 = 4;
const CUT_MARK: &str = "…";

/// What a row drew: its band, text and bar.
struct Row<'a> {
    job: &'a JobRow,
    /// The name column's texts: folders, name, a waiting note.
    texts: Vec<Drawn>,
    /// Where the status starts; its right edge when empty.
    status: i32,
    /// The status column's lines, top first.
    side: Vec<Drawn>,
    /// Where the bar ends, for rows that draw one.
    bar_end: Option<i32>,
}

impl Row<'_> {
    /// The right end of the room text and bar share.
    fn limit(&self) -> i32 {
        self.status - COLUMN_GAP
    }

    /// The dim part, then the bright part.
    fn shown(&self) -> (String, String) {
        let body: Vec<&Drawn> = self.texts.iter().filter(|drawn| std::ptr::eq(drawn.face, BODY)).collect();
        (body[0].text.clone(), body[1].text.clone())
    }
}

#[expect(clippy::panic, reason = "test helper fails the test")]
fn lines(top_screen: &TopScreen) -> &[JobLine] {
    let Top::Jobs(list) = &top_screen.body else { panic!("a job list") };
    &list.rows.rows[..list.rows.rows.len().min(JOB_LIST_ROWS)]
}

/// `palette` with every colour a bar takes made `TRACER`.
fn traced(palette: &Palette) -> &'static Palette {
    let kinds = Palette {
        upload_job: TRACER,
        download_job: TRACER,
        install_job: TRACER,
        update_job: TRACER,
        check_job: TRACER,
        files_job: TRACER,
        ..*palette
    };
    Box::leak(Box::new(Palette { track: TRACER, warning: TRACER, error: TRACER, ..kinds }))
}

/// Where the bar ends, by the pixels the tracer changed.
fn bar_end(shown: &Canvas, traced: &Canvas, top: i32) -> Option<i32> {
    let y = top + BAR_MIDDLE;
    (0..LIST_RIGHT + BAR_SLACK).rev().find(|x| shown.pixel(*x, y) != traced.pixel(*x, y)).map(|x| x + 1)
}

fn has_bar(job: &JobRow) -> bool {
    job.kind != Kind::Queued && job.total > 0
}

/// Draws `top_screen` in `theme`; its job rows as drawn.
fn rows_of(top_screen: &TopScreen, theme: Theme) -> Vec<Row<'_>> {
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    canvas.set_palette(theme.palette());
    canvas.set_language(samples::texts::language());
    record::start();
    draw_top(&mut canvas, top_screen);
    let drawn = record::finish_with_texts().1;
    let mut tracing = Canvas::new(TOP.0, TOP.1);
    tracing.set_palette(traced(theme.palette()));
    tracing.set_language(samples::texts::language());
    draw_top(&mut tracing, top_screen);
    let mut top = LIST_TOP;
    let mut found = Vec::new();
    for line in lines(top_screen) {
        let JobLine::Job(job) = line else {
            top += HEADING_HEIGHT;
            continue;
        };
        let band: Vec<&Drawn> = drawn.iter().filter(|text| (top..top + ROW_HEIGHT).contains(&text.y)).collect();
        let is_right =
            |text: &&&Drawn| std::ptr::eq(text.face, SMALL) && text.x + SMALL.width(&text.text) == LIST_RIGHT;
        let anchors: Vec<(i32, i32)> = band.iter().filter(is_right).map(|text| (text.x, text.y)).collect();
        let is_status = |text: &&&Drawn| {
            is_right(text)
                || (std::ptr::eq(text.face, SMALL)
                    && anchors.iter().any(|&(x, y)| text.y == y && text.x + SMALL.width(&text.text) == x))
        };
        let mut side: Vec<Drawn> = band.iter().filter(is_status).map(|text| (**text).clone()).collect();
        side.sort_by_key(|text| (text.y, text.x));
        let status = side.iter().map(|text| text.x).min().unwrap_or(LIST_RIGHT);
        let name_x = band.iter().filter(|text| std::ptr::eq(text.face, BODY)).map(|text| text.x).min().unwrap();
        let in_name = |text: &&&Drawn| text.x >= name_x && !is_status(text);
        let texts = band.iter().filter(in_name).map(|text| (**text).clone()).collect();
        let bar_end = has_bar(job).then(|| bar_end(&canvas, &tracing, top)).flatten();
        found.push(Row { job, texts, status, side, bar_end });
        top += ROW_HEIGHT;
    }
    found
}

/// Every Activity list of the samples.
fn lists() -> Vec<(&'static str, TopScreen)> {
    samples::tops().into_iter().filter(|(_, top_screen)| matches!(top_screen.body, Top::Jobs(_))).collect()
}

#[test]
fn no_row_writes_past_its_bar_in_any_theme() {
    for theme in Theme::ALL {
        for (name, top_screen) in lists() {
            for row in rows_of(&top_screen, theme) {
                for text in &row.texts {
                    let at = format!("{name} {theme:?} {:?} {:?}", row.job.name, text.text);
                    assert!(text.right <= row.limit(), "{at}: ink ends at {}, room at {}", text.right, row.limit());
                }
                if let Some(end) = row.bar_end {
                    assert_eq!(end, row.limit(), "{name} {theme:?} {:?}: the bar ends short of its room", row.job.name);
                }
            }
        }
    }
}

#[test]
fn a_row_without_a_bar_keeps_the_limit_a_bar_would_have() {
    let list = sample_top("activity-tail-plain");
    let rows = rows_of(&list, Theme::Dark);
    let waiting = rows.iter().find(|row| row.job.kind == Kind::Queued).expect("a waiting row");
    let removed = rows.iter().find(|row| row.job.kind == Kind::Delete).expect("a row without a bar");
    assert!(waiting.bar_end.is_none() && removed.bar_end.is_none());
    // The text fills its room and goes no further.
    for row in [waiting, removed] {
        let (dim, bright) = row.shown();
        let end = row.texts.iter().map(|text| text.right).max().unwrap();
        assert!(end <= row.limit() && row.limit() - end < 10, "{dim}{bright} ends at {end} of {}", row.limit());
    }
}

/// A tail's width from byte `from`, parts alone.
fn drawn_width(job: &JobRow, from: usize) -> i32 {
    let path = format!("{}{}", job.folder, job.name);
    let tail = &path[from..];
    let (folders, name) = tail.split_at(tail.len().saturating_sub(job.name.len()));
    if from >= job.folder.len() {
        BODY.width(CUT_MARK) + BODY.width(tail)
    } else {
        BODY.width(&format!("{CUT_MARK}{folders}")) + BODY.width(name)
    }
}

#[test]
fn a_path_too_long_shows_the_cut_mark_and_its_last_characters() {
    let list = sample_top("activity-tail-paths");
    let rows = rows_of(&list, Theme::Dark);
    let mut cut = 0;
    for row in &rows {
        let job = row.job;
        let path = format!("{}{}", job.folder, job.name);
        let (dim, bright) = row.shown();
        let shown = format!("{dim}{bright}");
        let room = row.limit() - row.texts.iter().map(|text| text.x).min().unwrap();
        if shown == path {
            assert!(BODY.width(&dim) + BODY.width(&bright) <= room, "{path} is whole but wider than its room");
            continue;
        }
        cut += 1;
        let tail = shown.strip_prefix(CUT_MARK).unwrap_or_else(|| panic!("{shown} starts with no cut mark"));
        assert!(path.ends_with(tail), "{shown} is no tail of {path}");
        assert!(bright.ends_with(job.name.as_str()) || job.name.ends_with(&bright), "{shown}: the name keeps its ink");
        // One character more is wider than the room.
        let longer = path[..path.len() - tail.len()].char_indices().last().map_or(0, |(at, _)| at);
        assert!(drawn_width(job, longer) > room, "{path}: one more character fits after {shown}");
    }
    // One path fits and four do not.
    assert_eq!((rows.len(), cut), (5, 4));
}

#[test]
fn a_name_that_is_no_path_keeps_its_middle_cut() {
    let list = sample_top("activity-tail-plain");
    let rows = rows_of(&list, Theme::Dark);
    let install = rows.iter().find(|row| row.job.kind == Kind::Install).expect("an install row");
    let (dim, bright) = install.shown();
    assert!(dim.is_empty() && bright.starts_with("The Harbor") && bright.ends_with(" 1.0.0") && bright.contains('…'));
}

/// What a row's size line says.
fn size_line(job: &JobRow) -> Option<String> {
    let canvas = Canvas::new(1, 1);
    let locale = canvas.locale();
    let (done, whole) = (size(job.done, locale), size(job.total, locale));
    match job.size {
        RowSize::None => None,
        RowSize::Whole => (job.total > 0).then_some(whole),
        RowSize::Progress if job.total > 0 => Some(canvas.language.fill(ui::Label::AmountOf, &[&done, &whole])),
        RowSize::Progress => (job.done > 0).then_some(done),
    }
}

#[test]
fn a_size_sits_under_the_note_in_the_same_type_with_its_unit() {
    let mut seen = 0;
    for name in ["activity-sizes-short", "activity-sizes-long", "activity-sizes-active", "activity-sizes-queued"] {
        for row in rows_of(&sample_top(name), Theme::Dark) {
            let Some(wanted) = size_line(row.job) else { continue };
            let waiting = row.job.kind == Kind::Queued;
            let last = row.side.last().expect("a status column");
            let at = format!("{name} {:?}", row.job.name);
            assert!(std::ptr::eq(last.face, SMALL), "{at}: the size keeps the note's type");
            assert!(last.text == wanted || wanted.ends_with(&last.text), "{at}: shows {:?} for {wanted:?}", last.text);
            assert!(last.text.ends_with(|letter: char| letter.is_alphabetic()), "{at}: {:?} has no unit", last.text);
            // Waiting or note-less rows show the size alone.
            assert_eq!(row.side.len() == 2, !waiting && !row.job.note.is_empty(), "{at}: {} lines", row.side.len());
            seen += 1;
        }
    }
    assert!(seen >= 12, "{seen} rows with sizes");
}

#[test]
fn a_row_without_a_size_keeps_its_note_alone() {
    let list = sample_top("activity-tail-results");
    let rows = rows_of(&list, Theme::Dark);
    assert!(rows.iter().all(|row| row.job.size == RowSize::None && row.side.len() == 1), "a status line too many");
}

#[test]
fn finished_rows_draw_completion_time_on_the_bottom_and_omit_when_absent() {
    for name in ["activity-times-today", "activity-times-earlier", "activity-times-12h", "activity-times-legacy"] {
        for row in rows_of(&sample_top(name), Theme::Dark) {
            let at = format!("{name} {:?}", row.job.name);
            if row.job.when.is_empty() {
                assert!(row.side.iter().all(|drawn| drawn.text != "14:02"), "{at}: unexpected time");
                continue;
            }
            let last = row.side.last().expect("a status column");
            assert!(std::ptr::eq(last.face, SMALL), "{at}: wrong face");
            assert_eq!(last.text, row.job.when, "{at}: completion time missing");
            assert_eq!(last.x + SMALL.width(&last.text), LIST_RIGHT, "{at}: not right-aligned");
            if let Some(wanted) = size_line(row.job) {
                assert!(
                    row.side.iter().any(|drawn| drawn.text.starts_with(&wanted)),
                    "{at}: size {wanted:?} missing from {:?}",
                    row.side.iter().map(|drawn| &drawn.text).collect::<Vec<_>>()
                );
            }
        }
    }
}
