//! The Access rows' cards and the Sign out all question.

use ui::lang::Label;
use ui::model::{BottomScreen, Command, Hint, Key, Line, Prompt, SettingHelp, Status, Tone, TopScreen, WebAccess};

use super::super::{own, status, text};
use super::{
    ACCESS_AT, APP_PASSWORD, NEW_APP_PASSWORD, PIN, ROWS, SIGN_OUT_ALL, greyed_card, help, needing, page, pin_off,
    rows, screen, switch_card,
};

/// A made-up app password, as its card spells it.
const LETTERS: &str = "kmtp-rvxe-hwqa-bzcn";

fn sign_out_help(signed_in: &str) -> SettingHelp {
    help("Access", "Sign out all browsers", signed_in)
}

/// Y signs out, B keeps the browsers.
fn sign_out_prompt() -> Prompt {
    Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: text(Label::PromptSignOutAll),
        name: String::new(),
        lines: vec![Line::new(text(Label::PromptSignOutAllLine), Tone::Muted)],
        cancel: Command::new(Key::B, text(Label::ButtonKeep)),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: None,
        confirm: Some(Command::new(Key::Y, text(Label::ButtonSignOut))),
        is_dangerous: false,
        hint: String::new(),
    }
}

/// The question over the page; the top names its keys.
fn asked() -> (TopScreen, BottomScreen) {
    let prompt = sign_out_prompt();
    let hints = vec![Hint::new(vec![Key::B], text(Label::ButtonKeep))];
    let top = TopScreen { hints, ..switch_card(sign_out_help("3 signed in")) };
    (top, BottomScreen { prompt: Some(prompt.into()), ..page(SIGN_OUT_ALL, ACCESS_AT) })
}

/// App password off: New app password waits under it.
fn app_password_off() -> BottomScreen {
    let mut values = ROWS;
    values[APP_PASSWORD].1 = "Off";
    screen(rows(NEW_APP_PASSWORD, ACCESS_AT, &values))
}

pub(super) fn tops() -> Vec<(&'static str, TopScreen)> {
    let new_password = SettingHelp { preview: own(LETTERS), ..help("Access", "New app password", "") };
    vec![
        ("settings-sign-out-all", switch_card(sign_out_help("3 signed in"))),
        ("settings-sign-out-all-ask", asked().0),
        (
            "settings-pin-off",
            TopScreen {
                status: Status { web: WebAccess::Open, ..status() },
                ..greyed_card(needing(sign_out_help("0 signed in"), PIN))
            },
        ),
        ("settings-app-password", switch_card(help("Access", "App password", "On"))),
        ("settings-new-app-password", switch_card(new_password)),
        ("settings-new-app-password-off", greyed_card(help("Access", "New app password", ""))),
    ]
}

pub(super) fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("settings-sign-out-all", page(SIGN_OUT_ALL, ACCESS_AT)),
        ("settings-sign-out-all-ask", asked().1),
        ("settings-pin-off", pin_off(SIGN_OUT_ALL)),
        ("settings-app-password", page(APP_PASSWORD, ACCESS_AT)),
        ("settings-new-app-password", page(NEW_APP_PASSWORD, ACCESS_AT)),
        ("settings-new-app-password-off", app_password_off()),
    ]
}
