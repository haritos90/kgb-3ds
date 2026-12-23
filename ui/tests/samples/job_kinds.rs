//! Activity rows in each colour the kinds wear.

use ui::lang::Label;
use ui::model::{BottomScreen, JobLine, JobRow, Kind, Tone, TopScreen};

use super::activity::{card, finished, jobs, panel, sections, window};
use super::lists::{items, job_row, marked, named};
use super::{GB, MB, fill, text};

/// One row per job colour, then a removal.
fn rows() -> Vec<JobRow> {
    let ok = text(Label::JobOk);
    let done = |kind, name: &str, size: f64| marked(job_row(kind, name, 1.0, size, &ok), "", Tone::Good);
    let installed = named(Label::JobInstalled, "Checkpoint");
    vec![
        done(Kind::Upload, "/3ds/Lantern Bay.3dsx", 1.2 * MB),
        done(Kind::Download, "/DCIM/Coast Weekend/Harbor Trip.mp4", 310.0 * MB),
        done(Kind::Install, &installed, 2.1 * MB),
        done(Kind::Update, &installed, 2.1 * MB),
        done(Kind::Scan, &text(Label::JobTitles), 42.0),
        done(Kind::Check, &fill(Label::JobCheckApp, &[]), 1.0),
        done(Kind::Copy, &format!("/music/Albums/{}", items(3)), 96.0 * MB),
        done(Kind::Uninstall, "Pocket Garden", 0.6 * GB),
    ]
}

/// Shows lines from `first`; line 0 is the heading.
fn list(first: usize, cursor: usize) -> TopScreen {
    jobs(window(finished(rows()), first, cursor), "")
}

/// A job at `part` of its size, running.
fn running(kind: Kind, name: &str, part: f64, total: f64) -> JobRow {
    job_row(kind, name, part, total, &format!("{:.0}% · 1:12", part * 100.0))
}

/// A job that ended with `note`, in `tone`.
fn ended(kind: Kind, name: &str, total: f64, note: Label, tone: Tone) -> JobRow {
    marked(job_row(kind, name, 1.0, total, &text(note)), "", tone)
}

/// Running, waiting and ended jobs in every label fill.
fn labelled() -> Vec<JobRow> {
    let installed = named(Label::JobInstalled, "Checkpoint");
    vec![
        running(Kind::Upload, "/3ds/Lantern Bay.3dsx", 0.62, 1.2 * MB),
        running(Kind::Download, "/DCIM/Harbor Trip.mp4", 0.35, 310.0 * MB),
        marked(running(Kind::Install, "Island Villa: New Day", 0.41, 1.8 * GB), "1.0.0", Tone::Muted),
        job_row(Kind::Queued, "Pocket Garden.cia", 0.0, 2.1 * MB, &text(Label::JobWaiting)),
        marked(ended(Kind::Update, &installed, 2.1 * MB, Label::JobOk, Tone::Good), "3.8.0", Tone::Good),
        ended(Kind::Scan, &text(Label::JobTitles), 42.0, Label::JobOk, Tone::Good),
        ended(Kind::Check, &fill(Label::JobCheckApp, &[]), 1.0, Label::JobFailed, Tone::Bad),
        ended(Kind::Copy, &format!("/music/Albums/{}", items(5)), 40.0 * MB, Label::JobCancelled, Tone::Muted),
        ended(Kind::Uninstall, "Pocket Garden", 0.6 * GB, Label::JobWarning, Tone::Warn),
    ]
}

/// The list as the app builds it: running, waiting, ended.
fn labels() -> Vec<JobLine> {
    let mut rows = labelled();
    let ended = rows.split_off(4);
    let waiting = rows.split_off(3);
    sections(rows, waiting, ended)
}

/// Six lines show at once, from `first`.
fn labels_at(first: usize, cursor: usize) -> TopScreen {
    jobs(window(labels(), first, cursor), "2.1 MB/s in all")
}

/// The card of job `at`; `peer` says why one failed.
fn labels_card(at: usize, peer: &str, position: &str) -> BottomScreen {
    panel(card(&labelled()[at], peer, "", at < 3), position)
}

pub(super) fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("jobs-labels-first", labels_card(1, "", "2 of 9")),
        ("jobs-labels-second", labels_card(6, "Operation failed", "7 of 9")),
    ]
}

pub(super) fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("jobs-labels-first", labels_at(0, 2)),
        ("jobs-labels-second", labels_at(6, 9)),
        ("jobs-list-kinds-upload-selected", list(0, 1)),
        ("jobs-list-kinds-download-selected", list(0, 2)),
        ("jobs-list-kinds-install-selected", list(0, 3)),
        ("jobs-list-kinds-scan-selected", list(0, 5)),
        ("jobs-list-kinds-check-selected", list(3, 6)),
        ("jobs-list-kinds-update-selected", list(3, 4)),
        ("jobs-list-kinds-copy-selected", list(3, 7)),
    ]
}
