//! DS games started through TWiLight Menu++.

use ui::lang::Label;
use ui::model::{BottomScreen, Command, Hint, Key, Line, Prompt, Tone, TopScreen};

use super::browse_bottom::{grid, one_item};
use super::roms::{KART, ds_asked, kart_panel};
use super::title_more::{asking, cancelled, question};
use super::{art, capital, fill, text};

/// The game's file once renamed, then once moved.
const RENAMED: &str = "Dash Karts DS.nds";
const MOVED: &str = "/roms/nds/Dash Karts DS.nds";
/// What may go with the game.
const SAVE: Label = Label::RenamePartSave;
const SETTINGS: Label = Label::RenamePartSettings;
const BOX_ART: Label = Label::RenamePartBoxArt;
const ICON: Label = Label::RenamePartIcon;

/// Asked before TWiLight Menu++ is told the game, `jobs` running.
fn launch(jobs: usize, is_unsaved: bool) -> BottomScreen {
    let lines = [Label::PromptLaunchDs, Label::PromptLaunchDsAutorun].map(|label| Line::new(text(label), Tone::Muted));
    let mut running = cancelled(jobs);
    if is_unsaved {
        // It takes the row of "Warning".
        let warning = running.len().min(1);
        running.splice(..warning, [Line::alone(text(Label::PromptPlaylistsUnsaved), Tone::Warn)]);
    }
    let prompt = Prompt {
        lines: lines.into_iter().chain(running).collect(),
        icon: Some(art(48, 2)),
        confirm: Some(Command::new(Key::Y, text(Label::ButtonLaunch))),
        is_dangerous: jobs > 0,
        ..question(Label::PromptLaunchTitle, KART, Label::ButtonKeep)
    };
    asking(kart_panel(), prompt)
}

/// Asked before an unreadable game is renamed or moved.
fn rename(is_moved: bool, with: &[Label]) -> BottomScreen {
    let why = if is_moved { Label::PromptRenameFolderLetters } else { Label::PromptRenameLetters };
    let goes = if is_moved {
        fill(Label::PromptRenameMovesTo, &[MOVED])
    } else {
        fill(Label::PromptRenameNewName, &[RENAMED])
    };
    let mut lines = vec![Line::new(text(why), Tone::Muted), Line::new(goes, Tone::Plain)];
    if !with.is_empty() {
        let kinds: Vec<String> = with.iter().map(|label| text(*label)).collect();
        let label = if is_moved { Label::PromptRenameMovedWith } else { Label::PromptRenameRenamedWith };
        lines.push(Line::new(fill(label, &[&kinds.join(", ")]), Tone::Muted));
    }
    let (title, button) = if is_moved {
        (Label::PromptRenameMoveTitle, Label::ButtonMove)
    } else {
        (Label::PromptRenameTitle, Label::ButtonRename)
    };
    let prompt = Prompt {
        lines,
        icon: Some(art(48, 2)),
        confirm: Some(Command::new(Key::Y, text(button))),
        ..question(title, KART, Label::ButtonKeep)
    };
    asking(kart_panel(), prompt)
}

/// Why the game cannot start: its cause, then the fix.
fn refused(cause: Label, fix: Label) -> BottomScreen {
    let lines = vec![Line::new(capital(cause), Tone::Plain), Line::new(capital(fix), Tone::Muted)];
    asking(kart_panel(), Prompt { lines, ..question(Label::PromptCannotLaunch, KART, Label::ButtonBack) })
}

/// A `.nds` on the SD card's Options: Open launches it.
fn files_item() -> BottomScreen {
    let mut list = one_item(true, ("Copy to", "/roms/nds", true));
    list[1].label = text(Label::ActionLaunch);
    grid("Options", "Dash Karts DS.nds", 2, list, 1)
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let key = |key, label| Hint::new(vec![key], text(label));
    vec![
        ("titles-list-ds-launch", ds_asked(vec![key(Key::B, Label::ButtonKeep)])),
        ("titles-list-ds-refused", ds_asked(vec![key(Key::B, Label::ButtonBack)])),
        ("titles-list-ds-rename", ds_asked(vec![key(Key::B, Label::ButtonKeep)])),
        ("titles-list-ds-move", ds_asked(vec![key(Key::B, Label::ButtonKeep)])),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("titles-panel-ds-launch", launch(0, false)),
        ("titles-panel-ds-launch-busy", launch(2, false)),
        ("titles-panel-ds-launch-unsaved", launch(0, true)),
        ("titles-panel-ds-launch-busy-unsaved", launch(2, true)),
        ("titles-panel-ds-no-twilight", refused(Label::ErrorTwilightMissing, Label::FixInstallTwilight)),
        ("titles-panel-ds-no-files", refused(Label::ErrorTwilightFilesMissing, Label::FixReinstallTwilight)),
        ("titles-panel-ds-no-bootstrap", refused(Label::ErrorBootstrapMissing, Label::FixReinstallTwilight)),
        ("titles-panel-ds-rename", rename(false, &[SAVE])),
        ("titles-panel-ds-rename-all", rename(false, &[SAVE, SETTINGS, BOX_ART, ICON])),
        ("titles-panel-ds-rename-alone", rename(false, &[])),
        ("titles-panel-ds-move", rename(true, &[SAVE])),
        ("titles-panel-ds-move-all", rename(true, &[SAVE, SETTINGS, BOX_ART, ICON])),
        ("titles-panel-ds-path-unwritable", refused(Label::ErrorGamePathUnwritable, Label::FixRenameFolders)),
        ("browse-grid-ds-game", files_item()),
    ]
}
