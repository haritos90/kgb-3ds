//! Activity's background jobs: the `/3ds` scan and the update check.

use ui::lang::Label;
use ui::model::{
    Action, Bottom, BottomScreen, Command, Counts, Hint, JobDetail, JobList, JobPanel, JobRow, Key, Kind, Line, List,
    Notice, Picker, Prompt, Tab, Tone, Top, TopScreen, WhenDone,
};

use super::lists::{activity, job_options, job_row, lone, marked, named, when_done};
use super::{GB, MB, fill, history, own, text};

/// A failed job's ending, as its row says it.
fn failed() -> String {
    text(Label::JobFailed)
}

pub(super) fn update_check() -> String {
    text(Label::JobCheck)
}

pub(super) fn title_scan() -> String {
    text(Label::JobTitles)
}

/// An uninstall as the app names it: title, then parts.
const UNINSTALL: &str = "Quarry Hunters 4 Ultimate · Base, Update, DLC";
const UNINSTALL_BYTES: f64 = 2.8 * GB;
const GAME: (&str, f64) = (UNINSTALL, UNINSTALL_BYTES);
/// Its base went, its update stayed.
const PARTLY: (&str, f64) = ("Island Villa: New Day · Base, Update", 1.5 * GB);
const PARTLY_FREED: f64 = 1.4 / 1.5;

/// Scan, check, queued install.
fn running() -> Vec<JobRow> {
    vec![
        job_row(Kind::Scan, &title_scan(), 412.0 / 1240.0, 1240.0, "33% · 0:08"),
        job_row(Kind::Check, &update_check(), 0.0, 1.0, "0 of 1"),
        job_row(Kind::Queued, "FBI.cia", 0.0, 1.9 * MB, "Waiting"),
    ]
}

/// The newest first: the check, the scan, two installs.
fn finished() -> Vec<JobRow> {
    vec![
        ok(job_row(Kind::Check, &fill(Label::JobCheckApp, &[]), 1.0, 1.0, "0.22.0 available")),
        ok(job_row(Kind::Scan, &title_scan(), 1.0, 1309.0, "OK")),
        marked(
            job_row(Kind::Install, &named(Label::JobInstalled, "Checkpoint"), 1.0, 2.1 * MB, "OK"),
            "3.8.0",
            Tone::Good,
        ),
        marked(job_row(Kind::Install, "FBI", 1.0, 1.9 * MB, &failed()), "2.6.1", Tone::Bad),
    ]
}

/// A check that failed only warns; then the scans.
fn failures() -> Vec<JobRow> {
    let mut rows = finished();
    rows[0] = marked(job_row(Kind::Check, &update_check(), 1.0, 1.0, &failed()), "", Tone::Warn);
    rows
}

/// The games table's check: running, done or failed.
fn games_table(end: Option<bool>) -> Vec<JobRow> {
    let games = text(Label::JobGames);
    let homebrew = ok(job_row(Kind::Check, &update_check(), 1.0, 1.0, "OK"));
    match end {
        None => vec![
            job_row(Kind::Check, &games, 1.0 / 3.0, 3.0, "1 of 3"),
            job_row(Kind::Check, &fill(Label::JobCheckApp, &[]), 0.0, 1.0, "0 of 1"),
        ],
        Some(true) => vec![ok(job_row(Kind::Check, &games, 1.0, 3.0, "OK")), homebrew],
        Some(false) => vec![marked(job_row(Kind::Check, &games, 1.0, 3.0, &failed()), "", Tone::Warn), homebrew],
    }
}

/// An uninstall running, and two that ended.
fn uninstalls(is_done: bool) -> Vec<JobRow> {
    if !is_done {
        let install = marked(job_row(Kind::Install, "Checkpoint", 0.6, 2.1 * MB, "60% · 0:02"), "3.8.0", Tone::Muted);
        return vec![job_row(Kind::Uninstall, UNINSTALL, 0.35, UNINSTALL_BYTES, "35% · 0:04"), install];
    }
    vec![
        ok(job_row(Kind::Uninstall, UNINSTALL, 1.0, UNINSTALL_BYTES, "OK")),
        marked(job_row(Kind::Uninstall, PARTLY.0, PARTLY_FREED, PARTLY.1, &failed()), "", Tone::Bad),
        ok(job_row(Kind::Scan, &title_scan(), 1.0, 69.0, "OK")),
    ]
}

/// An uninstall's card: running, done or failed.
fn uninstall((name, bytes): (&str, f64), part: f64, end: Option<(&str, bool)>) -> JobDetail {
    let rate = (700.0 * MB) as u64;
    let running = end.is_none();
    let tone = match end {
        None => Tone::Muted,
        Some((_, true)) => Tone::Bad,
        Some((_, false)) => Tone::Good,
    };
    JobDetail {
        kind: Kind::Uninstall,
        name: own(name),
        version: String::new(),
        peer: end.map_or_default(|(word, _)| own(word)),
        note: String::new(),
        done: (bytes * part) as u64,
        total: bytes as u64,
        rate: if running { rate } else { 0 },
        elapsed: if running { 2 } else { 6 },
        left: running.then_some(4),
        history: if running { history(rate as u32) } else { Vec::new() },
        peak: if running { rate as u32 } else { 0 },
        counts: Counts::Bytes,
        tone,
        found: 0,
        advice: Vec::new(),
    }
}

fn ok(row: JobRow) -> JobRow {
    JobRow { tone: Tone::Good, ..row }
}

fn list(is_done: bool, rows: Vec<JobRow>) -> TopScreen {
    let lines = if is_done { super::activity::finished(rows) } else { super::activity::running(rows) };
    let rows = List { cursor: Some(1), total: lines.len(), rows: lines, first: 0 };
    let (summary, when_done, empty) = (String::new(), String::new(), text(Label::EmptyNoActivity));
    activity(JobList { summary, when_done, empty, rows })
}

/// Running jobs with Power off waiting for their end.
fn powering_off() -> TopScreen {
    let mut screen = list(false, uninstalls(false));
    if let Top::Jobs(jobs) = &mut screen.body {
        jobs.when_done = own("Power off when done");
    }
    screen
}

/// What follows once every job ends; Power off chosen.
fn when_done_list() -> Picker {
    let options = vec![own("Nothing"), text(Label::WhenDoneExit), own("Restart"), own("Power off")];
    Picker {
        title: own("When Activities are done"),
        options,
        selected: Some(0),
        default: Some(0),
        cursor: 3,
        offset: 0,
        samples: Vec::new(),
    }
}

/// The value under the pad and its effect, while choosing.
fn when_done_card() -> TopScreen {
    let effect = vec![Line::new(own("Console will turn off when Activities are completed."), Tone::Muted)];
    let card = Notice { title: own("Power off"), lines: effect, progress: None, actions: Vec::new(), pressed: None };
    let hints = vec![Hint::new(vec![Key::A], own("Select")), Hint::new(vec![Key::B], own("Back"))];
    TopScreen { hints, ..lone(Top::Notice(card)) }
}

/// Power off picked: what it does, before it is set.
fn when_done_confirm() -> Prompt {
    Prompt {
        title: own("Power off when done?"),
        title_warning: None,
        subtitle: String::new(),
        name: String::new(),
        lines: vec![Line::new(own("Console will turn off when Activities are completed."), Tone::Plain)],
        cancel: Command::new(Key::B, own("Cancel")),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: None,
        confirm: Some(Command::new(Key::Y, own("Confirm"))),
        is_dangerous: false,
        hint: own("Planned actions are shown in the Activity tab."),
    }
}

/// A job that counts items: no byte speed, no graph.
pub(super) fn counting(kind: Kind, name: &str, (done, total): (u64, u64), elapsed: u64) -> JobDetail {
    JobDetail {
        kind,
        name: own(name),
        version: String::new(),
        peer: String::new(),
        note: String::new(),
        done,
        total,
        rate: 0,
        elapsed,
        left: None,
        history: Vec::new(),
        peak: 0,
        counts: if kind == Kind::Scan { Counts::Titles } else { Counts::Items },
        tone: Tone::Muted,
        found: 0,
        advice: Vec::new(),
    }
}

/// The sample scan, four seconds in.
fn scan() -> JobDetail {
    let history = vec![96, 140, 88, 103];
    JobDetail {
        rate: 103,
        left: Some(8),
        peak: 140,
        history,
        found: 18,
        ..counting(Kind::Scan, &title_scan(), (412, 1240), 4)
    }
}

/// The titles and dates read at start; two on NAND.
fn titles() -> JobDetail {
    let history = vec![12, 30, 27];
    let done = counting(Kind::Scan, &title_scan(), (69, 69), 3);
    let (peer, note, tone) = (own("OK"), own("2 on NAND"), Tone::Good);
    JobDetail { counts: Counts::Titles, found: 67, peer, note, tone, peak: 30, history, ..done }
}

/// The installed titles being listed, before their dates.
fn listing() -> JobDetail {
    let history = vec![4, 6, 5];
    let reading = counting(Kind::Scan, &title_scan(), (40, 69), 8);
    JobDetail { counts: Counts::Titles, rate: 5, left: Some(6), peak: 6, history, ..reading }
}

/// The check, done, with a newer build of the app.
fn checked() -> JobDetail {
    JobDetail {
        peer: fill(Label::JobAvailable, &[&format!("{} 0.22.0", ui::lang::app::NAME)]),
        tone: Tone::Good,
        ..counting(Kind::Check, &update_check(), (1, 1), 3)
    }
}

/// A check that ended on `who`'s error status.
fn answered(name: &str, who: &str, status: u32) -> JobDetail {
    let peer = fill(Label::ErrorSiteAnswered, &[who, &status.to_string()]);
    JobDetail { tone: Tone::Warn, peer, ..counting(Kind::Check, name, (0, 1), 2) }
}

pub(super) fn at(position: &str, item: JobDetail, is_done: bool, actions: Vec<Action>) -> BottomScreen {
    let when_done = when_done("Nothing", false, !is_done);
    let (item, position) = (Some(Box::new(item)), own(position));
    let body = Bottom::JobPanel(JobPanel { item, position, actions, when_done, picker: None });
    BottomScreen { tab: Tab::Activity, body, prompt: None, flow: None, held: None }
}

/// The uninstall running, with the When done control as given.
fn waiting(when: WhenDone, picker: Option<Picker>) -> BottomScreen {
    let mut screen = at("1 of 2", uninstall(GAME, 0.35, None), false, job_options());
    if let Bottom::JobPanel(panel) = &mut screen.body {
        (panel.when_done, panel.picker) = (when, picker);
    }
    screen
}

/// X on a running uninstall: what it can cancel.
fn options_bottom() -> BottomScreen {
    super::activity::options(UNINSTALL, [true, true, false, false, false, false], true)
}

/// The list above the Options, which take A and B.
fn options_top() -> TopScreen {
    super::activity::choosing(list(false, uninstalls(false)))
}

/// Exit planned while a delete runs.
pub fn planned_top() -> TopScreen {
    let mut screen = powering_off();
    if let Top::Jobs(jobs) = &mut screen.body {
        jobs.when_done = own("Exit when done");
    }
    screen
}

pub fn planned_bottom() -> BottomScreen {
    waiting(when_done(&text(Label::WhenDoneExit), true, true), None)
}

/// Every top screen of the jobs samples, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let sectioned = super::activity::tops();
    let jobs = vec![
        ("jobs-list-checks", list(false, running())),
        ("jobs-list-checks-done", list(true, finished())),
        ("jobs-list-check-failed", list(true, failures())),
        ("jobs-list-games-table", list(false, games_table(None))),
        ("jobs-list-games-table-done", list(true, games_table(Some(true)))),
        ("jobs-list-games-table-failed", list(true, games_table(Some(false)))),
        ("jobs-list-uninstall", list(false, uninstalls(false))),
        ("jobs-list-uninstall-done", list(true, uninstalls(true))),
        ("activity-when-done-set", powering_off()),
        ("activity-when-done-list", when_done_card()),
        ("activity-options", options_top()),
    ];
    jobs.into_iter().chain(sectioned).collect()
}

/// Every touch screen of the jobs samples, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let sectioned = super::activity::bottoms();
    let jobs = vec![
        ("jobs-panel-scan", at("1 of 3", scan(), false, job_options())),
        ("jobs-panel-check", at("2 of 3", counting(Kind::Check, &update_check(), (0, 1), 2), false, job_options())),
        (
            "jobs-panel-games-table",
            at("1 of 2", counting(Kind::Check, &text(Label::JobGames), (1, 3), 1), false, job_options()),
        ),
        ("jobs-panel-check-done", at("1 of 5", checked(), true, job_options())),
        (
            "jobs-panel-check-failed",
            at(
                "1 of 5",
                JobDetail { tone: Tone::Warn, peer: own("operation failed"), ..checked() },
                true,
                job_options(),
            ),
        ),
        ("jobs-panel-check-answered", at("1 of 5", answered(&update_check(), "GitHub", 404), true, job_options())),
        (
            "jobs-panel-check-answered-app",
            at(
                "2 of 5",
                answered(&fill(Label::JobCheckApp, &[ui::lang::app::NAME]), "GitHub", 404),
                true,
                job_options(),
            ),
        ),
        (
            "jobs-panel-check-answered-host",
            at("1 of 5", answered(&update_check(), "mirror.example.org", 503), true, job_options()),
        ),
        (
            "jobs-panel-check-answered-long",
            at(
                "1 of 5",
                answered(&update_check(), "releases.mirror-of-the-list.example.org", 503),
                true,
                job_options(),
            ),
        ),
        ("jobs-panel-titles", at("2 of 5", titles(), true, job_options())),
        ("jobs-panel-titles-listing", at("1 of 2", listing(), false, job_options())),
        ("jobs-panel-uninstall", at("1 of 2", uninstall(GAME, 0.35, None), false, job_options())),
        ("jobs-panel-uninstall-done", at("1 of 3", uninstall(GAME, 1.0, Some(("OK", false))), true, job_options())),
        (
            "jobs-panel-uninstall-failed",
            at("2 of 3", uninstall(PARTLY, PARTLY_FREED, Some(("operation failed", true))), true, job_options()),
        ),
        ("activity-options", options_bottom()),
        ("activity-when-done-list", waiting(when_done("Nothing", false, true), Some(when_done_list()))),
        ("activity-when-done-set", waiting(when_done("Power off", true, true), None)),
        (
            "activity-when-done-confirm",
            BottomScreen {
                prompt: Some(when_done_confirm().into()),
                ..waiting(when_done("Nothing", false, true), None)
            },
        ),
    ];
    jobs.into_iter().chain(sectioned).collect()
}
