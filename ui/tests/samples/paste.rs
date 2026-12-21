//! The question a paste asks when names are taken.

use ui::lang::Label;
use ui::model::{BottomScreen, Choice, Command, Key, Line, Prompt, Tone};

use super::browse_bottom::{asking, package_panel, prompt};
use super::texts::{language, text};

const SAVE: &str = "Star Racer.sav";
const BESIDE: &str = "Star Racer (2).sav";

/// The tick: on, open to change, and its new name.
fn keep_both(is_on: bool, is_enabled: bool, value: &str) -> Choice {
    Choice {
        label: text(Label::PromptKeepBoth),
        value: value.to_string(),
        tone: Tone::Plain,
        is_on,
        is_enabled,
        key: None,
    }
}

/// B cancels, X skips when given, Y as given.
fn clash(title: &str, name: &str, line: Option<Line>, tick: Choice, keys: (bool, Option<Label>)) -> Prompt {
    let (skips, confirm) = keys;
    Prompt {
        lines: line.into_iter().collect(),
        choices: vec![tick],
        alternative: skips.then(|| Command::new(Key::X, text(Label::ButtonSkipExisting))),
        confirm: confirm.map(|label| Command::new(Key::Y, text(label))),
        cancel: Command::new(Key::B, text(Label::ButtonCancel)),
        ..prompt(title, name, &[], Vec::new(), None)
    }
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let one = text(Label::PromptNameTaken);
    let many = language().locale().counted(Label::PromptNamesTaken, 3);
    let names = ui::screens::listed(&[SAVE, "Moon Garden.sav", "Harbor Lights.sav"], language().locale());
    let lost = Line::new(language().locale().counted(Label::PromptReplaceLost, 3), Tone::Warn);
    let across = Line::new(text(Label::PromptReplaceAcross), Tone::Muted);
    let replace = (true, Some(Label::ButtonReplace));
    let mut lost_many = clash(&many, &names, Some(lost), keep_both(false, true, ""), replace);
    lost_many.is_dangerous = true;
    let copy_here = Prompt {
        lines: vec![Line::new(super::texts::fill(Label::PromptCopyNamed, &[BESIDE]), Tone::Muted)],
        confirm: Some(Command::new(Key::Y, text(Label::ButtonPaste))),
        cancel: Command::new(Key::B, text(Label::ButtonCancel)),
        ..prompt(&text(Label::PromptCopyHere), SAVE, &[], Vec::new(), None)
    };
    let prompts = [
        ("browse-ask-paste-taken", clash(&one, SAVE, None, keep_both(false, true, BESIDE), replace)),
        ("browse-ask-paste-taken-many", lost_many),
        (
            "browse-ask-paste-keep-both",
            clash(&one, SAVE, None, keep_both(true, true, BESIDE), (true, Some(Label::ButtonPaste))),
        ),
        ("browse-ask-paste-same-folder", copy_here),
        ("browse-ask-paste-across", clash(&one, SAVE, Some(across), keep_both(false, true, BESIDE), (true, None))),
    ];
    prompts.into_iter().map(|(name, asked)| (name, asking(package_panel(), asked))).collect()
}
