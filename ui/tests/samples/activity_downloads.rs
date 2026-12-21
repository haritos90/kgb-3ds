//! A link that reconnects, and the downloads it kept.

use ui::lang::Label;
use ui::model::{BottomScreen, Hint, JobDetail, JobLine, JobRow, Key, Kind, Line, Prompt, RowSize, Tone, TopScreen};

use super::activity::{card, choosing, finished, jobs, options_saying, panel, sections, window};
use super::lists::{job_row, marked, named};
use super::{GB, MB, fill, text};

const GAME: &str = "Harbor Lights.cia";
const TOOL: &str = "Lantern Bay.cia";

/// A link's install that lost its site and asks again.
fn reconnecting() -> JobRow {
    let row = job_row(Kind::Download, GAME, 0.37, 1.6 * GB, &text(Label::JobReconnecting));
    JobRow { size: RowSize::Progress, ..marked(row, "", Tone::Warn) }
}

/// A kept download, with or without its full link.
fn unfinished(name: &str, part: f64, total: f64, is_linked: bool) -> JobRow {
    let note = text(if is_linked { Label::JobUnfinished } else { Label::JobSendAgain });
    let row = job_row(Kind::Download, name, part, total, &note);
    JobRow { size: RowSize::Progress, ..marked(row, "", Tone::Warn) }
}

/// Two kept downloads above the work that ended.
fn done() -> Vec<JobRow> {
    let ok = text(Label::JobOk);
    let installed = job_row(Kind::Install, &named(Label::JobInstalled, "Checkpoint"), 1.0, 2.1 * MB, &ok);
    vec![
        unfinished(GAME, 0.62, 1.6 * GB, true),
        unfinished(TOOL, 0.15, 210.0 * MB, false),
        marked(installed, "3.8.0", Tone::Good),
    ]
}

/// Cancel, Cancel all, Undo, Delete forever, Install, Resume.
const KEPT_OPTIONS: [bool; 6] = [false, false, false, true, false, true];
const RESEND_OPTIONS: [bool; 6] = [false, false, false, true, false, false];
/// Its link waits behind another install.
const WAITING_OPTIONS: [bool; 6] = [false, true, false, false, false, false];

/// Why each greyed cell of a kept download cannot act.
fn held_back(forget: Option<Label>, resume: Option<Label>) -> [Option<Label>; 6] {
    [None, None, None, forget, None, resume]
}

/// Question built like the app: B keeps, Y confirms.
fn asking(title: Label, name: &str, line: (String, Tone), yes: Label) -> Prompt {
    let buttons = (text(Label::ButtonKeep), text(yes));
    Prompt::question(text(title), name.into(), vec![Line::new(line.0, line.1)], buttons, true)
}

/// The reconnecting job's card: no speed while it asks again.
fn waiting() -> JobDetail {
    let row = reconnecting();
    JobDetail { rate: 0, left: None, ..card(&row, &row.note, "", true) }
}

fn kept_card(row: &JobRow) -> JobDetail {
    JobDetail { elapsed: 0, ..card(row, &row.note, "", false) }
}

/// The same link sent again, behind another install.
fn waiting_again() -> Vec<JobLine> {
    let other = job_row(Kind::Install, "Moss Garden.cia", 0.58, 96.0 * MB, "58% · 0:09");
    let again = job_row(Kind::Queued, GAME, 0.0, 0.0, &text(Label::JobWaiting));
    sections(vec![other], vec![again], done())
}

/// Top screens of a link's kept download, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let kept = |cursor| jobs(window(finished(done()), 0, cursor), "");
    let asking_top =
        |screen: TopScreen| TopScreen { hints: vec![Hint::new(vec![Key::B], text(Label::ButtonKeep))], ..screen };
    let reconnecting_top = jobs(window(sections(vec![reconnecting()], vec![], done()), 0, 1), "");
    vec![
        ("activity-reconnecting", reconnecting_top.clone()),
        ("activity-unfinished", kept(1)),
        ("activity-unfinished-resend", kept(2)),
        ("activity-options-unfinished", choosing(kept(1))),
        ("activity-options-resend", choosing(kept(2))),
        ("activity-options-waiting", choosing(jobs(window(waiting_again(), 0, 5), ""))),
        ("activity-ask-delete-download", asking_top(kept(1))),
        ("activity-ask-cancel-download", asking_top(reconnecting_top)),
    ]
}

/// Touch screens of a link's kept download, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let rows = done();
    let frees = (fill(Label::PromptFrees, &["1,016.1 MB"]), Tone::Muted);
    let delete = asking(Label::PromptDeleteDownload, GAME, frees, Label::ButtonDelete);
    let asked = BottomScreen { prompt: Some(delete.into()), ..panel(kept_card(&rows[0]), "1 of 3") };
    let lost = (text(Label::PromptDownloadDeleted), Tone::Bad);
    let cancel = asking(Label::PromptCancelInstall, GAME, lost, Label::ButtonCancelIt);
    let cancelling = BottomScreen { prompt: Some(cancel.into()), ..panel(waiting(), "1 of 1") };
    let busy = Some(Label::JobBusy);
    vec![
        ("activity-reconnecting", panel(waiting(), "1 of 1")),
        ("activity-unfinished", panel(kept_card(&rows[0]), "1 of 3")),
        ("activity-unfinished-resend", panel(kept_card(&rows[1]), "2 of 3")),
        ("activity-options-unfinished", options_saying(GAME, KEPT_OPTIONS, false, [None; 6])),
        (
            "activity-options-resend",
            options_saying(TOOL, RESEND_OPTIONS, false, held_back(None, Some(Label::JobSendAgain))),
        ),
        ("activity-options-waiting", options_saying(GAME, WAITING_OPTIONS, false, held_back(busy, busy))),
        ("activity-ask-delete-download", asked),
        ("activity-ask-cancel-download", cancelling),
    ]
}
