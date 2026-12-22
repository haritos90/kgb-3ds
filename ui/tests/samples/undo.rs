//! Undo samples: a done change, its options, the storage figure.

use ui::lang::Label;
use ui::model::{
    Acts, Bottom, BottomScreen, Counts, Fact, FileInfo, FileKind, FilePanel, Hint, JobDetail, JobList, JobPanel,
    JobRow, Key, Kind, List, PanelEmpty, Tab, Tone, TopScreen,
};

use super::browse_bottom::prompt;
use super::lists::{activity, job_options, job_row, marked, named, when_done};
use super::{MB, own, text};

/// The delete the samples undo.
const DELETED: &str = "17694r2.zip";

fn deleted() -> String {
    named(Label::JobDelete, DELETED)
}

/// Newest first: the delete, then a copy and a scan.
fn rows() -> Vec<JobRow> {
    let ok = |row: JobRow| marked(row, "", Tone::Good);
    vec![
        ok(job_row(Kind::Files, &deleted(), 1.0, 1.0, "OK")),
        ok(job_row(Kind::Copy, "/3ds/Themes", 1.0, 41.2 * MB, "OK")),
        ok(job_row(Kind::Scan, &text(Label::JobTitles), 1.0, 69.0, "OK")),
    ]
}

/// The Done list with the delete selected; `hints` below.
fn done_list(hints: Vec<Hint>) -> TopScreen {
    let lines = super::activity::finished(rows());
    let rows = List { cursor: Some(1), total: lines.len(), rows: lines, first: 0 };
    let body = JobList { summary: String::new(), when_done: String::new(), empty: text(Label::EmptyNoActivity), rows };
    TopScreen { hints, ..activity(body) }
}

/// The delete's card: how it ended; it can be undone.
fn undoable() -> JobDetail {
    JobDetail {
        kind: Kind::Files,
        name: deleted(),
        version: String::new(),
        peer: own("OK"),
        note: text(Label::JobUndoable),
        done: 1,
        total: 1,
        rate: 0,
        elapsed: 0,
        left: None,
        history: Vec::new(),
        peak: 0,
        counts: Counts::Items,
        tone: Tone::Good,
        found: 0,
        advice: Vec::new(),
    }
}

fn panel() -> BottomScreen {
    let when_done = when_done("Nothing", false, false);
    let body = Bottom::JobPanel(JobPanel {
        item: Some(Box::new(undoable())),
        position: own("1 of 3"),
        actions: job_options(),
        when_done,
        picker: None,
    });
    BottomScreen { tab: Tab::Activity, body, prompt: None, flow: None, held: None }
}

/// X on the delete: Undo and Delete forever; nothing runs.
fn options() -> BottomScreen {
    super::activity::options(&deleted(), [false, false, true, true, false, false], false)
}

/// Delete forever asks the app's own delete question.
fn forget() -> BottomScreen {
    let lines = [("Frees 4.0 MB", Tone::Muted)];
    let mut asked = prompt(&text(Label::PromptDeleteTitle), DELETED, &lines, Vec::new(), Some((Key::Y, "Delete")));
    asked.is_dangerous = true;
    asked.cancel.label = text(Label::ButtonKeep);
    BottomScreen { prompt: Some(asked.into()), ..panel() }
}

/// A smaller space, or none, asks before entries go.
fn shrink(title: Label, name: &str, count: usize) -> BottomScreen {
    let leaving = super::texts::language().locale().counted(Label::PromptUndoLeaving, count);
    let lines = [(leaving.as_str(), Tone::Bad), ("Frees 61.4 MB", Tone::Muted)];
    let mut asked = prompt(&text(title), name, &lines, Vec::new(), Some((Key::Y, "Delete")));
    asked.is_dangerous = true;
    asked.cancel.label = text(Label::ButtonKeep);
    let page = super::settings::page(super::settings::UNDO, super::settings::top_at(super::settings::UNDO, 5));
    BottomScreen { prompt: Some(asked.into()), ..page }
}

/// The SD card's room: free, total and undo.
fn storage() -> BottomScreen {
    let fact =
        |label: Label, value: &str| Fact { label: text(label), value: own(value), tone: Tone::Plain, mark: None };
    let item = FileInfo {
        kind: FileKind::Card,
        name: text(Label::StorageSd),
        position: own("1 of 4"),
        detail: text(Label::StorageSdDetail),
        facts: vec![
            fact(Label::FactFree, "76.4 GB"),
            fact(Label::FactTotal, "119 GB"),
            fact(Label::FactUndo, "45.2 MB"),
        ],
        preview: None,
    };
    let panel = FilePanel {
        is_searched: false,
        item: Some(item),
        can_go_up: false,
        primary: Some(text(Label::ControlOpen)),
        is_primary_on: true,
        status: text(Label::NandEnabled),
        status_tone: Tone::Bad,
        mini_player: None,
        acts: Acts::None,
        clipboard: String::new(),
        empty: PanelEmpty::Folder,
    };
    BottomScreen { tab: Tab::Files, body: Bottom::FilePanel(panel), prompt: None, flow: None, held: None }
}

/// Every top screen of the undo samples, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let options = vec![Hint::new(vec![Key::A], own("Choose")), Hint::new(vec![Key::B], own("Back"))];
    vec![("activity-undo", done_list(Vec::new())), ("activity-undo-options", done_list(options))]
}

/// Every touch screen of the undo samples, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("activity-undo", panel()),
        ("activity-undo-options", options()),
        ("activity-undo-forget", forget()),
        ("settings-undo-smaller", shrink(Label::PromptUndoSmaller, "64 MB", 3)),
        ("settings-undo-off", shrink(Label::PromptUndoOff, "", 12)),
        ("storage-sd-undo", storage()),
    ]
}
