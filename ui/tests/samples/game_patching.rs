//! Luma3DS's game-patching switch: its row, its fact, its questions.

use ui::lang::Label;
use ui::model::{BottomScreen, Command, Focus, Hint, Key, Line, MenuRow, Opens, Prompt, Switch, Tone, TopScreen};

use super::firms::{firm_list, luma, luma_groups};
use super::lists::focused;
use super::text;
use super::title_menus::{launch_off, menu_at, row};
use super::title_more::{asking, question};
use super::title_pages::{properties_bottom, properties_top};

/// Shown for a value that is not told.
const NONE: &str = "—";

/// What the saved value says, and any restart awaited.
#[derive(Clone, Copy)]
enum Saved {
    On,
    Off,
    OffAfterRestart,
    Unknown,
}

/// The fact's words.
fn fact_text(saved: Saved) -> String {
    match saved {
        Saved::On => text(Label::FactOn),
        Saved::Off => text(Label::FactOff),
        Saved::OffAfterRestart => super::fill(Label::SettingValueAfterRestart, &[&text(Label::FactOff)]),
        Saved::Unknown => NONE.to_string(),
    }
}

/// The Options row: a switch, or a dash.
fn switch_row(saved: Saved) -> MenuRow {
    let plain = row(Label::TitleGamePatching, "", Tone::Plain, false, true);
    match saved {
        Saved::On => MenuRow { opens: Opens::Switch(Switch { is_on: true, default: None }), ..plain },
        Saved::Off => MenuRow { opens: Opens::Switch(Switch { is_on: false, default: None }), ..plain },
        Saved::OffAfterRestart => MenuRow {
            opens: Opens::Switch(Switch { is_on: false, default: None }),
            note: text(Label::SettingAfterRestart),
            tone: Tone::Warn,
            ..plain
        },
        Saved::Unknown => MenuRow { value: NONE.to_string(), tone: Tone::Muted, ..plain },
    }
}

/// Luma3DS's Options, the pad on the switch.
fn options(saved: Saved) -> BottomScreen {
    let rows = vec![
        launch_off(Label::TitleLaunchNoApp),
        switch_row(saved),
        row(Label::TitleProperties, "", Tone::Plain, true, true),
    ];
    menu_at("Luma3DS", rows, 1)
}

/// The list's keys while `prompt` is open.
fn keys_of(prompt: &Prompt) -> Vec<Hint> {
    vec![Hint::new(vec![prompt.cancel.key], prompt.cancel.label.clone())]
}

/// The game-patching question's prompt, over Luma3DS's card.
fn change(is_on: bool) -> Prompt {
    let (title, effect, button) = if is_on {
        (Label::PromptGamePatchingOn, Label::PromptGamePatchingModsOn, Label::ButtonTurnOn)
    } else {
        (Label::PromptGamePatchingOff, Label::PromptGamePatchingModsOff, Label::ButtonTurnOff)
    };
    let lines = vec![
        Line::new(text(effect), Tone::Plain),
        Line::new(text(Label::PromptGamePatchingNextStart), Tone::Muted),
        Line::new(text(Label::PromptGamePatchingRosalinaUndo), Tone::Muted),
    ];
    Prompt { lines, confirm: Some(Command::new(Key::Y, text(button))), ..question(title, "", Label::ButtonKeep) }
}

/// The restart offered after the save; `is_busy` adds a warning.
fn restart(is_on: bool, is_busy: bool) -> Prompt {
    let applied = if is_on { Label::PromptGamePatchingAppliedOn } else { Label::PromptGamePatchingAppliedOff };
    let mut lines = vec![
        Line::new(text(applied), Tone::Plain),
        Line::new(text(Label::PromptGamePatchingBeforeReboot), Tone::Muted),
    ];
    if is_busy {
        lines.push(Line::new(text(Label::PromptInstallRunning), Tone::Warn));
    }
    Prompt {
        lines,
        confirm: Some(Command::new(Key::Y, text(Label::ButtonReboot))),
        is_dangerous: is_busy,
        ..question(Label::PromptReboot, "", Label::ButtonLater)
    }
}

/// The list and card with `prompt` asked.
fn asked(prompt: Prompt, focus: Focus) -> (TopScreen, BottomScreen) {
    let top = focused(TopScreen { hints: keys_of(&prompt), ..firm_list(false, 8) }, focus);
    (top, asking(luma(false), prompt))
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("titles-properties-luma-off", properties_top(&luma_groups(&fact_text(Saved::Off)), 0)),
        ("titles-properties-luma-restart", properties_top(&luma_groups(&fact_text(Saved::OffAfterRestart)), 0)),
        ("titles-properties-luma-unknown", properties_top(&luma_groups(&fact_text(Saved::Unknown)), 0)),
        ("titles-list-luma-patching-off", asked(change(false), Focus::Item).0),
        ("titles-list-luma-patching-on", asked(change(true), Focus::Item).0),
        ("titles-list-luma-patching-restart", asked(restart(false, false), Focus::None).0),
        ("titles-list-luma-patching-restart-busy", asked(restart(false, true), Focus::None).0),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let facts = |saved| properties_bottom("Luma3DS", "", None, &luma_groups(&fact_text(saved)));
    vec![
        ("titles-actions-luma", options(Saved::On)),
        ("titles-actions-luma-restart", options(Saved::OffAfterRestart)),
        ("titles-actions-luma-unknown", options(Saved::Unknown)),
        ("titles-properties-luma-off", facts(Saved::Off)),
        ("titles-properties-luma-restart", facts(Saved::OffAfterRestart)),
        ("titles-properties-luma-unknown", facts(Saved::Unknown)),
        ("titles-panel-luma-patching-off", asked(change(false), Focus::Item).1),
        ("titles-panel-luma-patching-on", asked(change(true), Focus::Item).1),
        ("titles-panel-luma-patching-restart", asked(restart(false, false), Focus::None).1),
        ("titles-panel-luma-patching-restart-busy", asked(restart(false, true), Focus::None).1),
    ]
}
