//! Activity's one list in sections, its cards and Options.

use ui::lang::{Label, capitalized};
use ui::model::{
    Bottom, BottomScreen, Cell, Counts, Grid, Hint, JobDetail, JobLine, JobList, JobPanel, JobRow, Key, Kind, Line,
    List, Tab, Tone, TopScreen,
};
use ui::screens::JOB_LIST_ROWS;

use super::lists::{activity, items, job_options, job_row, marked, named, when_done};
use super::{GB, MB, fill, history, own, text};

/// Lines under headings; sections without rows stay out.
pub(super) fn sections(active: Vec<JobRow>, queued: Vec<JobRow>, done: Vec<JobRow>) -> Vec<JobLine> {
    let parts = [(Label::SectionActive, active), (Label::SectionQueued, queued), (Label::SectionDone, done)];
    let section = |(label, rows): (Label, Vec<JobRow>)| {
        let heading = JobLine::Section { name: text(label), count: rows.len() };
        std::iter::once(heading).chain(rows.into_iter().map(JobLine::Job))
    };
    parts.into_iter().filter(|(_, rows)| !rows.is_empty()).flat_map(section).collect()
}

/// Running rows; waiting installs in a section of their own.
pub(super) fn running(rows: Vec<JobRow>) -> Vec<JobLine> {
    let (queued, active) = rows.into_iter().partition(|row| row.kind == Kind::Queued);
    sections(active, queued, Vec::new())
}

pub(super) fn finished(rows: Vec<JobRow>) -> Vec<JobLine> {
    sections(Vec::new(), Vec::new(), rows)
}

/// The lines shown from `first`, the cursor on line `cursor`.
pub(super) fn window(lines: Vec<JobLine>, first: usize, cursor: usize) -> List<JobLine> {
    let total = lines.len();
    let rows = lines.into_iter().skip(first).take(JOB_LIST_ROWS).collect();
    List { rows, cursor: Some(cursor - first), first, total }
}

/// Activity's list as the app builds it.
pub(super) fn jobs(rows: List<JobLine>, summary: &str) -> TopScreen {
    let (summary, when_done, empty) = (own(summary), String::new(), text(Label::EmptyNoActivity));
    activity(JobList { summary, when_done, empty, rows })
}

/// Every Options cell, in order; `enabled` lights them.
pub(super) fn options(name: &str, enabled: [bool; 6], asks: bool) -> BottomScreen {
    options_saying(name, enabled, asks, [None; 6])
}

/// The Options, each greyed cell saying why when `why` does.
pub(super) fn options_saying(name: &str, enabled: [bool; 6], asks: bool, why: [Option<Label>; 6]) -> BottomScreen {
    let labels = [
        Label::ActionCancel,
        Label::ActionCancelAll,
        Label::ActionUndo,
        Label::ActionForget,
        Label::ActionInstall,
        Label::ActionResume,
    ];
    let opens = [asks, true, false, true, false, false];
    let cell = |(((label, is_enabled), opens_more), why): (((&Label, bool), bool), Option<Label>)| Cell {
        label: text(*label),
        value: why.map_or_default(text),
        is_enabled,
        is_current: false,
        opens_more,
        switch: None,
    };
    let cells = labels.iter().zip(enabled).zip(opens).zip(why).map(cell).collect();
    let cursor = enabled.iter().position(|on| *on).unwrap_or(0);
    let grid = Grid { title: text(Label::HeadOptions), note: own(name), columns: 2, cells, cursor };
    BottomScreen { tab: Tab::Activity, body: Bottom::Grid(grid), prompt: None, flow: None, held: None }
}

/// A and B while the Options are open.
pub(super) fn choosing(screen: TopScreen) -> TopScreen {
    let hints =
        vec![Hint::new(vec![Key::A], text(Label::ControlChoose)), Hint::new(vec![Key::B], text(Label::ControlBack))];
    TopScreen { hints, ..screen }
}

const VILLA: &str = "Island Villa: New Day";
const WAITING: &str = "Checkpoint.cia";
/// An uninstall that failed; its name fits the Options header.
const FAILED: &str = "Dash Karts 7 · DLC";
/// Cancel, Cancel all, Undo, Delete forever, Install, Resume, Delete.
const RUNNING_OPTIONS: [bool; 6] = [true, true, false, false, false, false];
const ENDED_OPTIONS: [bool; 6] = [false, true, false, false, false, false];

fn installing() -> JobRow {
    marked(job_row(Kind::Install, VILLA, 0.41, 1.8 * GB, "41% · 1:12"), "1.0.0", Tone::Muted)
}

fn copying() -> JobRow {
    job_row(Kind::Copy, &items(3), 0.6, 40.0 * MB, "60% · 0:08")
}

fn stalled() -> JobRow {
    let note = fill(Label::JobPercentLeft, &["41", &text(Label::JobStalled)]);
    job_row(Kind::Download, "/DCIM/Harbor Trip.mp4", 0.41, 310.0 * MB, &note)
}

fn waiting() -> JobRow {
    job_row(Kind::Queued, WAITING, 0.0, 2.1 * MB, &text(Label::JobWaiting))
}

/// Card work held behind a long job.
fn held() -> JobRow {
    job_row(Kind::Delete, "/3ds/Themes", 0.0, 0.0, &text(Label::JobQueued))
}

/// Newest first: done, failed, cancelled, done, a newer build.
fn ended() -> Vec<JobRow> {
    let ok = text(Label::JobOk);
    let installed = job_row(Kind::Install, &named(Label::JobInstalled, "Checkpoint"), 1.0, 2.1 * MB, &ok);
    let failed = job_row(Kind::Uninstall, FAILED, 0.2, GB, &text(Label::JobFailed));
    let moved = job_row(Kind::Move, &items(5), 0.4, 40.0 * MB, &text(Label::JobCancelled));
    let copied = job_row(Kind::Copy, "/3ds/Themes", 1.0, 41.2 * MB, &ok);
    let newer = job_row(Kind::Check, &text(Label::JobCheck), 1.0, 2.0, &fill(Label::JobAvailable, &["0.22.0"]));
    vec![
        marked(installed, "3.8.0", Tone::Good),
        marked(failed, "", Tone::Bad),
        marked(moved, "", Tone::Muted),
        marked(copied, "", Tone::Good),
        marked(newer, "", Tone::Good),
    ]
}

/// Newest first: warned install, cut-off upload, kept rows.
fn kept() -> Vec<JobRow> {
    let ok = text(Label::JobOk);
    let warned = named(Label::JobInstalled, "Checkpoint");
    let warned = job_row(Kind::Install, &warned, 1.0, 2.1 * MB, &text(Label::JobWarning));
    let cut = job_row(Kind::Upload, "/3ds/Lantern Bay.3dsx", 0.4, 1.2 * MB, &text(Label::JobFailed));
    let copied = job_row(Kind::Copy, "/music/Albums", 1.0, 96.0 * MB, &ok);
    let removed = job_row(Kind::Uninstall, "Pocket Garden", 1.0, 0.6 * GB, &text(Label::JobWarning));
    vec![
        marked(warned, "3.8.0", Tone::Warn),
        marked(cut, "", Tone::Bad),
        marked(copied, "", Tone::Good),
        marked(removed, "", Tone::Warn),
    ]
}

/// A morning's work: one scan, none after the install.
fn mixed() -> Vec<JobRow> {
    let ok = text(Label::JobOk);
    let done = |row: JobRow| marked(row, "", Tone::Good);
    vec![
        done(job_row(Kind::Replace, "/notes/Notes.txt", 1.0, 2.4 * MB, &ok)),
        done(job_row(Kind::Upload, "/3ds/Lantern Bay.3dsx", 1.0, 1.2 * MB, &ok)),
        done(job_row(Kind::Download, "/DCIM/Trips/2026/Coast Weekend/Harbor Trip.mp4", 1.0, 310.0 * MB, &ok)),
        marked(
            job_row(Kind::Install, &named(Label::JobInstalled, "Checkpoint"), 1.0, 2.1 * MB, &ok),
            "3.8.0",
            Tone::Good,
        ),
        done(job_row(Kind::Uninstall, "Pocket Garden", 1.0, 0.6 * GB, &ok)),
        done(job_row(Kind::Delete, "/3ds/Checkpoint/saves/Pocket Garden/backups/Old Saves", 1.0, 0.0, &ok)),
        done(job_row(Kind::Copy, &format!("/music/Albums/{}", items(3)), 1.0, 96.0 * MB, &ok)),
        done(job_row(Kind::Scan, &text(Label::JobTitles), 1.0, 42.0, &ok)),
        done(job_row(Kind::Check, &fill(Label::JobCheckApp, &[]), 1.0, 1.0, &ok)),
        marked(job_row(Kind::Check, &text(Label::JobCheck), 1.0, 1.0, &text(Label::JobFailed)), "", Tone::Warn),
    ]
}

/// Twenty finished rows: the five above, then copies.
fn many_ended() -> Vec<JobRow> {
    let ok = text(Label::JobOk);
    let copy = |i: u32| {
        let row = job_row(Kind::Copy, &items(i + 2), 1.0, f64::from(i + 1) * MB, &ok);
        marked(row, "", Tone::Good)
    };
    ended().into_iter().chain((0..15).map(copy)).collect()
}

/// Each section: one running, one waiting, five ended.
fn all() -> Vec<JobLine> {
    sections(vec![installing()], vec![waiting()], ended())
}

/// A running install above twenty finished rows.
fn scrolled() -> Vec<JobLine> {
    sections(vec![installing()], Vec::new(), many_ended())
}

/// A card for `row`: running with speed, else its end.
pub(super) fn card(row: &JobRow, peer: &str, note: &str, is_running: bool) -> JobDetail {
    let rate = (1.9 * MB) as u64;
    JobDetail {
        kind: row.kind,
        name: row.name.clone(),
        version: row.version.clone(),
        peer: own(peer),
        note: own(note),
        done: row.done,
        total: row.total,
        rate: if is_running { rate } else { 0 },
        elapsed: if is_running { 49 } else { 121 },
        left: is_running.then_some(72),
        history: if is_running { history(rate as u32) } else { Vec::new() },
        peak: if is_running { rate as u32 } else { 0 },
        counts: Counts::Bytes,
        tone: row.tone,
        found: 0,
        advice: Vec::new(),
    }
}

pub(super) fn panel(item: JobDetail, position: &str) -> BottomScreen {
    let (item, position, when_done) = (Some(Box::new(item)), own(position), when_done("Nothing", false, true));
    let body = Bottom::JobPanel(JobPanel { item, position, actions: job_options(), when_done, picker: None });
    BottomScreen { tab: Tab::Activity, body, prompt: None, flow: None, held: None }
}

/// The finished install's card, named as the title.
fn installed_card() -> JobDetail {
    JobDetail { name: own("Checkpoint"), ..card(&ended()[0], &text(Label::JobOk), "", false) }
}

/// A line of what to do after a job ended.
fn advice(label: Label, tone: Tone) -> Line {
    Line::alone(capitalized(&text(label)), tone)
}

/// A failed run of the Store, its whole size counted.
fn failed_run() -> JobRow {
    marked(job_row(Kind::Install, "Lantern Sync", 1.0, 3.4 * MB, &text(Label::JobFailed)), "", Tone::Bad)
}

fn failed_run_card() -> JobDetail {
    let advice = vec![advice(Label::FixFreeSpace, Tone::Plain), advice(Label::ErrorListStale, Tone::Warn)];
    JobDetail { advice, ..card(&failed_run(), &text(Label::ErrorSdFull), "", false) }
}

/// The same run, newest of the ended.
fn after_a_failed_run() -> Vec<JobLine> {
    sections(Vec::new(), Vec::new(), [failed_run()].into_iter().chain(ended()).collect())
}

fn failed_card() -> JobDetail {
    let advice = vec![advice(Label::FixTryAgain, Tone::Plain)];
    JobDetail { advice, ..card(&ended()[1], "operation failed", "", false) }
}

/// The warned install's card: done, the list may lag.
fn warned_card() -> JobDetail {
    let advice = vec![advice(Label::FixRefresh, Tone::Plain)];
    JobDetail { name: own("Checkpoint"), advice, ..card(&kept()[0], &text(Label::ErrorListStale), "", false) }
}

/// The finished install that passed the HOME Menu's room.
fn crowded_card() -> JobDetail {
    let words = fill(Label::JobDsiware, &["41", "40"]);
    JobDetail { name: own("Puzzle Blocks"), ..card(&kept()[0], &words, "", false) }
}

/// The card of an upload the app closed on.
fn interrupted_card() -> JobDetail {
    card(&kept()[1], &text(Label::ErrorInterrupted), "", false)
}

fn waiting_card() -> JobDetail {
    JobDetail { name: own("Checkpoint"), elapsed: 3, history: history(0), ..card(&waiting(), "", "", false) }
}

/// Every top screen of the sectioned list, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let in_all = |cursor, first| jobs(window(all(), first, cursor), "3.5 MB/s in all");
    vec![
        (
            "activity-running",
            jobs(window(sections(vec![installing(), copying()], vec![], vec![]), 0, 1), "5.3 MB/s in all"),
        ),
        (
            "activity-queued",
            jobs(
                window(sections(vec![installing(), copying()], vec![waiting(), held()], vec![]), 0, 1),
                "5.3 MB/s in all",
            ),
        ),
        ("activity-all", in_all(1, 0)),
        (
            "activity-stalled",
            jobs(window(sections(vec![installing(), stalled()], vec![], vec![]), 0, 1), "1.9 MB/s in all"),
        ),
        ("activity-done", jobs(window(finished(ended()), 0, 1), "")),
        ("activity-done-mixed", jobs(window(finished(mixed()), 0, 1), "")),
        ("activity-done-kept", jobs(window(finished(kept()), 0, 1), "")),
        ("activity-row-warning", jobs(window(finished(kept()), 0, 1), "")),
        ("activity-row-interrupted", jobs(window(finished(kept()), 0, 2), "")),
        ("activity-done-mixed-end", jobs(window(finished(mixed()), 6, 10), "")),
        ("activity-done-scrolled", jobs(window(scrolled(), 9, 12), "1.9 MB/s in all")),
        ("activity-row-running", in_all(1, 0)),
        ("activity-row-queued", in_all(3, 0)),
        ("activity-row-finished", in_all(5, 0)),
        ("activity-row-failed", in_all(6, 1)),
        ("activity-run-failed", jobs(window(after_a_failed_run(), 0, 1), "")),
        ("activity-options-running", choosing(in_all(1, 0))),
        ("activity-options-queued", choosing(in_all(3, 0))),
        ("activity-options-finished", choosing(in_all(5, 0))),
        ("activity-options-failed", choosing(in_all(6, 1))),
    ]
    .into_iter()
    .chain(super::updates::tops())
    .chain(super::activity_paths::tops())
    .chain(super::activity_sizes::tops())
    .chain(super::activity_times::tops())
    .chain(super::activity_downloads::tops())
    .collect()
}

/// Every touch screen of the sectioned list, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("activity-row-running", panel(card(&installing(), "", "", true), "1 of 1")),
        ("activity-row-queued", panel(waiting_card(), "1 of 1")),
        ("activity-row-finished", panel(installed_card(), "1 of 5")),
        ("activity-row-failed", panel(failed_card(), "2 of 5")),
        ("activity-run-failed", panel(failed_run_card(), "1 of 6")),
        ("activity-row-warning", panel(warned_card(), "1 of 4")),
        ("activity-row-dsiware", panel(crowded_card(), "1 of 4")),
        ("activity-row-interrupted", panel(interrupted_card(), "2 of 4")),
        ("activity-options-running", options(VILLA, RUNNING_OPTIONS, true)),
        ("activity-options-queued", options("Checkpoint", RUNNING_OPTIONS, true)),
        ("activity-options-finished", options("Checkpoint", ENDED_OPTIONS, false)),
        ("activity-options-failed", options(FAILED, ENDED_OPTIONS, false)),
    ]
    .into_iter()
    .chain(super::updates::bottoms())
    .chain(super::job_kinds::bottoms())
    .chain(super::activity_downloads::bottoms())
    .collect()
}
