//! The selected job's Options, and what follows the last job.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Cell, Command, Flowing, Grid, Hint, Key, Line, Notice, Picker, Prompt, Tab, Tone, Top,
    TopScreen,
};

use super::lists::lone;
use super::{home, jobs, own, text};

const CELLS: usize = 7;

/// The labels of the Options, in order.
const LABELS: [Label; CELLS] = [
    Label::ActionCancel,
    Label::ActionCancelAll,
    Label::ActionUndo,
    Label::ActionForget,
    Label::ActionInstall,
    Label::ActionResume,
    Label::ControlWhenDone,
];

/// The Options over the first tab, `enabled` cells lit.
fn options_over(name: &str, enabled: [bool; CELLS], planned: Label) -> BottomScreen {
    let cell = |(label, is_enabled): (&Label, bool)| Cell {
        label: text(*label),
        value: if is_enabled && *label == Label::ControlWhenDone { text(planned) } else { String::new() },
        is_enabled,
        is_current: false,
        opens_more: matches!(label, Label::ActionCancelAll | Label::ActionForget | Label::ControlWhenDone),
        switch: None,
    };
    let cells = LABELS.iter().zip(enabled).map(cell).collect();
    let cursor = enabled.iter().position(|on| *on).unwrap_or(0);
    let grid = Grid { title: text(Label::HeadOptions), note: own(name), columns: 2, cells, cursor };
    BottomScreen { tab: Tab::Home, body: Bottom::Grid(grid), prompt: None, flow: Some(Flowing::serving()), held: None }
}

/// Six cells as given; When done follows Cancel all.
pub(super) fn options(name: &str, enabled: [bool; 6]) -> BottomScreen {
    let mut cells = [false; CELLS];
    cells[..enabled.len()].copy_from_slice(&enabled);
    cells[CELLS - 1] = enabled[1];
    options_over(name, cells, Label::WhenDoneNothing)
}

/// A and B while the Options are open.
pub(super) fn choosing(screen: TopScreen) -> TopScreen {
    let hint = |key, label| Hint::new(vec![key], text(label));
    TopScreen { hints: vec![hint(Key::A, Label::ControlChoose), hint(Key::B, Label::ControlBack)], ..screen }
}

/// The values of When done; `has_server` adds the server's restart.
fn follow(has_server: bool, cursor: usize) -> Picker {
    let server = has_server.then_some(Label::WhenDoneServer);
    let labels = [Label::WhenDoneNothing].into_iter().chain(server);
    let labels = labels.chain([Label::WhenDoneExit, Label::WhenDoneRestart, Label::WhenDonePowerOff]);
    let (title, options) = (text(Label::WhenDoneTitle), labels.map(text).collect());
    let selected = Some(usize::from(has_server));
    Picker { title, options, selected, default: Some(0), cursor, offset: 0, samples: Vec::new() }
}

/// The value under the pad and its effect, while choosing.
fn effect(value: Label, effect: Label) -> TopScreen {
    let lines = vec![Line::new(text(effect), Tone::Muted)];
    let card = Notice { title: text(value), lines, progress: None, actions: Vec::new(), pressed: None };
    choosing(lone(Top::Notice(card)))
}

/// Power off picked: what it does, before it is set.
fn confirm() -> Prompt {
    Prompt {
        title: own("Power off when done?"),
        title_warning: None,
        subtitle: String::new(),
        name: String::new(),
        lines: vec![Line::new(text(Label::WhenDoneEffectPowerOff), Tone::Plain)],
        cancel: Command::new(Key::B, text(Label::ButtonCancel)),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: None,
        confirm: Some(Command::new(Key::Y, own("Confirm"))),
        is_dangerous: false,
        hint: text(Label::PromptPlanned),
    }
}

/// The tab while an install runs and `follows` is planned.
pub(super) fn planned(follows: Label) -> (TopScreen, BottomScreen) {
    let bottom = jobs::with(busy(), |tab| tab.when_done = jobs::when_done(follows, true, true));
    (home::busy_top(), bottom)
}

fn busy() -> BottomScreen {
    jobs::tab(&jobs::busy(), Some(0))
}

fn picking(picker: Picker) -> BottomScreen {
    jobs::with(busy(), |tab| tab.picker = Some(picker))
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("home-options", choosing(home::busy_top())),
        ("home-options-over", choosing(home::busy_top())),
        ("when-done-list", effect(Label::WhenDonePowerOff, Label::WhenDoneEffectPowerOff)),
        ("when-done-list-server", effect(Label::WhenDoneServer, Label::WhenDoneEffectServer)),
        ("when-done-ask", home::busy_top()),
        ("when-done-server", planned(Label::WhenDoneControlServer).0),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let running = [true, true, false, false, false, false, true];
    vec![
        ("home-options", options_over(jobs::VILLA, running, Label::WhenDonePowerOff)),
        ("home-options-over", options("Pocket Garden", [false, true, false, false, false, false])),
        ("when-done-list", picking(follow(false, 3))),
        ("when-done-list-server", picking(follow(true, 1))),
        ("when-done-ask", BottomScreen { prompt: Some(confirm().into()), ..busy() }),
        ("when-done-server", planned(Label::WhenDoneControlServer).1),
    ]
}
