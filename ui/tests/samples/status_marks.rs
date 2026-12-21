//! Status-bar CPU and RAM marks samples.

use server::time::DateFormat;
use ui::lang::Label;
use ui::model::{
    BottomScreen, Flowing, JobList, JobRow, Kind, List, Status, StatusMarks, Tone, Top, TopScreen, WebAccess,
};

use super::activity::{card, panel, running};
use super::lists::{activity, job_row, marked};
use super::{MB, dates, diag, home_top, log, own, status, text};

/// Home with short log lines that never clip.
fn home_with_marks(marks: StatusMarks) -> TopScreen {
    let mut screen = home_top();
    screen.status.marks = Some(marks);
    if let Top::Home(home) = &mut screen.body {
        let lines: [log::Row; 3] = [
            ("14:05:01", Label::LogListening, &["80"], Tone::Plain),
            ("14:05:05", Label::LogDeviceConnected, &["192.168.1.20"], Tone::Plain),
            ("14:05:12", Label::LogDeviceConnected, &["192.168.1.31"], Tone::Plain),
        ];
        home.log = log::lines(&lines).into();
    }
    screen
}

/// Running job row short enough to keep unclipped on Activity.
fn old_job_row() -> JobRow {
    marked(job_row(Kind::Install, "Checkpoint", 0.56, 2.1 * MB, "56% · 0:04"), "3.8.0", Tone::Muted)
}

/// Old 3DS with busy CPU, high RAM and active job.
fn old_job_top() -> TopScreen {
    let lines = running(vec![old_job_row()]);
    let rows = List { cursor: Some(1), total: lines.len(), rows: lines, first: 0 };
    let mut screen = activity(JobList {
        summary: own("1.9 MB/s in all"),
        when_done: String::new(),
        empty: text(Label::EmptyNoActivity),
        rows,
    });
    screen.status = Status { marks: Some(StatusMarks::from_percents(Some(82), Some(95))), ..status() };
    screen
}

fn old_job_bottom() -> BottomScreen {
    BottomScreen { flow: Some(Flowing::jobs(5)), ..panel(card(&old_job_row(), "", "", true), "1 of 1") }
}

/// Tight real format with pills and status marks.
fn tight(web: WebAccess, clock: &str, marks: StatusMarks) -> TopScreen {
    let mut screen = home_with_marks(marks);
    screen.status = Status {
        version: own("0.25.25"),
        date: dates::full_in("2026-08-28", DateFormat::MonthNameDayYear),
        clock: own(clock),
        battery: Some(100),
        is_charging: false,
        wifi: 3,
        is_debug: true,
        has_nand_access: true,
        web,
        marks: Some(marks),
    };
    screen
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("monitor-ram-history", diag::monitor_top()),
        ("monitor-ram-history-new", diag::monitor_new_top()),
        ("monitor-ram-nearly-full", diag::monitor_nearly_full_top()),
        ("monitor-ram-start", diag::monitor_start_top()),
        ("status-marks", home_with_marks(StatusMarks::from_percents(Some(42), Some(63)))),
        ("status-marks-thresholds", home_with_marks(StatusMarks::from_percents(Some(69), Some(70)))),
        ("status-marks-thresholds-high", home_with_marks(StatusMarks::from_percents(Some(89), Some(90)))),
        ("status-marks-unknown", home_with_marks(StatusMarks::default())),
        ("status-marks-tight", tight(WebAccess::Pin, "11:59:59 PM", StatusMarks::from_percents(Some(55), Some(78)))),
        (
            "status-marks-tight-no-pin",
            tight(WebAccess::Open, "12:59:59 PM", StatusMarks::from_percents(Some(64), Some(92))),
        ),
        ("status-marks-old-job", old_job_top()),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![("status-marks-old-job", old_job_bottom())]
}
