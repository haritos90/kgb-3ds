//! Update notices, a folder read, a delete, the countdown.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Command, Fact, Hint, Icon, Key, Line, Notice, Progress, Prompt, Tab, Tone, Top, TopScreen,
};

use super::browse_bottom::{asking, package_panel, prompt};
use super::{art, own, status, text};

/// The update's versions, on a row of their own.
const VERSIONS: &str = "0.25.24 \u{2192} 0.25.25";

/// A pushed update, its bytes still coming in.
pub fn receiving() -> Notice {
    let lines = [VERSIONS, "Receiving", "1.2 MB / 2.4 MB"].map(|line| Line::new(own(line), Tone::Muted)).to_vec();
    Notice {
        title: text(Label::UpdateTitle),
        lines,
        progress: Some(Progress { done: 400, total: 1000 }),
        actions: vec![Command::new(Key::X, own("Cancel"))],
        pressed: None,
    }
}

/// Every byte in; the system commits the title.
pub fn finishing() -> Notice {
    let lines = [VERSIONS, "Finishing", "2.4 MB / 2.4 MB"].map(|line| Line::new(own(line), Tone::Muted)).to_vec();
    Notice {
        title: text(Label::UpdateTitle),
        lines,
        progress: Some(Progress { done: 800, total: 1000 }),
        actions: vec![Command::new(Key::X, own("Cancel"))],
        pressed: None,
    }
}

pub fn restarting() -> Notice {
    let lines =
        [VERSIONS, "Restarting", "Back in a few seconds"].map(|line| Line::new(own(line), Tone::Muted)).to_vec();
    Notice {
        title: text(Label::UpdateTitle),
        lines,
        progress: Some(Progress { done: 860, total: 1000 }),
        actions: Vec::new(),
        pressed: None,
    }
}

/// A notice on the top screen; general buttons become hints.
pub fn top(n: Notice) -> TopScreen {
    let hints = n
        .actions
        .iter()
        .filter(|own| own.key.is_general())
        .map(|own| Hint::new(vec![own.key], own.label.clone()))
        .collect();
    TopScreen { status: status(), body: Top::Notice(n), hints, has_tabs: false, screenshot: None, held: None }
}

/// A notice on the bottom screen under Home.
pub fn home_bottom(n: Notice) -> BottomScreen {
    BottomScreen { tab: Tab::Home, body: Bottom::Notice(n), prompt: None, flow: None, held: None }
}

/// A large folder being read; Cancel goes back.
fn reading() -> Notice {
    Notice {
        title: own("gba"),
        lines: vec![Line::new(own("Reading"), Tone::Muted), Line::new(own("1234 items"), Tone::Muted)],
        progress: Some(Progress { done: 1234, total: 2000 }),
        actions: vec![Command::new(Key::B, own("Cancel"))],
        pressed: None,
    }
}

pub fn reading_top() -> TopScreen {
    let hints = vec![Hint::new(vec![Key::B], own("Cancel"))];
    TopScreen { status: status(), body: Top::Notice(reading()), hints, has_tabs: true, screenshot: None, held: None }
}

/// The touch screen keeps Cancel alone.
pub fn reading_bottom() -> BottomScreen {
    let keys =
        Notice { title: String::new(), lines: Vec::new(), progress: None, actions: reading().actions, pressed: None };
    BottomScreen { tab: Tab::Files, body: Bottom::Notice(keys), prompt: None, flow: None, held: None }
}

/// A long delete followed on screen.
fn deleting() -> Notice {
    Notice {
        title: own("Gem Hunt Y (Europe).cci, Harbor Lights 3D.cci"),
        lines: vec![
            Line::new(own("Deleting"), Tone::Muted),
            Line::new(own("512.0 MB of 1.3 GB"), Tone::Muted),
            Line::new(own("1 of 2 files"), Tone::Muted),
        ],
        progress: Some(Progress { done: 512, total: 1331 }),
        actions: vec![Command::new(Key::B, own("Move to background")), Command::new(Key::X, own("Cancel"))],
        pressed: None,
    }
}

pub fn deleting_top() -> TopScreen {
    let hints = vec![Hint::new(vec![Key::B], own("Background"))];
    TopScreen { status: status(), body: Top::Notice(deleting()), hints, has_tabs: true, screenshot: None, held: None }
}

/// Move to background and Cancel; a note under the first.
pub fn deleting_bottom() -> BottomScreen {
    under_note(deleting())
}

fn under_note(shown: Notice) -> BottomScreen {
    let note = vec![Line::new(own("Progress can be checked in the Home tab."), Tone::Muted)];
    let keys = Notice { title: String::new(), lines: note, progress: None, ..shown };
    BottomScreen { tab: Tab::Files, body: Bottom::Notice(keys), prompt: None, flow: None, held: None }
}

/// Cancelled: its current file finishes first; nothing answers.
fn stopping() -> Notice {
    let mut notice = deleting();
    notice.lines[0].text = own("Stopping\u{2026}");
    Notice { pressed: Some(Key::X), ..notice }
}

pub fn stopping_top() -> TopScreen {
    TopScreen {
        status: status(),
        body: Top::Notice(stopping()),
        hints: Vec::new(),
        has_tabs: true,
        screenshot: None,
        held: None,
    }
}

pub fn stopping_bottom() -> BottomScreen {
    under_note(stopping())
}

/// X on an update or a delete asks first.
fn cancel_prompt(title: &str, name: &str) -> Prompt {
    let ask = prompt(title, name, &[], Vec::new(), Some((Key::Y, "Cancel it")));
    Prompt { cancel: Command::new(Key::B, own("Keep")), is_dangerous: true, ..ask }
}

fn cancel_hints() -> Vec<Hint> {
    vec![Hint::new(vec![Key::B], own("Keep"))]
}

pub fn update_cancel_top() -> TopScreen {
    TopScreen { hints: cancel_hints(), ..top(receiving()) }
}

pub fn update_cancel_bottom() -> BottomScreen {
    let prompt = Some(cancel_prompt("Cancel update?", "").into());
    BottomScreen { tab: Tab::Home, body: Bottom::Notice(receiving()), prompt, flow: None, held: None }
}

pub fn delete_cancel_top() -> TopScreen {
    TopScreen { hints: cancel_hints(), ..deleting_top() }
}

pub fn delete_cancel_bottom() -> BottomScreen {
    BottomScreen { prompt: Some(cancel_prompt("Cancel delete?", &deleting().title).into()), ..deleting_bottom() }
}

/// Every job ended; Power off follows unless cancelled.
fn countdown() -> Notice {
    Notice {
        title: own("Powering off in 7 s"),
        lines: vec![Line::new(text(Label::WhenDoneEnded), Tone::Muted)],
        progress: Some(Progress { done: 3, total: 10 }),
        actions: vec![Command::new(Key::B, own("Cancel")), Command::new(Key::Y, own("Power off now"))],
        pressed: None,
    }
}

pub fn countdown_top() -> TopScreen {
    top(countdown())
}

pub fn countdown_bottom() -> BottomScreen {
    BottomScreen { tab: Tab::Home, body: Bottom::Notice(countdown()), prompt: None, flow: None, held: None }
}

/// Leaving held while a delete runs, in the words given.
fn holding([title, now, verb]: [&str; 3]) -> Prompt {
    let lines = [own("Operations in the Home tab are still running."), format!("{now} now stops them part way.")];
    let mut lines: Vec<Line> = lines.into_iter().map(|line| Line::new(line, Tone::Plain)).collect();
    lines.push(Line::new(own("Active operations: 3"), Tone::Muted));
    Prompt {
        title: format!("{title} on hold"),
        lines,
        cancel: Command::new(Key::B, own("Back")),
        hint: own("Planned actions are shown in the Home tab."),
        alternative: Some(Command::new(Key::X, format!("Stop them and {verb} now"))),
        confirm: Some(Command::new(Key::Y, format!("{title} when they finish"))),
        ..prompt("", "", &[], Vec::new(), None)
    }
}

/// Questions with lines of three and four rows.
fn wrapped_prompts() -> Vec<(&'static str, BottomScreen)> {
    let whole = "Everything inside the folder and the folders under it is copied to the card";
    let more = "Stop the copy in the Home tab; the files already copied stay in place";
    let running = Fact { label: own("Running"), value: own("3"), tone: Tone::Warn, mark: None };
    let ask = |lines: &[(&str, Tone)], facts: Vec<Fact>, icon: Option<Icon>| {
        let question = prompt("Copy the folder?", "Harbor Lights", lines, facts, Some((Key::Y, "Copy")));
        asking(package_panel(), Prompt { icon, ..question })
    };
    let (plain, muted) = ((whole, Tone::Plain), ("Needs 1.3 GB", Tone::Muted));
    vec![
        ("browse-ask-rows-three", ask(&[plain, muted], Vec::new(), None)),
        ("browse-ask-rows-four", ask(&[plain, (more, Tone::Muted)], Vec::new(), None)),
        ("browse-ask-rows-facts", ask(&[plain], vec![running.clone()], None)),
        ("browse-ask-rows-icon-three", ask(&[plain, muted], vec![running.clone()], Some(art(48, 2)))),
        ("browse-ask-rows-icon-four", ask(&[plain, (more, Tone::Muted)], Vec::new(), Some(art(48, 2)))),
        ("browse-ask-rows-icon-four-facts", ask(&[plain, (more, Tone::Muted)], vec![running], Some(art(48, 2)))),
    ]
}

/// A long delete's prompt, and leaving held while it runs.
pub fn long_prompts() -> Vec<(&'static str, BottomScreen)> {
    let delete_long = Prompt {
        subtitle: own("Progress can be checked in the Home tab."),
        alternative: Some(Command::new(Key::X, own("I'll wait"))),
        ..prompt(
            "Long operation expected - execute in background?",
            "Gem Hunt Y (Europe).cci, Harbor Lights 3D.cci",
            &[("Frees 1.3 GB", Tone::Muted), ("Undo cannot keep them: no way back", Tone::Warn)],
            Vec::new(),
            Some((Key::Y, "Yes")),
        )
    };
    let mut unsaved = holding(["Exit", "Exiting", "exit"]);
    unsaved.lines.pop();
    unsaved.lines.push(Line::alone(text(Label::PromptPlaylistsUnsaved), Tone::Warn));
    let held = vec![
        ("browse-ask-delete-long", asking(package_panel(), delete_long)),
        ("browse-quit-running", asking(package_panel(), holding(["Exit", "Exiting", "exit"]))),
        ("browse-quit-unsaved", asking(package_panel(), unsaved)),
        ("browse-power-off-running", asking(package_panel(), holding(["Power off", "Powering off", "power off"]))),
        ("browse-restart-running", asking(package_panel(), holding(["Restart", "Restarting", "restart"]))),
    ];
    held.into_iter().chain(wrapped_prompts()).collect()
}
