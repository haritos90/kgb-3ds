//! Questions and sheets on files whose names outgrow their line.

use ui::lang::Label;
use ui::model::{Bottom, BottomScreen, Choice, Command, Key, KeySequence, Line, Prompt, Tone, Top, TopScreen};
use ui::screens::{self, NameRoom};

use super::browse_bottom::{archive_panel, asking, files, grid, one_item, package_panel};
use super::title_more::question;
use super::{MB, art, convert, fill, home, job_options, language, notice, roms, text, title_menus, titles};

const FILE: &str = "Harbor Lights - The Keeper of the Northern Road (Europe) (Rev 12).cia";
const BESIDE: &str = "Harbor Lights - The Keeper of the Northern Road (Europe) (Rev 12) (2).cia";
const SKIPPED: &str = "Harbor Lights - The Keeper of the Northern Road (Europe) (Manual).pdf";
const ARCHIVE: &str = "Harbor Lights - Maps, Music and Every Sketch (Second Print).7z";
const FOLDER: &str = "Harbor Lights - Maps, Music and Every Sketch (Second Print)";
const NOTE: &str = "Harbor Lights - Notes on the Northern Road and Its Keepers (Draft 7).txt";
const GAME: &str = "Harbor Lights - The Keeper of the Northern Road (Europe) (Rev 12).nds";
const SAVE: &str = "Harbor Lights - The Keeper of the Northern Road (Europe) (Rev 12).sav";
const IMAGE: &str = "Harbor Lights - The Keeper of the Northern Road (Europe) (Rev 12).3ds";
const TOOL: &str = "harbor-lights-companion-for-maps-music-and-sketches-v2.10.3.3dsx";

pub(super) fn heading(name: &str) -> String {
    screens::file_name(name, NameRoom::Heading)
}

/// `label` around `names`, within a question's heading.
fn naming(label: Label, names: &[&str]) -> String {
    screens::naming_files(label, names, NameRoom::Heading, language())
}

/// A file's old name, then `label` with its new one.
fn renaming(names: [&str; 2], room: NameRoom, label: Label) -> [String; 2] {
    screens::renaming(names, room, |name| fill(label, &[name]))
}

fn line(label: Label, tone: Tone) -> Line {
    Line::new(text(label), tone)
}

fn frees(bytes: f64) -> Line {
    Line::new(fill(Label::PromptFrees, &[&titles::bytes(bytes)]), Tone::Muted)
}

/// The question on `name`; Y answers with `confirm`.
fn ask(title: Label, name: &str, lines: Vec<Line>, (confirm, cancel): (Label, Label)) -> Prompt {
    Prompt { lines, confirm: Some(Command::new(Key::Y, text(confirm))), ..question(title, name, cancel) }
}

/// The same, for a change that cannot be taken back.
fn danger(title: Label, name: &str, lines: Vec<Line>, buttons: (Label, Label)) -> Prompt {
    Prompt { is_dangerous: true, ..ask(title, name, lines, buttons) }
}

fn tick(label: Label, value: &str, is_on: bool) -> Choice {
    Choice { label: text(label), value: value.into(), tone: Tone::Plain, is_on, is_enabled: true, key: None }
}

/// Files' own questions, over its panel.
fn over_files() -> Vec<(&'static str, Prompt)> {
    let (keep, cancel, back) = (Label::ButtonKeep, Label::ButtonCancel, Label::NandGoBack);
    let undone = |label, tone| Line::new(language().locale().counted(label, 1), tone);
    let install = Prompt {
        choices: vec![tick(Label::PromptDeleteAfterInstall, "", false)],
        alternative: Some(Command::new(Key::Select, text(Label::ButtonSelect))),
        ..ask(
            Label::PromptInstallOne,
            &heading(FILE),
            vec![Line::new(naming(Label::PromptSkippedOne, &[SKIPPED]), Tone::Muted)],
            (Label::ButtonInstall, cancel),
        )
    };
    let both = text(Label::PromptKeepBoth);
    let [kept, beside] = screens::told_apart([FILE, BESIDE], [NameRoom::Heading, NameRoom::Tick(&both)]);
    let clash = Prompt {
        choices: vec![tick(Label::PromptKeepBoth, &beside, false)],
        alternative: Some(Command::new(Key::X, text(Label::ButtonSkipExisting))),
        ..ask(Label::PromptNameTaken, &kept, Vec::new(), (Label::ButtonReplace, cancel))
    };
    let [copied, copy] = renaming([FILE, BESIDE], NameRoom::Heading, Label::PromptCopyNamed);
    let unreadable = question(Label::PromptCannotRead, &heading(NOTE), Label::ButtonBack);
    let save = Prompt {
        alternative: Some(Command::new(Key::Start, text(Label::ButtonDiscard))),
        ..ask(
            Label::PromptSaveChanges,
            &heading(NOTE),
            vec![line(Label::PromptOldInUndo, Tone::Muted)],
            (Label::ButtonSave, Label::ButtonKeepEditing),
        )
    };
    let since = Line::new(fill(Label::PromptChangedSince, &["14:02"]), Tone::Plain);
    let replaced = vec![since, line(Label::PromptOtherInUndo, Tone::Muted)];
    let nand = vec![line(Label::NandWarning, Tone::Bad), line(Label::PromptNandNoUndo, Tone::Warn)];
    let go_on = (Label::NandContinue, back);
    vec![
        (
            "browse-ask-name-delete",
            danger(
                Label::PromptDeleteTitle,
                &heading(FILE),
                vec![undone(Label::PromptModsUndo, Tone::Muted)],
                (Label::ButtonDelete, keep),
            ),
        ),
        (
            "browse-ask-name-forget",
            danger(
                Label::PromptDeleteTitle,
                &heading(FILE),
                vec![frees(96.0 * MB), undone(Label::PromptModsForever, Tone::Warn)],
                (Label::ButtonDelete, keep),
            ),
        ),
        ("browse-ask-name-install", install),
        ("browse-ask-name-taken", clash),
        (
            "browse-ask-name-same-folder",
            ask(Label::PromptCopyHere, &copied, vec![Line::new(copy, Tone::Muted)], (Label::ButtonPaste, cancel)),
        ),
        ("browse-ask-name-unreadable", unreadable),
        ("browse-ask-name-save", save),
        (
            "browse-ask-name-replace",
            ask(
                Label::PromptReplaceChanged,
                &heading(NOTE),
                replaced,
                (Label::ButtonReplace, Label::ButtonKeepEditing),
            ),
        ),
        ("browse-ask-name-nand", danger(Label::NandEditTitle, &heading(NOTE), nand, go_on)),
        (
            "browse-ask-name-title-data",
            danger(
                Label::TitleDataTitle,
                &naming(Label::NandInstall, &[FILE]),
                vec![line(Label::TitleDataWarning, Tone::Warn)],
                go_on,
            ),
        ),
    ]
}

/// Questions on a rename, in one part or two.
fn renames() -> Vec<(&'static str, Prompt)> {
    let longest = GAME.replace("(Europe) ", &"(Every Map and Sketch of the Coast) ".repeat(5));
    let changing = |title: Label, why: Line, [from, to]: [&str; 2]| {
        let sentence = fill(Label::NandRename, &[from, to]);
        if screens::holds(&sentence, NameRoom::Heading) {
            return danger(title, &sentence, vec![why], (Label::NandContinue, Label::NandGoBack));
        }
        let [old, new] = renaming([from, to], NameRoom::Heading, Label::PromptRenameNewName);
        danger(title, &old, vec![Line::alone(new, Tone::Plain), why], (Label::NandContinue, Label::NandGoBack))
    };
    let renamed = |from: &str, old: &str, new: &str| {
        let icons = Line::new(roms::icons_break(1), Tone::Warn);
        changing(Label::PromptIconsTitle, icons, [from, &from.replace(old, new)])
    };
    let title_data = line(Label::TitleDataWarning, Tone::Warn);
    vec![
        (
            "browse-ask-name-title-data-rename",
            changing(Label::TitleDataTitle, title_data, [SAVE, &SAVE.replace("Keeper", "Warden")]),
        ),
        ("browse-ask-name-rename-fits", renamed("Harbor.nds", "Harbor", "Harbor Lights")),
        ("browse-ask-name-rename-over", renamed("Harbor.nds", "Harbor", "Harbor Lights 2")),
        ("browse-ask-name-rename", renamed(GAME, "12)", "13)")),
        ("browse-ask-name-rename-ending", renamed(GAME, ".nds", ".dsi")),
        ("browse-ask-name-rename-amid", renamed(GAME, "Keeper", "Keepers and Every Wanderer")),
        ("browse-ask-name-rename-longest", renamed(&longest, "Northern", "Southern")),
    ]
}

/// A long delete, which runs on in the Home tab.
fn long_delete() -> Prompt {
    let asked =
        ask(Label::PromptLongTitle, &heading(FILE), vec![frees(1300.0 * MB)], (Label::ButtonYes, Label::ButtonCancel));
    Prompt {
        subtitle: text(Label::PromptLongSubtitle),
        alternative: Some(Command::new(Key::X, text(Label::ButtonWait))),
        ..asked
    }
}

fn extract() -> Prompt {
    let ticks = vec![tick(Label::PromptIntoFolder, FOLDER, true), tick(Label::PromptDeleteArchive, "", false)];
    let buttons = (Label::ButtonExtract, Label::ButtonCancel);
    Prompt {
        choices: ticks,
        alternative: Some(Command::new(Key::Select, text(Label::ButtonSelect))),
        ..ask(Label::PromptExtractTitle, &heading(ARCHIVE), Vec::new(), buttons)
    }
}

/// The keys before a file in NAND changes.
fn keys(label: Label, names: &[&str]) -> BottomScreen {
    let change = screens::naming_files(label, names, NameRoom::Keys, language());
    let keys = vec![Key::Up, Key::A, Key::Right, Key::X, Key::Down, Key::Y];
    let reason = text(Label::ProtectionConsoleUnique);
    files(Bottom::Unlock(KeySequence { change, reason, tone: Tone::Bad, keys, done: 2, is_wrong: false }))
}

/// Home's questions: a job, a kept download, a link.
fn over_home() -> Vec<(&'static str, BottomScreen)> {
    let over = |prompt: Prompt| BottomScreen { prompt: Some(prompt.into()), ..home::bottom() };
    let stop = |title| danger(title, &heading(FILE), Vec::new(), (Label::ButtonCancelIt, Label::ButtonKeep));
    let kept = danger(
        Label::PromptDeleteDownload,
        &heading(FILE),
        vec![frees(96.0 * MB)],
        (Label::ButtonDelete, Label::ButtonKeep),
    );
    let link = vec![Line::link("files.example.com", ""), Line::new(heading(FILE), Tone::Plain)];
    let link = ask(Label::PromptInstallOne, "", link, (Label::ButtonInstall, Label::ButtonCancel));
    vec![
        ("home-ask-name-cancel", over(stop(Label::PromptCancelInstall))),
        ("home-ask-name-download", over(kept)),
        ("home-ask-name-link", over(link)),
    ]
}

/// Titles' questions, a file standing for its missing title.
fn over_titles() -> Vec<(&'static str, BottomScreen)> {
    let kart = |prompt: Prompt| BottomScreen { prompt: Some(prompt.into()), ..roms::kart_panel() };
    let beside = screens::file_name(GAME, NameRoom::BesideIcon);
    let starts = [Label::PromptLaunchDs, Label::PromptLaunchDsAutorun].map(|label| line(label, Tone::Muted));
    let launch = Prompt {
        icon: Some(art(48, 2)),
        ..ask(Label::PromptLaunchTitle, &beside, starts.into(), (Label::ButtonLaunch, Label::ButtonKeep))
    };
    let unreadable = GAME.replace("Northern", "Northe\u{0159}n");
    let [old, new] = renaming([&unreadable, GAME], NameRoom::BesideIcon, Label::PromptRenameNewName);
    let rename = Prompt {
        icon: Some(art(48, 2)),
        ..ask(
            Label::PromptRenameTitle,
            &old,
            vec![line(Label::PromptRenameLetters, Tone::Muted), Line::new(new, Tone::Plain)],
            (Label::ButtonRename, Label::ButtonKeep),
        )
    };
    let moves = |name: &str| fill(Label::PromptRenameMovesTo, &[&format!("/roms/nds/{name}")]);
    let [old, new] = screens::renaming([&unreadable, GAME], NameRoom::BesideIcon, moves);
    let moved = Prompt {
        icon: Some(art(48, 2)),
        ..ask(
            Label::PromptRenameMoveTitle,
            &old,
            vec![line(Label::PromptRenameFolderLetters, Tone::Muted), Line::new(new, Tone::Plain)],
            (Label::ButtonMove, Label::ButtonKeep),
        )
    };
    let paths = [format!("/3ds/{TOOL}"), "/3ds/harbor-lights-maps.bin".into()];
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let size = titles::bytes(3.4 * MB);
    let name = screens::naming_files(Label::FilesSummary, &[TOOL, &size], NameRoom::Heading, language());
    let delete = Prompt {
        title: language().locale().counted(Label::PromptDeleteMany, 2),
        ..danger(
            Label::PromptDeleteTitle,
            &name,
            screens::leaving(Vec::new(), &paths, &[], language().locale()),
            (Label::ButtonDelete, Label::ButtonKeep),
        )
    };
    let refused = question(Label::PromptCannotLaunch, &heading(GAME), Label::ButtonBack);
    let causes = [Label::PromptRenameLetters].map(|label| line(label, Tone::Plain));
    vec![
        ("titles-panel-ask-name-launch", kart(launch)),
        ("titles-panel-ask-name-rename", kart(rename)),
        ("titles-panel-ask-name-move", kart(moved)),
        ("titles-panel-ask-name-delete", kart(delete)),
        ("titles-panel-ask-name-refused", kart(Prompt { lines: causes.into(), ..refused })),
    ]
}

/// Sheets headed by a file's name, over nothing.
fn sheets() -> Vec<(&'static str, BottomScreen)> {
    let note = |name| screens::file_name(name, NameRoom::Note);
    let cia = screens::file_name(&IMAGE.replace(".3ds", ".cia"), NameRoom::Row);
    let mut convert = convert::page("/roms/3ds", &cia, "1.0 GB", 0);
    if let Bottom::Grid(page) = &mut convert.body {
        page.note = note(IMAGE);
    }
    let on = |label| title_menus::row(label, "", Tone::Plain, true, true);
    let rows = [Label::TitleLaunch, Label::TitleShowInFiles, Label::TitleProperties, Label::TitleDelete].map(on);
    let title = screens::file_name(TOOL, NameRoom::Title(&text(Label::HeadOptions)));
    vec![
        ("browse-grid-name", grid("Options", &note(FILE), 2, one_item(true, ("Install", "", true)), 0)),
        ("convert-page-name", convert),
        ("home-options-name", job_options::options(&note(FILE), [true, true, false, false, false, false])),
        ("titles-actions-name", title_menus::menu_screen(&title, rows.into())),
    ]
}

/// A delete followed on the top screen.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let mut deleting = notice::deleting_top();
    if let Top::Notice(card) = &mut deleting.body {
        card.title = screens::file_name(FILE, NameRoom::Notice);
    }
    vec![("browse-deleting-name", deleting)]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let mut all: Vec<_> = over_files()
        .into_iter()
        .chain(renames())
        .map(|(name, prompt)| (name, asking(package_panel(), prompt)))
        .collect();
    all.push(("browse-ask-name-long", asking(package_panel(), long_delete())));
    all.push(("browse-ask-name-extract", asking(archive_panel(), extract())));
    all.push(("browse-ask-name-keys", keys(Label::NandSaveEdit, &[NOTE])));
    all.push(("browse-ask-name-keys-rename", keys(Label::NandRename, &[NOTE, &NOTE.replace("7)", "8)")])));
    all.push(("browse-ask-name-keys-amid", keys(Label::NandRename, &[NOTE, &NOTE.replace("Road", "Coast")])));
    all.extend(over_home());
    all.extend(over_titles());
    all.extend(sheets());
    all
}
