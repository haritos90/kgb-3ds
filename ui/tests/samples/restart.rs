//! The restart question, and settings waiting for it.

use ui::lang::Label;
use ui::model::{Bottom, BottomScreen, Command, Hint, Key, Line, Prompt, Tab, Tone, TopScreen};

use super::settings::{self, BONJOUR, PORT, ROWS};
use super::texts::language;
use super::{fill, own, system_bottom, system_top, text};

/// What a restart would change, as the prompt names it.
const NAMES: &str = "Port, Bonjour";

/// Two uploads and an install, as the prompt counts them.
fn running() -> String {
    let language = language();
    let parts =
        [language.locale().counted(Label::RunningUploads, 2), language.locale().counted(Label::RunningInstalls, 1)];
    language.join(Label::ListPair, &parts)
}

/// Y restarts now, or with Activities once they end.
fn prompt(is_busy: bool) -> Prompt {
    let mut lines = vec![Line::new(text(Label::PromptRestartApplies), Tone::Plain)];
    if is_busy {
        lines.push(Line::new(fill(Label::PromptRestartRunning, &[&running()]), Tone::Warn));
    }
    let confirm = if is_busy { Label::ButtonRestartServerAfter } else { Label::ButtonRestartServerNow };
    Prompt {
        title: text(Label::PromptRestartServer),
        title_warning: None,
        subtitle: String::new(),
        name: own(NAMES),
        lines,
        cancel: Command::new(Key::B, text(Label::ButtonCancelChange)),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: is_busy.then(|| Command::new(Key::X, text(Label::ButtonRestartServerNow))),
        icon: None,
        confirm: Some(Command::new(Key::Y, text(confirm))),
        is_dangerous: false,
        hint: if is_busy { text(Label::PromptPlanned) } else { String::new() },
    }
}

/// The System menu after B, the question over it.
fn asked(is_busy: bool) -> (TopScreen, BottomScreen) {
    let prompt = prompt(is_busy);
    let hints = vec![Hint::new(vec![prompt.cancel.key], prompt.cancel.label.clone())];
    (TopScreen { hints, ..system_top() }, BottomScreen { prompt: Some(prompt.into()), ..system_bottom() })
}

/// Settings while Port and Bonjour wait; the pad on `cursor`.
fn waiting(cursor: usize) -> BottomScreen {
    let mut values = ROWS;
    (values[PORT].1, values[BONJOUR].1) = ("8080", "Off");
    let mut menu = settings::rows(cursor, settings::GROUP_AT, &values);
    for row in &mut menu.rows.rows {
        match row.name.as_str() {
            "Port" => row.value = fill(Label::SettingValueAfterRestart, &["8080"]),
            "Bonjour" => row.note = text(Label::SettingAfterRestart),
            _ => continue,
        }
        row.tone = Tone::Warn;
    }
    BottomScreen { tab: Tab::System, body: Bottom::Menu(menu), prompt: None, flow: None, held: None }
}

/// Every top screen of the restart samples, by file name.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("settings-restart-ask", asked(false).0),
        ("settings-restart-busy", asked(true).0),
        ("settings-waiting", settings::switch_card(settings::restart_help("Bonjour", "Off"))),
        ("settings-waiting-port", settings::card(settings::restart_help("Port", "8080"))),
    ]
}

/// Every touch screen of the restart samples, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("settings-restart-ask", asked(false).1),
        ("settings-restart-busy", asked(true).1),
        ("settings-waiting", waiting(BONJOUR)),
        ("settings-waiting-port", waiting(PORT)),
    ]
}
