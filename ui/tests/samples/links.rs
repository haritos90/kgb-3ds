//! Remote install over the first tab: its prompts.

use ui::lang::Label;
use ui::model::{BottomScreen, Choice, Command, Hint, Key, Line, Prompt, Tone, TopScreen};

use super::texts::{self, capital, fill, text};
use super::{home, home_top, own};

/// A Link prompt: title, name, lines and keys.
pub(super) fn link_prompt(
    title: &str,
    name: &str,
    lines: Vec<Line>,
    keys: (Option<String>, Option<String>, String),
) -> Prompt {
    let (confirm, alternative, cancel) = keys;
    Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: own(title),
        name: own(name),
        lines,
        cancel: Command::new(Key::B, cancel),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: alternative.map(|label| Command::new(Key::X, label)),
        icon: None,
        confirm: confirm.map(|label| Command::new(Key::Y, label)),
        is_dangerous: false,
        hint: String::new(),
    }
}

/// Hosts of links: short, long, and an address.
const HOST: &str = "files.example.com";
const LONG_HOST: &str = "downloads.eu-west-mirror-number-seven.cdn.files.example.com";
const ADDRESS: &str = "192.168.1.20";

/// A lone link: its host, then its name.
fn one_link(host: &str) -> Vec<Line> {
    vec![Line::link(host, ""), Line::new(own("lantern-quest.cia"), Tone::Plain)]
}

/// The muted row counting the links left out.
fn and_more(count: usize) -> Line {
    Line::new(fill(Label::HomeAndMore, &[&texts::language().marks().count(count as u64)]), Tone::Muted)
}

/// `count` link rows; past five, four and a count.
fn link_rows(count: usize) -> Vec<Line> {
    let names = ["lantern-quest.cia", "tool.3dsx", "puzzle-pack.cia", "theme-maker.3dsx", "map-viewer.cia"];
    let hosts = [HOST, ADDRESS, LONG_HOST];
    let fits = if count <= names.len() { count } else { names.len() - 1 };
    let rows = (0..fits).map(|i| Line::link(hosts[i % hosts.len()], names[i]));
    let more = (fits < count).then(|| and_more(count - fits));
    rows.chain(more).collect()
}

/// A chooser's button, pressed by its `key`.
pub(super) fn button(key: Key, label: Label, is_enabled: bool) -> Choice {
    Choice { label: text(label), value: String::new(), tone: Tone::Plain, is_on: false, is_enabled, key: Some(key) }
}

/// Remote install: scan, type, or kept links.
fn link_chooser(last: Option<Vec<Line>>) -> Prompt {
    let choices = vec![
        button(Key::A, Label::ButtonScanCode, true),
        button(Key::Y, Label::ButtonTypeLink, true),
        button(Key::X, Label::ButtonLastLink, last.is_some()),
    ];
    Prompt {
        choices,
        cancel: Command::new(Key::B, text(Label::ButtonCancel)),
        ..link_prompt(&text(Label::PromptRemoteInstall), "", last.unwrap_or_default(), (None, None, String::new()))
    }
}

/// The question after the keyboard: host and path end.
fn link_question(links: usize, lines: Vec<Line>) -> Prompt {
    let title = match links {
        1 => text(Label::PromptInstallOne),
        many => texts::language().locale().counted(Label::PromptInstallMany, many),
    };
    let keys = (Some(text(Label::ButtonInstall)), None, text(Label::ButtonCancel));
    link_prompt(&title, "", lines, keys)
}

/// A refused line, named as the prompt names it.
fn link_refused(name: &str, cause: Label) -> Prompt {
    let said = |label: Label, tone: Tone| Line::new(capital(label), tone);
    let lines = vec![said(cause, Tone::Plain), said(Label::FixCheckLink, Tone::Muted)];
    let keys = (None, None, text(Label::ButtonBack));
    link_prompt(&text(Label::PromptCannotInstall), name, lines, keys)
}

pub(super) fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let over = |prompt: Prompt| BottomScreen { prompt: Some(prompt.into()), ..home::bottom() };
    let kept = vec![Line::link(HOST, "lantern-quest.cia"), and_more(2)];
    vec![
        ("home-link-chooser", over(link_chooser(Some(kept.clone())))),
        ("home-link-chooser-type-lit", over(Prompt { cursor: 1, ..link_chooser(Some(kept)) })),
        ("home-link-chooser-one", over(link_chooser(Some(one_link(LONG_HOST))))),
        ("home-link-chooser-none", over(link_chooser(None))),
        ("home-link-question", over(link_question(1, one_link(HOST)))),
        // The scan samples' code, read.
        ("home-link-question-address", over(link_question(1, one_link(ADDRESS)))),
        ("home-link-question-long", over(link_question(1, one_link(LONG_HOST)))),
        ("home-link-question-3", over(link_question(3, link_rows(3)))),
        ("home-link-question-5", over(link_question(5, link_rows(5)))),
        ("home-link-question-many", over(link_question(8, link_rows(8)))),
        (
            "home-link-refused",
            over(link_refused("ftp://files.example.com/lantern-quest.cia", Label::ErrorLinkUnsupported)),
        ),
        // Plain words in a code get a scheme in front.
        (
            "home-link-refused-words",
            over(link_refused("http://Meet at the north gate at noon", Label::ErrorLinkInvalid)),
        ),
        (
            "home-link-refused-credentials",
            over(link_refused("https://files.example.com/lantern-quest.cia", Label::ErrorLinkCredentials)),
        ),
    ]
}

/// The top screen under a question, with its keys.
pub(super) fn asking_top(keys: &[(Key, Label)]) -> TopScreen {
    let hints = keys.iter().map(|(key, label)| Hint::new(vec![*key], text(*label))).collect();
    TopScreen { hints, ..home_top() }
}

/// The top screens under chooser, question and refusal.
pub(super) fn tops() -> Vec<(&'static str, TopScreen)> {
    // The chooser's buttons show their keys: A and B only.
    let chooser = [(Key::B, Label::ButtonCancel), (Key::A, Label::ButtonSelect)];
    let question = [(Key::B, Label::ButtonCancel)];
    vec![
        ("home-link-chooser", asking_top(&chooser)),
        ("home-link-chooser-type-lit", asking_top(&chooser)),
        ("home-link-chooser-none", asking_top(&chooser)),
        ("home-link-question-address", asking_top(&question)),
        ("home-link-refused-words", asking_top(&[(Key::B, Label::ButtonBack)])),
    ]
}
