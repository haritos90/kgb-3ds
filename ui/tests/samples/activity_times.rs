//! Activity rows with completion times across formats.

use server::time::TimeFormat;
use ui::lang::Label;
use ui::model::{JobLine, JobRow, Kind, RowSize, Status, Tone, TopScreen};

use super::activity::{finished, jobs, sections, window};
use super::lists::{job_row, marked, named};
use super::{GB, MB, dates, fill, text};

const LONG_PATH: &str = "/DCIM/Trips/2026/Coast Weekend/Day Three/Harbor Walk/Raw Clips/Best Takes/Harbor Trip.mp4";
const WITHOUT_BAR: &str = "/3ds/Checkpoint/saves/Pocket Garden/backups/Old Saves";

/// `hours`, `minutes` and `seconds` after midnight.
const fn hms(hours: u64, minutes: u64, seconds: u64) -> u64 {
    hours * 3600 + minutes * 60 + seconds
}

/// `hours` and `minutes` after midnight, in seconds.
const fn hm(hours: u64, minutes: u64) -> u64 {
    hms(hours, minutes, 0)
}

fn moment(day: &str, clock: u64, format: TimeFormat) -> String {
    fill(Label::TimeMomentTight, &[&dates::full(day), &dates::clock(clock, format)])
}

/// A finished row with its size, outcome and completion time.
fn done(kind: Kind, name: &str, total: f64, (note, tone): (&str, Tone), when: String) -> JobRow {
    let size = if total > 0.0 && kind != Kind::Check && kind != Kind::Scan { RowSize::Whole } else { RowSize::None };
    let row = marked(job_row(kind, name, 1.0, total, note), "", tone);
    JobRow { size, when, ..row }
}

/// Running install above today's finished rows in 24-hour time.
fn today() -> Vec<JobLine> {
    let ok = (text(Label::JobOk), Tone::Good);
    let fail = (text(Label::JobFailed), Tone::Bad);
    let running = JobRow {
        size: RowSize::Progress,
        ..marked(job_row(Kind::Install, "Island Villa: New Day", 0.41, 1.8 * GB, "41% · 1:12"), "1.0.0", Tone::Muted)
    };
    let installed = marked(
        done(
            Kind::Install,
            &named(Label::JobInstalled, "Checkpoint"),
            2.1 * MB,
            (&ok.0, ok.1),
            dates::clock(hm(14, 2), TimeFormat::TwentyFourHour),
        ),
        "3.8.0",
        Tone::Good,
    );
    let ended = vec![
        installed,
        done(
            Kind::Download,
            LONG_PATH,
            310.0 * MB,
            (&ok.0, ok.1),
            dates::clock(hm(13, 58), TimeFormat::TwentyFourHour),
        ),
        done(
            Kind::Upload,
            "/3ds/Lantern Bay.3dsx",
            1.2 * MB,
            (&fail.0, fail.1),
            dates::clock(hm(13, 40), TimeFormat::TwentyFourHour),
        ),
        done(Kind::Delete, WITHOUT_BAR, 0.0, (&ok.0, ok.1), dates::clock(hm(12, 15), TimeFormat::TwentyFourHour)),
    ];
    sections(vec![running], Vec::new(), ended)
}

/// Earlier-day rows with date and 24-hour time, sized and unsized.
fn earlier() -> Vec<JobLine> {
    let ok = (text(Label::JobOk), Tone::Good);
    let warn = (text(Label::JobWarning), Tone::Warn);
    let cancelled = (text(Label::JobCancelled), Tone::Muted);
    let rows = vec![
        done(
            Kind::Download,
            LONG_PATH,
            1023.0 * GB,
            (&ok.0, ok.1),
            moment("2026-11-24", hm(23, 59), TimeFormat::TwentyFourHour),
        ),
        done(
            Kind::Copy,
            "/3ds/Themes",
            41.2 * MB,
            (&cancelled.0, cancelled.1),
            moment("2026-11-24", hm(18, 12), TimeFormat::TwentyFourHour),
        ),
        done(
            Kind::Uninstall,
            "Pocket Garden",
            0.6 * GB,
            (&warn.0, warn.1),
            moment("2026-11-20", hm(9, 5), TimeFormat::TwentyFourHour),
        ),
        done(
            Kind::Delete,
            WITHOUT_BAR,
            0.0,
            (&ok.0, ok.1),
            moment("2026-11-18", hm(8, 30), TimeFormat::TwentyFourHour),
        ),
        done(
            Kind::Check,
            &fill(Label::JobCheckApp, &[]),
            1.0,
            (&ok.0, ok.1),
            moment("2026-11-15", hm(7, 0), TimeFormat::TwentyFourHour),
        ),
    ];
    finished(rows)
}

/// Same-day and earlier-day rows in 12-hour format, widest clock included.
fn twelve_hour() -> TopScreen {
    let ok = (text(Label::JobOk), Tone::Good);
    let fail = (text(Label::JobFailed), Tone::Bad);
    let cancelled = (text(Label::JobCancelled), Tone::Muted);
    let rows = vec![
        done(Kind::Download, LONG_PATH, 310.0 * MB, (&ok.0, ok.1), dates::clock(hm(12, 59), TimeFormat::TwelveHour)),
        done(
            Kind::Upload,
            "/3ds/Lantern Bay.3dsx",
            1.2 * MB,
            (&fail.0, fail.1),
            dates::clock(hm(9, 5), TimeFormat::TwelveHour),
        ),
        done(
            Kind::Download,
            LONG_PATH,
            1023.0 * GB,
            (&ok.0, ok.1),
            moment("2026-11-24", hm(12, 59), TimeFormat::TwelveHour),
        ),
        done(
            Kind::Copy,
            "/3ds/Themes",
            41.2 * MB,
            (&cancelled.0, cancelled.1),
            moment("2026-05-29", hms(12, 59, 59), TimeFormat::TwelveHourSeconds),
        ),
        done(Kind::Delete, WITHOUT_BAR, 0.0, (&ok.0, ok.1), moment("2026-11-18", hm(12, 0), TimeFormat::TwelveHour)),
    ];
    let mut screen = jobs(window(finished(rows), 0, 1), "");
    screen.status = Status { clock: dates::clock(hm(14, 5), TimeFormat::TwelveHour), ..screen.status };
    screen
}

/// Timestamped, unfinished and legacy timeless rows side by side.
fn legacy() -> Vec<JobLine> {
    let ok = (text(Label::JobOk), Tone::Good);
    let fail = (text(Label::JobFailed), Tone::Bad);
    let unfinished = JobRow {
        size: RowSize::Progress,
        ..marked(
            job_row(Kind::Download, "Harbor Lights.cia", 0.62, 1.6 * GB, &text(Label::JobUnfinished)),
            "",
            Tone::Warn,
        )
    };
    let rows = vec![
        unfinished,
        done(Kind::Copy, "/3ds/Themes", 41.2 * MB, (&ok.0, ok.1), dates::clock(hm(14, 2), TimeFormat::TwentyFourHour)),
        done(Kind::Download, LONG_PATH, 310.0 * MB, (&ok.0, ok.1), String::new()),
        done(Kind::Upload, "/3ds/Lantern Bay.3dsx", 1.2 * MB, (&fail.0, fail.1), String::new()),
        done(Kind::Delete, WITHOUT_BAR, 0.0, (&ok.0, ok.1), String::new()),
    ];
    finished(rows)
}

/// Every top screen of rows with completion times.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("activity-times-today", jobs(window(today(), 0, 1), "1.9 MB/s in all")),
        ("activity-times-earlier", jobs(window(earlier(), 0, 1), "")),
        ("activity-times-12h", twelve_hour()),
        ("activity-times-legacy", jobs(window(legacy(), 0, 2), "")),
    ]
}
