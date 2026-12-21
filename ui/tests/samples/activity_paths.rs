//! Activity rows with text wider than their room.

use ui::lang::Label;
use ui::model::{JobLine, JobRow, Kind, Tone, TopScreen};

use super::activity::{finished, jobs, sections, window};
use super::lists::{items, job_row, marked};
use super::{GB, LONG_TITLE, MB, fill, text};

/// One path that fits, two that are too long.
const FITS: &str = "/DCIM/Coast Weekend/Harbor Trip.mp4";
const A_LITTLE_TOO_LONG: &str = "/DCIM/Trips/2026/Coast Weekend/Harbor Trip.mp4";
const FAR_TOO_LONG: &str = "/DCIM/Trips/2026/Coast Weekend/Day Three/Harbor Walk/Raw Clips/Best Takes/Harbor Trip.mp4";
/// A name too wide with no folder before it.
const LONG_NAME: &str = "/Harbor Trip, Evening Cut, Extended Edition with Every Clip Kept from the Coast Weekend.mp4";
const NON_LATIN: &str = "/Музыка/Альбомы/Лунный сад/Прогулка по набережной.mp3";
const WITHOUT_BAR: &str = "/3ds/Checkpoint/saves/Pocket Garden/backups/Old Saves";

fn done(kind: Kind, name: &str, size: f64, note: &str, tone: Tone) -> JobRow {
    marked(job_row(kind, name, 1.0, size, note), "", tone)
}

fn download(name: &str, part: f64, note: &str) -> JobRow {
    job_row(Kind::Download, name, part, 310.0 * MB, note)
}

/// Five paths: one fits, four are too long.
fn paths() -> Vec<JobRow> {
    let ok = text(Label::JobOk);
    [FITS, A_LITTLE_TOO_LONG, FAR_TOO_LONG, LONG_NAME, NON_LATIN]
        .map(|name| done(Kind::Download, name, 310.0 * MB, &ok, Tone::Good))
        .into()
}

/// The widest result, the shortest, and two between.
fn results() -> Vec<JobLine> {
    let running = job_row(Kind::Download, FAR_TOO_LONG, 0.41, 310.0 * MB, &widest());
    let ended = vec![
        done(Kind::Download, FAR_TOO_LONG, 310.0 * MB, &text(Label::JobOk), Tone::Good),
        marked(download(FAR_TOO_LONG, 0.6, &text(Label::JobFailed)), "", Tone::Bad),
        marked(download(FAR_TOO_LONG, 0.3, &text(Label::JobCancelled)), "", Tone::Muted),
    ];
    sections(vec![running], Vec::new(), ended)
}

/// A running row's widest note: three digits and hours.
fn widest() -> String {
    fill(Label::JobPercentLeft, &["100", "9:59:59"])
}

/// A waiting row, rows without a bar, a long title.
fn plain() -> Vec<JobLine> {
    let waiting =
        job_row(Kind::Queued, "Checkpoint with a Name Far Wider than the Room Left.cia", 0.0, 2.1 * MB, "Waiting");
    let ok = text(Label::JobOk);
    let removed = done(Kind::Delete, WITHOUT_BAR, 0.0, &ok, Tone::Good);
    let copied = done(
        Kind::Copy,
        &format!("/music/Albums/Summer Evenings and Harbor Lights/{}", items(3)),
        96.0 * MB,
        &ok,
        Tone::Good,
    );
    let installed = marked(job_row(Kind::Install, LONG_TITLE, 1.0, 1.8 * GB, &ok), "1.0.0", Tone::Good);
    sections(Vec::new(), vec![waiting], vec![removed, copied, installed])
}

/// Every top screen of cut paths, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("activity-tail-paths", jobs(window(finished(paths()), 0, 3), "")),
        ("activity-tail-results", jobs(window(results(), 0, 1), "1.9 MB/s in all")),
        ("activity-tail-plain", jobs(window(plain(), 0, 2), "")),
    ]
}
