//! Warnings before NAND access, title data changes, broken icons.

use server::paths;
use server::storage::Change;
use server::titles::forwarder;
use ui::Label;
use ui::model::{Command, Key, Line, Prompt, Tone};
use ui::screens::{self, NameRoom};

use super::files::kinds;
use crate::app::App;
use crate::language;
use crate::platform::Platform;

/// A warning that only `key` lets through.
fn warning(title: Label, name: String, line: Line, (key, confirm): (Key, Label)) -> Prompt {
    Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: language::text(title).to_string(),
        name,
        lines: vec![line],
        cancel: Command::new(Key::B, language::text(Label::NandGoBack).to_string()),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: None,
        confirm: Some(Command::new(key, language::text(confirm).to_string())),
        is_dangerous: true,
        hint: String::new(),
    }
}

/// Before the Debug page turns NAND access on.
pub fn enable() -> Prompt {
    let line = Line::new(language::string(Label::NandWarning), Tone::Bad);
    warning(Label::NandEnableTitle, String::new(), line, (Key::Y, Label::NandEnable))
}

/// Before a file in NAND's memory opens in the editor.
pub fn edit(name: &str) -> Prompt {
    let danger = Line::new(language::string(Label::NandWarning), Tone::Bad);
    let mut prompt = warning(
        Label::NandEditTitle,
        screens::file_name(name, NameRoom::Heading),
        danger,
        (Key::Y, Label::NandContinue),
    );
    prompt.lines.push(Line::new(language::string(Label::PromptNandNoUndo), Tone::Warn));
    prompt
}

/// Before a change inside the SD card's title data.
pub fn title_data(change: &Change) -> Prompt {
    changing(Label::TitleDataTitle, change, Line::new(language::string(Label::TitleDataWarning), Tone::Warn))
}

/// The question whether to go on with `change`, and `why`.
fn changing(title: Label, change: &Change, why: Line) -> Prompt {
    let go_on = (Key::Y, Label::NandContinue);
    let Change::Rename { from, to } = change else {
        return warning(title, asked(change, NameRoom::Heading), why, go_on);
    };
    let sentence = line(change);
    if screens::holds(&sentence, NameRoom::Heading) {
        return warning(title, sentence, why, go_on);
    }
    let say = |name: &str| language::fill(Label::PromptRenameNewName, &[name]);
    let [old, new] = screens::renaming([paths::name(from), paths::name(to)], NameRoom::Heading, say);
    let mut prompt = warning(title, old, Line::alone(new, Tone::Plain), go_on);
    prompt.lines.push(why);
    prompt
}

/// Says that `count` HOME Menu icons will stop working.
fn icons_warning(count: usize) -> Line {
    Line::new(language::counted(Label::PromptIconsBreak, count), Tone::Warn)
}

/// How many icons start a game in `paths`, once read.
pub fn icons_now(app: &App, paths: &[String]) -> Option<usize> {
    icons_known(app.plat.as_ref(), paths)
}

/// Non-blocking icon check against already listed titles.
pub fn icons_known(plat: &dyn Platform, paths: &[String]) -> Option<usize> {
    plat.with_titles_now(|titles| forwarder::icons(titles, paths)).flatten()
}

/// `icons_now` for a worker: it waits for the list.
pub fn icons_read(plat: &dyn Platform, paths: &[String]) -> Option<usize> {
    let mut icons = None;
    plat.with_titles(&mut |titles| icons = forwarder::icons(titles, paths)).ok()?;
    icons
}

/// The warning as a question's line; none without icons.
pub fn icons_line(count: Option<usize>) -> Option<Line> {
    match count {
        None => Some(Line::new(language::string(Label::PromptIconsUnread), Tone::Muted)),
        Some(count) => (count > 0).then(|| icons_warning(count)),
    }
}

/// Before a move or rename that takes `count` forwarders' games.
pub fn icons(change: &Change, count: usize) -> Prompt {
    changing(Label::PromptIconsTitle, change, icons_warning(count))
}

/// What the change will do, such as "Delete movable.sed".
pub fn line(change: &Change) -> String {
    let (label, names) = told(change);
    language::fill(label, &names.iter().map(String::as_str).collect::<Vec<_>>())
}

/// The same within `room`, each file's ending kept.
pub fn asked(change: &Change, room: NameRoom) -> String {
    let (label, names) = told(change);
    screens::naming_files(label, &names.iter().map(String::as_str).collect::<Vec<_>>(), room, language::current())
}

/// The words for `change`, and the names they take.
fn told(change: &Change) -> (Label, Vec<String>) {
    let name = |path: &String| paths::name(path).to_string();
    match change {
        Change::Delete { paths, .. } => (Label::NandDelete, vec![kinds::name_or_count(paths)]),
        Change::Copy { sources, .. } => (Label::NandPaste, vec![kinds::name_or_count(sources)]),
        Change::Move { sources, .. } => (Label::NandMove, vec![kinds::name_or_count(sources)]),
        Change::Rename { from, to } => (Label::NandRename, vec![name(from), name(to)]),
        Change::NewFolder { path } => (Label::NandNewFolder, vec![name(path)]),
        Change::NewFile { path } => (Label::NandNewFile, vec![name(path)]),
        Change::SaveEdit { path, .. } => (Label::NandSaveEdit, vec![name(path)]),
        Change::Extract { archive, .. } => (Label::NandExtract, vec![name(archive)]),
        Change::Install { paths, .. } => (Label::NandInstall, vec![kinds::name_or_count(paths)]),
    }
}
