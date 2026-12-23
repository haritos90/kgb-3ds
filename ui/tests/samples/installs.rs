//! Installs named by what they do: install, update or downgrade.

use ui::lang::Label;
use ui::model::{Bottom, BottomScreen, Counts, JobDetail, JobList, JobPanel, JobRow, Kind, List, Tab, Tone, TopScreen};

use super::jobs::{title_scan, update_check};
use super::lists::{activity, items, job_options, job_row, marked, named, when_done};
use super::{GB, LONG_TITLE, MB, capital, history, own, text};

const NEW: &str = "1.0.0";
const NEWER: &str = "1.0.0 → 1.2.0";
const OLDER: &str = "3.0.0 → 1.0.0";
const APP: &str = ui::lang::app::NAME;
const APP_CHANGE: &str = "0.25.24 → 0.25.25";
/// What `kind` brings to the long title.
const KINDS: [(Kind, &str); 3] = [(Kind::Install, NEW), (Kind::Update, NEWER), (Kind::Downgrade, OLDER)];

/// The finished name of an install of `kind`.
fn installed(kind: Kind, title: &str) -> String {
    let label = match kind {
        Kind::Update => Label::JobInstalledUpdate,
        Kind::Downgrade => Label::JobInstalledDowngrade,
        _ => Label::JobInstalled,
    };
    named(label, title)
}

fn row(kind: Kind, name: &str, version: &str, (part, note): (f64, &str), tone: Tone) -> JobRow {
    marked(job_row(kind, name, part, 1.8 * GB, note), version, tone)
}

/// One install of `kind` running, one waiting, the scan.
fn running(kind: Kind, version: &str) -> Vec<JobRow> {
    vec![
        row(kind, LONG_TITLE, version, (0.41, "41% · 1:12"), Tone::Muted),
        job_row(Kind::Queued, "FBI.cia", 0.0, 1.9 * MB, "Waiting"),
        job_row(Kind::Scan, &title_scan(), 412.0 / 1240.0, 1240.0, "33% · 0:08"),
    ]
}

/// Each kind long, KGB's update, a failure, a cancel.
fn ended() -> Vec<JobRow> {
    let done =
        |(kind, version): (Kind, &str)| row(kind, &installed(kind, LONG_TITLE), version, (1.0, "OK"), Tone::Good);
    let mut rows = vec![row(Kind::Update, &installed(Kind::Update, APP), APP_CHANGE, (1.0, "OK"), Tone::Good)];
    rows.extend(KINDS.map(done));
    rows.push(row(Kind::Install, "Cloud Archer Rising", "0.0.0", (0.3, "Failed"), Tone::Bad));
    rows.push(row(Kind::Update, "Dash Karts 7", NEWER, (0.6, "Cancelled"), Tone::Muted));
    rows
}

/// Every kind of tag beside every kind of ending.
fn mixed() -> Vec<JobRow> {
    let checkpoint = installed(Kind::Downgrade, "Checkpoint");
    vec![
        marked(job_row(Kind::Check, &update_check(), 1.0, 1.0, "Failed"), "", Tone::Warn),
        row(Kind::Downgrade, &checkpoint, "3.9.0 → 3.8.0", (1.0, "OK"), Tone::Good),
        marked(job_row(Kind::Copy, &items(3), 0.4, 12.0 * MB, "Cancelled"), "", Tone::Muted),
        marked(job_row(Kind::Delete, &items(4), 0.5, 4.0, "Cancelled"), "", Tone::Muted),
        marked(job_row(Kind::Uninstall, "Island Villa: New Day · Base", 0.2, GB, "Failed"), "", Tone::Bad),
        marked(job_row(Kind::Scan, &title_scan(), 1.0, 69.0, "OK"), "", Tone::Good),
    ]
}

fn list(is_done: bool, rows: Vec<JobRow>) -> TopScreen {
    let lines = if is_done { super::activity::finished(rows) } else { super::activity::running(rows) };
    let rows = List { cursor: Some(1), total: lines.len(), rows: lines, first: 0 };
    let (summary, when_done, empty) = (String::new(), String::new(), text(Label::EmptyNoActivity));
    activity(JobList { summary, when_done, empty, rows })
}

/// An install's card: running, or ended with `peer` in `tone`.
fn card(kind: Kind, (name, version): (&str, &str), end: Option<(&str, Tone)>) -> JobDetail {
    let rate = (1.9 * MB) as u64;
    let running = end.is_none();
    let total = 1.8 * GB;
    JobDetail {
        kind,
        name: own(name),
        version: own(version),
        peer: end.map_or_default(|(peer, _)| own(peer)),
        note: String::new(),
        done: (total * if running { 0.41 } else { 1.0 }) as u64,
        total: total as u64,
        rate: if running { rate } else { 0 },
        elapsed: if running { 49 } else { 121 },
        left: running.then_some(72),
        history: if running { history(rate as u32) } else { Vec::new() },
        peak: if running { rate as u32 } else { 0 },
        counts: Counts::Bytes,
        tone: end.map_or(Tone::Muted, |(_, tone)| tone),
        found: 0,
        advice: Vec::new(),
    }
}

fn at(item: JobDetail, is_done: bool) -> BottomScreen {
    let actions = job_options();
    let when_done = when_done("Nothing", false, !is_done);
    let (item, position) = (Some(Box::new(item)), own("1 of 3"));
    let body = Bottom::JobPanel(JobPanel { item, position, actions, when_done, picker: None });
    BottomScreen { tab: Tab::Activity, body, prompt: None, flow: None, held: None }
}

/// Every top screen of the install kinds, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("jobs-list-install-long", list(false, running(Kind::Install, NEW))),
        ("jobs-list-update-long", list(false, running(Kind::Update, NEWER))),
        ("jobs-list-downgrade-long", list(false, running(Kind::Downgrade, OLDER))),
        ("jobs-list-installs-done", list(true, ended())),
        ("jobs-list-mixed-done", list(true, mixed())),
    ]
}

/// Every touch screen of the install kinds, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let long = |kind: Kind, version| card(kind, (LONG_TITLE, version), None);
    let done = |kind: Kind, version| at(card(kind, (LONG_TITLE, version), Some(("OK", Tone::Good))), true);
    let failed = card(Kind::Install, ("Cloud Archer Rising", "0.0.0"), Some(("Insufficient SD space", Tone::Bad)));
    let same = card(Kind::Install, (APP, "0.25.25"), Some((&capital(Label::ErrorSameVersion), Tone::Bad)));
    let refused = capital(Label::ErrorCertificateWrongName);
    let unproven = card(Kind::Install, ("Cloud Archer Rising", "1.2.0"), Some((&refused, Tone::Bad)));
    let mut save_kept = card(Kind::Update, ("Lantern Bay", NEWER), Some((&text(Label::JobOk), Tone::Good)));
    save_kept.note = text(Label::JobSaveKept);
    let mut save_restored = card(Kind::Downgrade, ("Lantern Bay", OLDER), Some((&text(Label::JobOk), Tone::Good)));
    save_restored.note = text(Label::JobSaveRestored);
    let size_changed = capital(Label::ErrorSaveSizeChanged);
    let save_warning = card(Kind::Install, ("Puzzle Blocks", NEW), Some((&size_changed, Tone::Warn)));
    let mut save_cancelled =
        card(Kind::Downgrade, ("Lantern Bay", OLDER), Some((&text(Label::JobCancelled), Tone::Muted)));
    save_cancelled.note = text(Label::JobSaveBackupKept);
    vec![
        ("jobs-panel-install-long", at(long(Kind::Install, NEW), false)),
        ("jobs-panel-update-long", at(long(Kind::Update, NEWER), false)),
        ("jobs-panel-downgrade-long", at(long(Kind::Downgrade, OLDER), false)),
        ("jobs-panel-installed-long", done(Kind::Install, NEW)),
        ("jobs-panel-updated-long", done(Kind::Update, NEWER)),
        ("jobs-panel-downgraded-long", done(Kind::Downgrade, OLDER)),
        ("jobs-panel-kgb-updated", at(card(Kind::Update, (APP, APP_CHANGE), Some(("OK", Tone::Good))), true)),
        ("jobs-panel-install-failed", at(failed, true)),
        ("jobs-panel-kgb-same-version", at(same, true)),
        ("jobs-panel-install-certificate-refused", at(unproven, true)),
        ("jobs-panel-reinstall-save-kept", at(save_kept, true)),
        ("jobs-panel-downgrade-save-restored", at(save_restored, true)),
        ("jobs-panel-reinstall-save-warning", at(save_warning, true)),
        ("jobs-panel-reinstall-cancelled-backup", at(save_cancelled, true)),
    ]
}
