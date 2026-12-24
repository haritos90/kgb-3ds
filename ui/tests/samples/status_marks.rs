//! Status-bar CPU and RAM marks samples.

use server::time::DateFormat;
use ui::model::{BottomScreen, Status, StatusMarks, TopScreen, WebAccess};

use super::{dates, diag, home, home_top, jobs, own, status};

fn home_with_marks(marks: StatusMarks) -> TopScreen {
    let mut screen = home_top();
    screen.status.marks = Some(marks);
    screen
}

/// Old 3DS with busy CPU, high RAM and active job.
fn old_job_top() -> TopScreen {
    let marks = Some(StatusMarks::from_percents(Some(82), Some(95)));
    TopScreen { status: Status { marks, ..status() }, ..home::busy_top() }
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
    vec![("status-marks-old-job", jobs::tab(&jobs::busy(), Some(0)))]
}
