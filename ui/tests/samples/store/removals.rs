//! What removing an app takes and leaves.

use ui::lang::Label;
use ui::model::{BottomScreen, Line, Pair, Prompt, Tone, TopScreen};
use ui::screens::sheet_lines;

use super::super::title_pages::group;
use super::super::{fill, language, text};
use super::sheets::{APP, FILE, PLACE, counted, fact, muted, named, over, page, plain, sheet, warned};

/// The removal's sheet, confirmed by `yes` if at all.
fn removal(lines: Vec<Line>, yes: Option<Label>) -> BottomScreen {
    let no = if yes.is_some() { Label::ButtonKeep } else { Label::ButtonBack };
    let asked = sheet(text(Label::PromptRemoveApp), APP, sheet_lines(lines, language()), (no, yes));
    over(Prompt { is_dangerous: true, ..asked })
}

fn removes() -> BottomScreen {
    let lines = vec![
        plain(named(Label::PlanDeletes, &[FILE, "lantern.cfg", "theme.bin", "splash.bin", "readme.txt"])),
        muted(counted(Label::PromptModsUndo, 5)),
        warned(named(Label::RemovalLeft, &["boot.3dsx"])),
        plain(named(Label::RemovalMoved, &["saves.zip"])),
        muted(counted(Label::RemovalUnlisted, 3)),
    ];
    removal(lines, Some(Label::ButtonRemove))
}

fn removes_for_good() -> BottomScreen {
    let lines = vec![
        plain(named(Label::PlanDeletes, &[FILE, "lantern.cfg"])),
        Line::alone(counted(Label::PromptModsForever, 2), Tone::Bad),
    ];
    removal(lines, Some(Label::ButtonDelete))
}

fn removes_a_title() -> BottomScreen {
    removal(vec![warned(language().counted_with(Label::RemovalTitles, 1, &[]))], None)
}

fn removes_but_changed() -> BottomScreen {
    let lines = vec![
        plain(named(Label::PlanDeletes, &[FILE])),
        muted(counted(Label::PromptModsUndo, 1)),
        plain(named(Label::RemovalChanged, &["lantern.cfg"])),
    ];
    removal(lines, Some(Label::ButtonRemove))
}

fn removes_but_shared() -> BottomScreen {
    let lines = vec![
        plain(named(Label::PlanDeletes, &[FILE])),
        muted(counted(Label::PromptModsUndo, 1)),
        plain(named(Label::RemovalShared, &["glow.3gx"])),
    ];
    removal(lines, Some(Label::ButtonRemove))
}

fn removes_nothing() -> BottomScreen {
    removal(vec![warned(named(Label::RemovalLeft, &["boot.3dsx"]))], None)
}

fn removes_page() -> TopScreen {
    let goes = vec![
        fact(Label::FactDeletes, PLACE),
        Pair::new(String::new(), "/3ds/lantern/lantern.cfg"),
        fact(Label::FactDeletesReplacement, "/3ds/lantern/theme.bin"),
        fact(Label::FactEmptyFolder, "/3ds/lantern"),
    ];
    let moved = fill(Label::JobVersionChange, &["/3ds/lantern/saves.zip", "/backups/saves.zip"]);
    let stays = vec![
        fact(Label::FactStartFile, "/boot.3dsx"),
        fact(Label::FactMoved, &moved),
        fact(Label::FactNotNoted, &counted(Label::CountFiles, 3)),
    ];
    let app = group(Label::GroupHomebrew, vec![fact(Label::GroupApp, APP)]);
    page(&[app, group(Label::GroupGoes, goes), group(Label::GroupStays, stays)], Label::ButtonKeep)
}

/// The app alone, then what `label` heads.
fn removal_page(label: Label, facts: Vec<Pair>, no: Label) -> TopScreen {
    let app = group(Label::GroupHomebrew, vec![fact(Label::GroupApp, APP)]);
    page(&[app, group(label, facts)], no)
}

fn removes_for_good_page() -> TopScreen {
    let files = vec![fact(Label::FactDeletes, PLACE), Pair::new(String::new(), "/3ds/lantern/lantern.cfg")];
    removal_page(Label::GroupGoes, files, Label::ButtonKeep)
}

fn removes_but_changed_page() -> TopScreen {
    let app = group(Label::GroupHomebrew, vec![fact(Label::GroupApp, APP)]);
    let stays = group(Label::GroupStays, vec![fact(Label::FactFile, "/3ds/lantern/lantern.cfg")]);
    page(&[app, group(Label::GroupGoes, vec![fact(Label::FactDeletes, PLACE)]), stays], Label::ButtonKeep)
}

fn removes_but_shared_page() -> TopScreen {
    let app = group(Label::GroupHomebrew, vec![fact(Label::GroupApp, APP)]);
    let stays = group(Label::GroupStays, vec![fact(Label::GroupApp, "Lantern Glow · /luma/plugins/glow.3gx")]);
    page(&[app, group(Label::GroupGoes, vec![fact(Label::FactDeletes, PLACE)]), stays], Label::ButtonKeep)
}

fn removes_nothing_page() -> TopScreen {
    removal_page(Label::GroupStays, vec![fact(Label::FactStartFile, "/boot.3dsx")], Label::ButtonBack)
}

fn removes_a_title_page() -> TopScreen {
    removal_page(Label::GroupStays, vec![fact(Label::FactTitleId, "000400000EF1E500")], Label::ButtonBack)
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("store-remove", removes_page()),
        ("store-remove-no-undo", removes_for_good_page()),
        ("store-remove-changed", removes_but_changed_page()),
        ("store-remove-shared", removes_but_shared_page()),
        ("store-remove-title", removes_a_title_page()),
        ("store-remove-stays", removes_nothing_page()),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("store-remove", removes()),
        ("store-remove-no-undo", removes_for_good()),
        ("store-remove-changed", removes_but_changed()),
        ("store-remove-shared", removes_but_shared()),
        ("store-remove-title", removes_a_title()),
        ("store-remove-stays", removes_nothing()),
    ]
}
