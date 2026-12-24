//! Undo samples: a done change, its options, the storage figure.

use ui::lang::Label;
use ui::model::{
    Acts, Bottom, BottomScreen, Fact, FileInfo, FileKind, FilePanel, Key, Kind, Line, PanelEmpty, Tab, Tone, TopScreen,
};

use super::browse_bottom::prompt;
use super::job_options::{choosing, options};
use super::jobs::{self, Jobs, ended, named, ok};
use super::{MB, home_top, own, text};

/// The delete the samples undo.
const DELETED: &str = "17694r2.zip";

fn deleted() -> String {
    named(Label::JobDelete, DELETED)
}

/// The delete's card: how it ended; it can be undone.
fn undoable() -> BottomScreen {
    let words = [Line::new(text(Label::JobUndoable), Tone::Muted)];
    let note = text(Label::JobOk);
    let job = ended(Kind::Files, &deleted(), 4.0 * MB, (&note, Tone::Muted), &words);
    let others = [ok(Kind::Copy, "/3ds/Themes", 41.2 * MB), ok(Kind::Scan, &text(Label::JobTitles), 69.0)];
    jobs::tab(&Jobs { done: [job].into_iter().chain(others).collect(), ..Jobs::default() }, Some(0))
}

/// Undo and Delete forever; nothing runs.
fn undo_options() -> BottomScreen {
    options(&deleted(), [false, false, true, true, false, false])
}

/// Delete forever asks the app's own delete question.
fn forget() -> BottomScreen {
    let lines = [("Frees 4.0 MB", Tone::Muted)];
    let mut asked = prompt(&text(Label::PromptDeleteTitle), DELETED, &lines, Vec::new(), Some((Key::Y, "Delete")));
    asked.is_dangerous = true;
    asked.cancel.label = text(Label::ButtonKeep);
    BottomScreen { prompt: Some(asked.into()), ..undoable() }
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
    vec![("undo-job", home_top()), ("undo-options", choosing(home_top()))]
}

/// Every touch screen of the undo samples, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("undo-job", undoable()),
        ("undo-options", undo_options()),
        ("undo-forget", forget()),
        ("settings-undo-smaller", shrink(Label::PromptUndoSmaller, "64 MB", 3)),
        ("settings-undo-off", shrink(Label::PromptUndoOff, "", 12)),
        ("storage-sd-undo", storage()),
    ]
}
