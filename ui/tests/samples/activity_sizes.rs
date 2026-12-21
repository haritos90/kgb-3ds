//! Activity rows with the size of what they move.

use ui::lang::Label;
use ui::model::{JobLine, JobRow, Kind, RowSize, Tone, TopScreen};

use super::activity::{jobs, sections, window};
use super::lists::{job_row, marked};
use super::{GB, MB, text};

const LONG_PATH: &str = "/DCIM/Trips/2026/Coast Weekend/Day Three/Harbor Walk/Raw Clips/Best Takes/Harbor Trip.mp4";
const LONG_TITLE: &str = "Checkpoint with a Name Far Wider than the Room Left";

/// `row` showing `size`.
fn shown(row: JobRow, size: RowSize) -> JobRow {
    JobRow { size, ..row }
}

fn running(name: &str, part: f64, total: f64, note: &str) -> JobRow {
    shown(job_row(Kind::Download, name, part, total, note), RowSize::Progress)
}

fn waiting(name: &str, total: f64) -> JobRow {
    shown(job_row(Kind::Queued, name, 0.0, total, &text(Label::JobWaiting)), RowSize::Whole)
}

fn ended(kind: Kind, name: &str, total: f64, (note, tone): (Label, Tone)) -> JobRow {
    shown(marked(job_row(kind, name, 1.0, total, &text(note)), "", tone), RowSize::Whole)
}

/// A running, a waiting and a done row, short names.
fn short() -> Vec<JobLine> {
    let installing = JobRow { kind: Kind::Install, ..running("Checkpoint", 0.41, 1.8 * GB, "41% · 1:12") };
    let done = ended(Kind::Install, "Checkpoint", 2.1 * MB, (Label::JobOk, Tone::Good));
    sections(vec![marked(installing, "1.0.0", Tone::Muted)], vec![waiting("FBI.cia", 1.9 * MB)], vec![done])
}

/// The same states with names wider than their room.
fn long() -> Vec<JobLine> {
    let ok = (Label::JobOk, Tone::Good);
    let active = vec![running(LONG_PATH, 0.62, 1.8 * GB, "62% · 1:05")];
    let queued = vec![waiting(&format!("{LONG_TITLE}.cia"), 1.8 * GB)];
    sections(active, queued, vec![ended(Kind::Download, LONG_PATH, 310.0 * MB, ok)])
}

/// Running rows: short, long, wide, whole unknown.
fn active() -> Vec<JobLine> {
    let unknown = JobRow { done: (48.0 * MB) as u64, total: 0, ..running("/music/Albums", 0.0, 0.0, "") };
    let rows = vec![
        running("/3ds/Themes", 0.6, 40.0 * MB, "60% · 0:08"),
        running(LONG_PATH, 0.62, 1.8 * GB, "62% · 1:05"),
        running(LONG_PATH, 0.97, 1023.0 * GB, "97% · 9:59:59"),
        unknown,
    ];
    sections(rows, Vec::new(), Vec::new())
}

/// Waiting rows: short, long, wide, whole unknown.
fn queued() -> Vec<JobLine> {
    let unknown = shown(job_row(Kind::Delete, "/3ds/Themes", 0.0, 0.0, &text(Label::JobQueued)), RowSize::Whole);
    let rows = vec![
        waiting("FBI.cia", 1.9 * MB),
        waiting(&format!("{LONG_TITLE}.cia"), 1.8 * GB),
        waiting(LONG_PATH, 1023.0 * GB),
        unknown,
    ];
    sections(Vec::new(), rows, Vec::new())
}

/// Done rows: short, long, wide and a failure.
fn done() -> Vec<JobLine> {
    let ok = (Label::JobOk, Tone::Good);
    let rows = vec![
        ended(Kind::Copy, "/3ds/Themes", 41.2 * MB, ok),
        ended(Kind::Download, LONG_PATH, 310.0 * MB, ok),
        ended(Kind::Download, LONG_PATH, 1023.0 * GB, ok),
        ended(Kind::Upload, "/3ds/Lantern Bay.3dsx", 1.2 * MB, (Label::JobFailed, Tone::Bad)),
    ];
    sections(Vec::new(), Vec::new(), rows)
}

/// Every top screen of rows with sizes, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("activity-sizes-short", jobs(window(short(), 0, 1), "1.9 MB/s in all")),
        ("activity-sizes-long", jobs(window(long(), 0, 1), "1.9 MB/s in all")),
        ("activity-sizes-active", jobs(window(active(), 0, 2), "1.9 MB/s in all")),
        ("activity-sizes-queued", jobs(window(queued(), 0, 2), "")),
        ("activity-sizes-done", jobs(window(done(), 0, 2), "")),
    ]
}
