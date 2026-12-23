//! Updates: System's Updates row, the Updates page, and checks.

use ui::lang::Label;
use ui::lang::app::NAME;
use ui::model::{
    Bottom, BottomScreen, Command, Fact, Hint, JobDetail, JobRow, Key, Kind, Line, List, Menu, MenuRow, Opens, Picker,
    Prompt, Readings, SettingHelp, Switch, Tab, Tone, Top, TopScreen,
};

use super::activity::{card, choosing, finished, jobs, options, panel, running, window};
use super::lists::{job_row, marked};
use super::picture::Noted;
use super::settings::{card as setting_card, help, switch_card};
use super::{MB, capital, dates, fill, home, home_top, language, own, picking, system_top, text, top};

const VERSION: &str = "0.40.0";
/// The version the status bar shows as running.
const RUNNING: &str = "0.3.0";
const CHECKED: &str = "14:02";
/// The switches of both tables' checks, on.
const BOTH: [bool; 2] = [true; 2];

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Never,
    Checking,
    Downloading,
    Current,
    CurrentZero,
    Newer,
    Failed(Label),
    /// Only the games table's check failed.
    GamesFailed(Label),
    Ready,
}

/// The release's download, by the app's name and version.
fn name() -> String {
    format!("{NAME} {VERSION}")
}

fn downloading() -> JobRow {
    job_row(Kind::Download, &name(), 0.4, 3.9 * MB, "40% · 0:05")
}

/// Newest first: the download, then the check that found it.
fn ended() -> Vec<JobRow> {
    let ready = job_row(Kind::Download, &name(), 1.0, 3.9 * MB, &text(Label::JobReady));
    let found = job_row(Kind::Check, &fill(Label::JobCheckApp, &[]), 1.0, 1.0, &fill(Label::JobAvailable, &[VERSION]));
    vec![marked(ready, "", Tone::Good), marked(found, "", Tone::Good)]
}

/// The question: at start, or from the Updates page.
fn ask(is_from_system: bool) -> Prompt {
    let fact =
        |label: Label, value: &str| Fact { label: text(label), value: own(value), tone: Tone::Plain, mark: None };
    let downloaded = is_from_system.then(|| fact(Label::FactDownloaded, &dates::full("2026-11-25")));
    let facts = [fact(Label::FactSize, "3.9 MB"), fact(Label::FactInstalled, RUNNING)];
    let (cancel, alternative, hint) = if is_from_system {
        (Label::ButtonBack, Some(Command::new(Key::X, text(Label::ButtonDelete))), String::new())
    } else {
        (Label::ButtonNotNow, None, text(Label::PromptUpdateKept))
    };
    Prompt {
        title: text(Label::PromptInstallUpdate),
        title_warning: None,
        subtitle: String::new(),
        name: own(&name()),
        lines: vec![Line::new(text(Label::PromptUpdateRestarts), Tone::Plain)],
        cancel: Command::new(Key::B, text(cancel)),
        facts: facts.into_iter().chain(downloaded).collect(),
        choices: Vec::new(),
        cursor: 0,
        alternative,
        icon: None,
        confirm: Some(Command::new(Key::Y, text(Label::ButtonInstall))),
        is_dangerous: false,
        hint,
    }
}

/// The key line of a question: B alone.
fn asked_hints(prompt: &Prompt) -> Vec<Hint> {
    vec![Hint::new(vec![prompt.cancel.key], prompt.cancel.label.clone())]
}

fn ready_card() -> JobDetail {
    card(&ended()[0], &text(Label::JobReady), "", false)
}

fn cause(label: Label) -> String {
    if label == Label::ErrorSiteAnswered { fill(label, &["GitHub", "404"]) } else { capital(label) }
}

fn check_value(state: State) -> (String, Tone) {
    match state {
        State::Never => (text(Label::ValueNeverChecked), Tone::Muted),
        State::Checking => (text(Label::ClocksChecking), Tone::Muted),
        State::Downloading => (fill(Label::ValueDownloadAt, &[VERSION, "40"]), Tone::Accent),
        State::Current | State::CurrentZero => (fill(Label::ValueUpToDate, &[CHECKED]), Tone::Muted),
        State::Newer => (fill(Label::ValueAvailable, &[VERSION]), Tone::Good),
        State::Failed(_) | State::GamesFailed(_) => (text(Label::ValueCheckFailed), Tone::Warn),
        State::Ready => (fill(Label::ValueCheckedAt, &[CHECKED]), Tone::Muted),
    }
}

fn press_label(state: State) -> Option<Label> {
    match state {
        State::Checking | State::Downloading => None,
        State::Newer => Some(Label::ControlDownload),
        State::Ready => Some(Label::ControlInstall),
        _ => Some(Label::ControlCheck),
    }
}

fn fact(label: Label, value: String, tone: Tone) -> Fact {
    Fact { label: text(label), value, tone, mark: None }
}

fn facts(state: State) -> Vec<Fact> {
    let installed = fact(Label::FactInstalled, format!("{RUNNING} · {}", dates::full("2026-11-17")), Tone::Plain);
    let is_newer = matches!(state, State::Newer | State::Downloading | State::Ready);
    let latest = is_newer.then(|| fact(Label::ReleaseLatest, own(VERSION), Tone::Good));
    let downloaded = (state == State::Ready)
        .then(|| fact(Label::FactDownloaded, format!("3.9 MB · {}", dates::with("{2026-11-25}, 14:03")), Tone::Plain));
    let today = dates::with(&format!("{{2026-11-25}}, {CHECKED}"));
    let checked = match state {
        State::Never => fact(Label::FactChecked, text(Label::SettingNever), Tone::Muted),
        State::Checking => fact(Label::FactChecked, text(Label::ClocksChecking), Tone::Muted),
        State::Failed(err) => fact(Label::FactChecked, cause(err), Tone::Warn),
        _ => fact(Label::FactChecked, today, Tone::Plain),
    };
    let homebrew = match state {
        State::Never => fact(Label::FactHomebrew, text(Label::ValueNeverChecked), Tone::Muted),
        State::Checking => fact(Label::FactHomebrew, text(Label::ClocksChecking), Tone::Muted),
        State::Failed(err) => fact(Label::FactHomebrew, cause(err), Tone::Warn),
        State::CurrentZero => fact(Label::FactHomebrew, fill(Label::ValueUpToDate, &[CHECKED]), Tone::Plain),
        _ => {
            let found = language().counted_with(Label::ValueHomebrewFound, 3, &["3", CHECKED]);
            fact(Label::FactHomebrew, found, Tone::Good)
        }
    };
    let library = match state {
        State::Never => fact(Label::FactGames, text(Label::ValueNeverChecked), Tone::Muted),
        State::Checking => fact(Label::FactGames, text(Label::ClocksChecking), Tone::Muted),
        State::Failed(err) | State::GamesFailed(err) => fact(Label::FactGames, cause(err), Tone::Warn),
        _ => {
            let listed = language().counted_with(Label::ValueGamesChecked, 9340, &["9,340", CHECKED]);
            fact(Label::FactGames, listed, Tone::Plain)
        }
    };
    [installed].into_iter().chain(latest).chain(downloaded).chain([checked, homebrew, library]).collect()
}

fn page_top(state: State) -> TopScreen {
    let body = Top::Readings(Readings { title: text(Label::HeadUpdates), rows: facts(state) });
    let hints = press_label(state)
        .map(|label| Hint::new(vec![Key::A], text(label)))
        .into_iter()
        .chain([Hint::new(vec![Key::B], text(Label::ControlBack))])
        .collect();
    TopScreen { hints, ..top(body, &[]) }
}

fn menu_row(name: String, value: String, tone: Tone, opens: Opens) -> MenuRow {
    MenuRow { name, value, note: String::new(), tone, opens, is_enabled: true }
}

fn page_bottom(state: State, choice: Label, on: [bool; 2], cursor: usize, picker: Option<Picker>) -> BottomScreen {
    let (value, tone) = check_value(state);
    let install = (state == State::Ready)
        .then(|| menu_row(text(Label::MenuInstallUpdate), own(VERSION), Tone::Good, Opens::Nothing));
    let check = menu_row(text(Label::MenuCheckUpdates), value, tone, Opens::Nothing);
    let kgb = menu_row(text(Label::SettingAppCheck), text(choice), Tone::Accent, Opens::List);
    let at_start = |label: Label, is_on: bool| {
        let switch = Opens::Switch(Switch { is_on, default: Some(true) });
        menu_row(text(label), String::new(), Tone::Accent, switch)
    };
    let tables = [at_start(Label::SettingListAtStart, on[0]), at_start(Label::SettingGamesAtStart, on[1])];
    let rows: Vec<MenuRow> = install.into_iter().chain([check, kgb]).chain(tables).collect();
    let total = rows.len();
    let menu = Menu {
        title: text(Label::HeadUpdates),
        note: format!("{NAME} {RUNNING}"),
        has_back: true,
        rows: List { rows, cursor: Some(cursor), first: 0, total },
        shift: 0,
        actions: Vec::new(),
        header: None,
        picker,
    };
    BottomScreen { tab: Tab::System, body: Bottom::Menu(menu), prompt: None, flow: None, held: None }
}

fn system_menu(ready: bool) -> BottomScreen {
    let (value, tone) =
        if ready { (fill(Label::ValueReady, &[VERSION]), Tone::Good) } else { (String::new(), Tone::Muted) };
    let rows = vec![
        menu_row(text(Label::MenuUpdates), value, tone, Opens::Page),
        menu_row(text(Label::MenuSettings), String::new(), Tone::Muted, Opens::Page),
        menu_row(text(Label::MenuLog), own("256 lines"), Tone::Muted, Opens::Page),
        menu_row(text(Label::MenuReleaseNotes), String::new(), Tone::Muted, Opens::Page),
        menu_row(text(Label::MenuPending), own("2"), Tone::Warn, Opens::Nothing),
        menu_row(text(Label::MenuUnusedTickets), own("1"), Tone::Muted, Opens::Page),
    ];
    let menu = Menu {
        title: text(Label::HeadSystem),
        note: format!("{NAME} {RUNNING}"),
        has_back: false,
        rows: List { rows, cursor: Some(0), first: 0, total: 9 },
        shift: 0,
        actions: Vec::new(),
        header: None,
        picker: None,
    };
    BottomScreen { tab: Tab::System, body: Bottom::Menu(menu), prompt: None, flow: None, held: None }
}

fn choice_top(preview: Label) -> TopScreen {
    let default = Some(text(Label::SettingListDownloads));
    let last = Some(dates::with(&format!("{{2026-11-25}}, {CHECKED}")));
    setting_card(SettingHelp {
        group: text(Label::HeadUpdates),
        default,
        last,
        ..help("Updates", "KGB updates", &text(preview))
    })
}

/// A table's switch on the top screen.
fn at_start_top(name: &str, preview: &str, last: String) -> TopScreen {
    switch_card(SettingHelp { group: text(Label::HeadUpdates), last: Some(last), ..help("Updates", name, preview) })
}

fn homebrew_top(preview: &str, last: String) -> TopScreen {
    at_start_top("Check homebrew at start", preview, last)
}

fn games_top(preview: &str, last: String) -> TopScreen {
    at_start_top("Check game library at start", preview, last)
}

fn choice_picker() -> Picker {
    let options = [Label::SettingListNoUpdates, Label::SettingListDownloads, Label::SettingListInstalls];
    Picker {
        title: text(Label::SettingAppCheck),
        options: options.map(text).to_vec(),
        selected: Some(1),
        default: Some(1),
        cursor: 1,
        offset: 0,
        samples: Vec::new(),
    }
}

const STATES: [(&str, State, Label); 10] = [
    ("updates-never", State::Never, Label::ValueDownload),
    ("updates-checking", State::Checking, Label::ValueDownload),
    ("updates-downloading", State::Downloading, Label::ValueDownload),
    ("updates-current", State::Current, Label::ValueDownload),
    ("updates-current-homebrew", State::CurrentZero, Label::ValueDownload),
    ("updates-newer", State::Newer, Label::ValueOff),
    ("updates-failed", State::Failed(Label::ErrorNoWifi), Label::ValueDownload),
    ("updates-failed-long", State::Failed(Label::ErrorSiteAnswered), Label::ValueDownload),
    ("updates-games-failed", State::GamesFailed(Label::ErrorSiteAnswered), Label::ValueDownload),
    ("updates-ready", State::Ready, Label::ValueDownload),
];

fn failed_offline_row() -> JobRow {
    let check = job_row(Kind::Check, &fill(Label::JobCheckApp, &[]), 1.0, 1.0, &text(Label::JobFailed));
    marked(check, "", Tone::Warn)
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let done = || jobs(window(finished(ended()), 0, 1), "");
    let offline = jobs(window(finished(vec![failed_offline_row()]), 0, 1), "");
    let (at_start, from_row) = (ask(false), ask(true));
    let open = || TopScreen { hints: vec![Hint::new(vec![Key::A], text(Label::ControlOpen))], ..system_top() };
    let ask_top = TopScreen { hints: asked_hints(&from_row), ..page_top(State::Ready) };
    let last = dates::with(&format!("{{2026-11-25}}, {CHECKED}"));
    let mut all = vec![
        ("home-update-ask", TopScreen { hints: asked_hints(&at_start), ..home_top() }),
        ("update-ask-row", ask_top),
        ("update-download", jobs(window(running(vec![downloading()]), 0, 1), "1.9 MB/s in all")),
        ("update-ready", done()),
        ("update-ready-options", choosing(done())),
        ("update-check-offline", offline),
        ("updates-system", open()),
        ("update-system", open()),
        ("updates-choice", choice_top(Label::SettingPreviewDownload)),
        ("updates-choice-list", picking(choice_top(Label::SettingPreviewDownload))),
        ("updates-choice-install", choice_top(Label::SettingPreviewInstall)),
        ("updates-homebrew", homebrew_top("On", last.clone())),
        ("updates-homebrew-off", homebrew_top("Off", last.clone())),
        ("updates-homebrew-never", homebrew_top("On", text(Label::SettingNever))),
        ("updates-games", games_top("On", last.clone())),
        ("updates-games-off", games_top("Off", last)),
        ("updates-games-never", games_top("On", text(Label::SettingNever))),
    ];
    all.extend(STATES.iter().map(|(name, state, _)| (*name, page_top(*state))));
    all
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let ready_page = page_bottom(State::Ready, Label::ValueDownload, BOTH, 0, None);
    let mut all = vec![
        ("home-update-ask", BottomScreen { prompt: Some(ask(false).into()), ..home::bottom() }),
        ("update-ask-row", BottomScreen { prompt: Some(ask(true).into()), ..ready_page }),
        ("update-download", panel(card(&downloading(), "", "", true), "1 of 1")),
        ("update-ready", panel(ready_card(), "1 of 2")),
        ("update-ready-options", options(&name(), [false, false, false, false, true, false], false)),
        ("update-check-offline", panel(card(&failed_offline_row(), &capital(Label::ErrorNoWifi), "", false), "1 of 1")),
        ("updates-system", system_menu(false)),
        ("update-system", system_menu(true)),
        ("updates-choice", page_bottom(State::Current, Label::ValueDownload, BOTH, 1, None)),
        ("updates-choice-list", page_bottom(State::Current, Label::ValueDownload, BOTH, 1, Some(choice_picker()))),
        ("updates-choice-install", page_bottom(State::Current, Label::ValueInstall, BOTH, 1, None)),
        ("updates-homebrew", page_bottom(State::Current, Label::ValueInstall, BOTH, 2, None)),
        ("updates-homebrew-off", page_bottom(State::Current, Label::ValueDownload, [false, true], 2, None)),
        ("updates-homebrew-never", page_bottom(State::Never, Label::ValueDownload, BOTH, 2, None)),
        ("updates-games", page_bottom(State::Current, Label::ValueDownload, BOTH, 3, None)),
        ("updates-games-off", page_bottom(State::Current, Label::ValueDownload, [true, false], 3, None)),
        ("updates-games-never", page_bottom(State::Never, Label::ValueDownload, BOTH, 3, None)),
    ];
    all.extend(STATES.iter().map(|(name, state, choice)| (*name, page_bottom(*state, *choice, BOTH, 0, None))));
    all
}

/// Failed check by hand: toast naming the cause once.
pub fn noted() -> Vec<(&'static str, Noted)> {
    let state = State::Failed(Label::ErrorSiteAnswered);
    let shown = Noted {
        top: page_top(state),
        bottom: page_bottom(state, Label::ValueDownload, BOTH, 0, None),
        text: fill(Label::ToastNotChecked, &[&cause(Label::ErrorSiteAnswered)]),
        tone: Tone::Warn,
    };
    vec![("updates-failed-toast", shown)]
}
