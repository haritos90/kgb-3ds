//! A program's Delete with the other files its app lists.

use std::iter::once;

use ui::lang::Label;
use ui::model::{BottomScreen, Command, Fact, Focus, Hint, Key, Line, Prompt, Tone, TopScreen};
use ui::screens;

use super::title_more::{asking, question};
use super::titles::bytes;
use super::{MB, art, fill, language, text};

const NAME: &str = "Orbit Notes";
const PROGRAM: &str = "/3ds/Orbit Notes/Orbit Notes.3dsx";
const OTHERS: [&str; 3] = ["/3ds/orbit-notes-classic.3dsx", "/orbit-notes.nds", "/orbit-notes-dsi.nds"];
/// A path wider than the card shows its end.
const DEEP: &str = "/3ds/Orbit Notes and Every Sketch/data/interface/orbit-notes-companion.3dsx";

fn listed<T: Clone>(all: &[(&'static str, T)], name: &str) -> T {
    all.iter().find(|(this, _)| *this == name).unwrap().1.clone()
}

fn under() -> BottomScreen {
    listed(&super::title_describe::bottoms(), "titles-panel-described-file")
}

/// Under the question the list names B alone.
fn list() -> TopScreen {
    let list = listed(&super::title_describe::tops(), "titles-list-described-file");
    super::lists::focused(
        TopScreen { hints: vec![Hint::new(vec![Key::B], text(Label::ButtonKeep))], ..list },
        Focus::Item,
    )
}

fn counted(label: Label, count: usize) -> String {
    language().locale().counted(label, count)
}

fn lost(files: usize) -> Line {
    Line::alone(counted(Label::PromptModsForever, files), Tone::Bad)
}

/// The question about `files`, `left` staying, after `warnings`.
fn delete(warnings: Vec<Line>, files: &[&str], left: &[&str], size: f64) -> BottomScreen {
    let button = if warnings.is_empty() { Label::ButtonDelete } else { Label::ActionForget };
    let prompt = Prompt {
        title: counted(Label::PromptDeleteMany, files.len()),
        name: fill(Label::FilesSummary, &[NAME, &bytes(size)]),
        lines: screens::leaving(warnings, files, left, language().locale()),
        icon: Some(art(48, 3)),
        confirm: Some(Command::new(Key::Y, text(button))),
        is_dangerous: true,
        ..question(Label::PromptDeleteTitle, NAME, Label::ButtonKeep)
    };
    asking(under(), prompt)
}

/// Nothing else goes, but a listed file stays.
fn alone() -> BottomScreen {
    let undone = Line::new(counted(Label::PromptModsUndo, 1), Tone::Muted);
    let size = Fact { label: text(Label::FactSize), value: bytes(3.0 * MB), tone: Tone::Plain, mark: None };
    let prompt = Prompt {
        facts: vec![size],
        lines: once(undone).chain(screens::staying(&["/boot.3dsx"], language().locale())).collect(),
        icon: Some(art(48, 3)),
        confirm: Some(Command::new(Key::Y, text(Label::ButtonDelete))),
        is_dangerous: true,
        ..question(Label::PromptDeleteTitle, NAME, Label::ButtonKeep)
    };
    asking(under(), prompt)
}

/// All lines at once: two warnings, many files, some staying.
fn fullest() -> BottomScreen {
    let icons = Line::new(counted(Label::PromptIconsBreak, 12), Tone::Warn);
    let kept = ["/boot.3dsx", "/luma/payloads/orbit-notes.firm", "/shared-notes.nds"];
    delete(vec![lost(999), icons], &[PROGRAM].repeat(999), &kept, 1023.9 * MB)
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![("titles-list-delete-listed", list())]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let all = [&[PROGRAM], &OTHERS[..]].concat();
    vec![
        ("titles-panel-delete-listed", delete(vec![], &all, &[], 7.4 * MB)),
        ("titles-panel-delete-listed-stays", delete(vec![], &all[..3], &["/boot.3dsx"], 5.1 * MB)),
        ("titles-panel-delete-listed-lost", delete(vec![lost(all.len())], &all, &[], 212.0 * MB)),
        ("titles-panel-delete-listed-alone", alone()),
        ("titles-panel-delete-listed-long", delete(vec![], &[DEEP, OTHERS[1]], &[], 3.4 * MB)),
        ("titles-panel-delete-listed-fullest", fullest()),
    ]
}
