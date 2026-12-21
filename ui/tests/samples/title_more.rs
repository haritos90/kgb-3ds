//! A `.3dsx` launched by the homebrew loader; a title exported.

use server::loader::Flaw;
use server::paths;
use server::titles::export;
use ui::lang::Label;
use ui::model::{BottomScreen, Cell, Choice, Command, Fact, Focus, Hint, Key, Kind, Line, Prompt, Tone, TopScreen};

use super::activity::{card, finished, jobs, panel, sections, window};
use super::browse_bottom::{grid, one_item};
use super::lists::{MONSTER, detail, focused, job_row, marked, named, title_panel, titles_bottom};
use super::titles::bytes;
use super::{MB, art, fill, own, text};

/// Quarry Hunters' title ID, naming its export folder.
const GAME: u64 = 0x0004_0000_0012_6300;
/// The bytes an export of every file writes.
const EXPORTED: f64 = 4.2 * MB;

/// `prompt` over the screen `under`.
pub(super) fn asking(under: BottomScreen, prompt: Prompt) -> BottomScreen {
    BottomScreen { prompt: Some(prompt.into()), ..under }
}

/// A homebrew file's card, as Titles shows it.
fn file_card() -> BottomScreen {
    super::titles::bottoms().into_iter().find(|(name, _)| *name == "titles-panel-file").unwrap().1
}

/// A `.3dsx` on the SD card's Options: Open launches it.
fn homebrew_item(install: (&'static str, &'static str, bool)) -> Vec<Cell> {
    let mut list = one_item(true, install);
    list[1].label = text(Label::ActionLaunch);
    list
}

/// A question's frame: no lines, ticks or facts yet.
pub(super) fn question(title: Label, name: &str, cancel: Label) -> Prompt {
    Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: text(title),
        name: own(name),
        lines: Vec::new(),
        cancel: Command::new(Key::B, text(cancel)),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: None,
        confirm: None,
        is_dangerous: false,
        hint: String::new(),
    }
}

/// What a launch tells of the `jobs` running, if any.
pub(super) fn cancelled(jobs: usize) -> Vec<Line> {
    if jobs == 0 {
        return Vec::new();
    }
    let sentence = fill(Label::PromptLaunchCancels, &[&jobs.to_string()]);
    vec![Line::alone(text(Label::PromptLaunchWarning), Tone::Warn), Line::new(sentence, Tone::Muted)]
}

/// Asked before the loader is told the file, `jobs` running.
fn launch(jobs: usize, has_icon: bool) -> BottomScreen {
    let explained = [Label::PromptLaunchHomebrew, Label::PromptLaunchClosesOpens]
        .map(|label| Line::new(text(label), Tone::Muted))
        .into_iter();
    let prompt = Prompt {
        lines: explained.chain(cancelled(jobs)).collect(),
        icon: has_icon.then(|| art(48, 2)),
        confirm: Some(Command::new(Key::Y, text(Label::ButtonLaunch))),
        is_dangerous: jobs > 0,
        ..question(Label::PromptLaunchTitle, "Checkpoint", Label::ButtonKeep)
    };
    asking(file_card(), prompt)
}

/// Asked before a `.3dsx` is deleted.
fn delete_file() -> BottomScreen {
    let size = Fact { label: text(Label::FactSize), value: bytes(2.7 * MB), tone: Tone::Plain, mark: None };
    let prompt = Prompt {
        facts: vec![size],
        icon: Some(art(48, 2)),
        confirm: Some(Command::new(Key::Y, text(Label::ButtonDelete))),
        is_dangerous: true,
        ..question(Label::PromptDeleteTitle, "Checkpoint", Label::ButtonKeep)
    };
    asking(file_card(), prompt)
}

/// The Homebrew list under a question that names `keys`.
fn asked_list(keys: Vec<Hint>) -> TopScreen {
    let list = super::titles::tops().into_iter().find(|(name, _)| *name == "titles-list-homebrew-file").unwrap().1;
    focused(TopScreen { hints: keys, ..list }, Focus::Item)
}

/// A text as a refusal's line starts it.
pub(super) fn capital(label: Label) -> String {
    let words = text(label);
    let mut letters = words.chars();
    letters.next().map_or_default(|first| first.to_uppercase().chain(letters).collect())
}

/// Why the file cannot launch: its cause, then the fix.
fn refused(cause: Label, fix: Label) -> BottomScreen {
    let lines = vec![Line::new(capital(cause), Tone::Plain), Line::new(capital(fix), Tone::Muted)];
    asking(file_card(), Prompt { lines, ..question(Label::PromptCannotLaunch, "Checkpoint", Label::ButtonBack) })
}

/// The samples of a broken file, one per code.
const BROKEN: [&str; 8] = [
    "titles-panel-file-broken-1",
    "titles-panel-file-broken-2",
    "titles-panel-file-broken-3",
    "titles-panel-file-broken-4",
    "titles-panel-file-broken-5",
    "titles-panel-file-broken-6",
    "titles-panel-file-broken-7",
    "titles-panel-file-broken-8",
];

/// A `.3dsx` the loader would stop on, with its flaw.
fn broken(flaw: Flaw) -> BottomScreen {
    let error = fill(Label::PromptBrokenLine, &[flaw.code(), &text(flaw.words())]);
    let lines = vec![Line::new(text(Label::PromptBrokenHomebrew), Tone::Plain), Line::new(error, Tone::Bad)];
    asking(file_card(), Prompt { lines, ..question(Label::PromptCannotLaunch, "Checkpoint", Label::ButtonBack) })
}

/// Asked before an export: the folder, then what goes in.
fn exporting(exefs: bool, cursor: usize) -> BottomScreen {
    let folder = export::folder(GAME);
    let tick = |label: Label, value: &str, is_on: bool| Choice {
        label: text(label),
        value: own(value),
        tone: Tone::Plain,
        is_on,
        is_enabled: true,
        key: None,
    };
    let prompt = Prompt {
        lines: [format!("{}/", paths::parent(&folder)), own(paths::name(&folder))]
            .map(|row| Line::new(row, Tone::Muted))
            .into(),
        choices: vec![
            tick(Label::PromptExportIcon, export::ICON_FILE, true),
            tick(Label::PromptExportExefs, "", exefs),
        ],
        cursor,
        alternative: Some(Command::new(Key::Select, text(Label::ButtonSelect))),
        icon: Some(art(48, 0)),
        confirm: Some(Command::new(Key::Y, text(Label::ButtonExport))),
        ..question(Label::PromptExportTitle, MONSTER, Label::ButtonCancel)
    };
    asking(titles_bottom(title_panel(Some(detail(MONSTER)))), prompt)
}

/// The export's row, `part` of the way.
fn export_row(part: f64, note: &str) -> ui::model::JobRow {
    job_row(Kind::Files, &named(Label::JobExport, MONSTER), part, EXPORTED, note)
}

fn ended_row() -> ui::model::JobRow {
    marked(export_row(1.0, &text(Label::JobOk)), "", Tone::Good)
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let key = |key, label| Hint::new(vec![key], text(label));
    vec![
        ("titles-list-file-launch", asked_list(vec![key(Key::B, Label::ButtonKeep)])),
        ("titles-list-file-delete", asked_list(vec![key(Key::B, Label::ButtonKeep)])),
        ("titles-list-file-refused", asked_list(vec![key(Key::B, Label::ButtonBack)])),
        ("activity-export", jobs(window(sections(vec![export_row(0.6, "60% · 0:02")], vec![], vec![]), 0, 1), "")),
        ("activity-export-done", jobs(window(finished(vec![ended_row()]), 0, 1), "")),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let broken_by_code = BROKEN.into_iter().zip(Flaw::ALL).map(|(name, flaw)| (name, broken(flaw)));
    let others = vec![
        ("browse-grid-homebrew", grid("Options", "ftpd.3dsx", 2, homebrew_item(("Copy to /3ds", "", true)), 6)),
        ("browse-grid-placed", grid("Options", "ftpd.3dsx", 2, homebrew_item(("Copy to /3ds", "", false)), 1)),
        ("titles-panel-file-launch", launch(0, true)),
        ("titles-panel-file-delete", delete_file()),
        ("titles-panel-file-launch-busy", launch(3, true)),
        ("titles-panel-file-launch-busy-no-icon", launch(3, false)),
        ("titles-panel-file-no-loader", refused(Label::ErrorLoaderMissing, Label::FixUpdateLuma)),
        ("titles-panel-file-no-launcher", refused(Label::ErrorLauncherMissing, Label::FixInstallLauncher)),
        ("titles-panel-export", exporting(false, 0)),
        ("titles-panel-export-exefs", exporting(true, 1)),
        ("activity-export", panel(card(&export_row(0.6, ""), "", "", true), "1 of 1")),
        ("activity-export-done", panel(card(&ended_row(), &text(Label::JobOk), "", false), "1 of 1")),
    ];
    others.into_iter().chain(broken_by_code).collect()
}
