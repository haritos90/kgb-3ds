//! Updates: System's Updates row, the Updates page, and checks.

use ui::lang::Label;
use ui::lang::app::NAME;
use ui::model::{
    Bottom, BottomScreen, Command, Fact, Hint, JobDetail, Key, Kind, Line, List, Menu, MenuRow, Opens, Picker, Prompt,
    Readings, SettingHelp, Switch, Tab, Tone, Top, TopScreen,
};

use super::job_options::{choosing, options};
use super::jobs::{self, Jobs, ended, lone, running};
use super::picture::Noted;
use super::settings::{card as setting_card, help, switch_card};
use super::{MB, capital, dates, fill, home, home_top, language, own, picking, system_top, text, top};

const VERSION: &str = "0.40.0";
/// The version the status bar shows as running.
const RUNNING: &str = "0.3.0";
const CHECKED: &str = "14:02";
/// The switches of both tables' checks, on.
const BOTH: [bool; 2] = [true; 2];

/// What one check's row shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Known {
    Never,
    Checking,
    Downloading,
    Current,
    /// Checked, with an answer that is not known now.
    Checked,
    Newer,
    /// The newer release's download failed.
    NotDownloaded(Label),
    /// Installed homebrew or core templates with updates.
    Outdated,
    Updating,
    Unavailable,
    Failed(Label),
}

/// The page's four checks, and what else changes it.
#[derive(Clone, Copy)]
struct State {
    own: Known,
    list: Known,
    games: Known,
    cores: Known,
    /// Checked on the day before, not today.
    is_old: bool,
    /// A downloaded release waits.
    is_ready: bool,
}

/// KGB's row, the tables', and core templates, checked today.
const fn page(own: Known, list: Known, games: Known, cores: Known) -> State {
    State { own, list, games, cores, is_old: false, is_ready: false }
}

const NEVER: State = page(Known::Never, Known::Never, Known::Never, Known::Never);
const CHECKING: State = page(Known::Checking, Known::Checking, Known::Checking, Known::Checking);
const CURRENT: State = page(Known::Current, Known::Current, Known::Current, Known::Current);
const NEWER: State = page(Known::Newer, Known::Current, Known::Current, Known::Current);
const READY: State = State { is_ready: true, ..page(Known::Checked, Known::Current, Known::Current, Known::Current) };

const fn failed(cause: Label) -> State {
    page(Known::Failed(cause), Known::Failed(cause), Known::Failed(cause), Known::Failed(cause))
}

/// The release's download, by the app's name and version.
fn name() -> String {
    format!("{NAME} {VERSION}")
}

fn downloading() -> JobDetail {
    running(Kind::Download, &name(), 0.4, 3.9 * MB)
}

/// Newest first: the download, then the check that found it.
fn found() -> BottomScreen {
    let good = |label: Label, args: &[&str]| fill(label, args);
    let ready = ended(Kind::Download, &name(), 3.9 * MB, (&good(Label::JobReady, &[]), Tone::Good), &[]);
    let note = good(Label::JobAvailable, &[VERSION]);
    let check = ended(Kind::Check, &fill(Label::JobCheckApp, &[]), 1.0, (&note, Tone::Good), &[]);
    jobs::tab(&Jobs { done: vec![ready, check], ..Jobs::default() }, Some(0))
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

/// Causes that only another check gets past.
fn is_gone(label: Label) -> bool {
    matches!(label, Label::ErrorSiteAnswered | Label::ErrorReleaseMismatch)
}

fn cause(label: Label) -> String {
    if label == Label::ErrorSiteAnswered { fill(label, &["GitHub", "404"]) } else { capital(label) }
}

impl State {
    /// A time of today, else the day.
    fn when(self) -> String {
        if self.is_old { dates::full("2026-11-24") } else { own(CHECKED) }
    }

    fn moment(self) -> String {
        dates::with(&format!("{{{}}}, {CHECKED}", if self.is_old { "2026-11-24" } else { "2026-11-25" }))
    }

    fn row(self, name: String, known: Known, opens_outdated: bool) -> MenuRow {
        let (value, tone) = match known {
            Known::Never => (text(Label::ValueNeverChecked), Tone::Muted),
            Known::Checking => (text(Label::ClocksChecking), Tone::Muted),
            Known::Downloading => (fill(Label::ValueDownloadAt, &[VERSION, "40"]), Tone::Good),
            Known::Current => (fill(Label::ValueUpToDate, &[&self.when()]), Tone::Muted),
            Known::Checked => (fill(Label::ValueCheckedAt, &[&self.when()]), Tone::Muted),
            Known::Newer => (fill(Label::ValueAvailable, &[VERSION]), Tone::Good),
            Known::Outdated => {
                (language().counted_with(Label::ValueHomebrewFound, 3, &["3", &self.when()]), Tone::Good)
            }
            Known::Updating => (text(Label::ValueCoresUpdating), Tone::Muted),
            Known::Unavailable => (text(Label::ValueCoresUnavailable), Tone::Muted),
            Known::NotDownloaded(label) | Known::Failed(label) => (cause(label), Tone::Warn),
        };
        let opens = if known == Known::Outdated && opens_outdated { Opens::Page } else { Opens::Nothing };
        MenuRow { is_enabled: known != Known::Unavailable, ..menu_row(name, value, tone, opens) }
    }

    /// What A does on the first row.
    fn press_label(self) -> Option<Label> {
        match self.own {
            _ if self.is_ready => Some(Label::ControlInstall),
            Known::Checking | Known::Downloading => None,
            Known::NotDownloaded(label) if is_gone(label) => Some(Label::ControlCheck),
            Known::Newer | Known::NotDownloaded(_) => Some(Label::ControlDownload),
            _ => Some(Label::ControlCheck),
        }
    }
}

fn fact(label: Label, value: String, tone: Tone) -> Fact {
    Fact { label: text(label), value, tone, mark: None }
}

fn facts(state: State) -> Vec<Fact> {
    let installed = fact(Label::FactInstalled, format!("{RUNNING} · {}", dates::full("2026-11-17")), Tone::Plain);
    let is_newer = state.is_ready
        || match state.own {
            Known::NotDownloaded(label) => !is_gone(label),
            own => matches!(own, Known::Newer | Known::Downloading),
        };
    let latest = is_newer.then(|| fact(Label::ReleaseLatest, own(VERSION), Tone::Good));
    let downloaded = state
        .is_ready
        .then(|| fact(Label::FactDownloaded, format!("3.9 MB · {}", dates::with("{2026-11-25}, 14:03")), Tone::Plain));
    let checked = |label: Label, known: Known, value: String| match known {
        Known::Never => fact(label, text(Label::SettingNever), Tone::Muted),
        Known::Unavailable => fact(label, text(Label::ValueCoresUnavailable), Tone::Muted),
        Known::Failed(failure) => fact(label, cause(failure), Tone::Warn),
        _ => fact(label, value, Tone::Plain),
    };
    let at = state.moment();
    let listed = language().counted_with(Label::ValueGamesChecked, 9340, &["9,340", &at]);
    let checks = [
        checked(Label::FactChecked, state.own, at.clone()),
        checked(Label::FactHomebrew, state.list, fill(Label::ValueCheckedAt, &[&at])),
        checked(Label::FactGames, state.games, listed),
        checked(Label::FactCores, state.cores, fill(Label::ValueCheckedAt, &[&at])),
    ];
    [installed].into_iter().chain(latest).chain(downloaded).chain(checks).collect()
}

fn page_top(state: State) -> TopScreen {
    let body = Top::Readings(Readings { title: text(Label::HeadUpdates), rows: facts(state) });
    let hints = state
        .press_label()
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
    let install =
        state.is_ready.then(|| menu_row(text(Label::MenuInstallUpdate), own(VERSION), Tone::Good, Opens::Nothing));
    let checks = [
        state.row(own(NAME), state.own, false),
        state.row(text(Label::MenuCheckHomebrew), state.list, true),
        state.row(text(Label::MenuCheckGames), state.games, false),
        state.row(text(Label::MenuCheckCores), state.cores, false),
    ];
    let kgb = menu_row(text(Label::SettingAppCheck), text(choice), Tone::Accent, Opens::List);
    let at_start = |label: Label, is_on: bool| {
        let switch = Opens::Switch(Switch { is_on, default: Some(true) });
        menu_row(text(label), String::new(), Tone::Accent, switch)
    };
    let tables = [at_start(Label::SettingListAtStart, on[0]), at_start(Label::SettingGamesAtStart, on[1])];
    let all_rows: Vec<MenuRow> = install.into_iter().chain(checks).chain([kgb]).chain(tables).collect();
    let total = all_rows.len();
    let first = cursor.saturating_sub(5).min(total.saturating_sub(6));
    let rows = all_rows[first..(first + 6).min(total)].to_vec();
    let menu = Menu {
        title: text(Label::HeadUpdates),
        note: String::new(),
        has_back: true,
        rows: List { rows, cursor: Some(cursor - first), first, total },
        shift: 0,
        actions: Vec::new(),
        header: Some(Command::new(Key::X, text(Label::ControlCheckAll))),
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

const STATES: [(&str, State, Label); 18] = [
    ("updates-never", NEVER, Label::ValueDownload),
    ("updates-checking", CHECKING, Label::ValueDownload),
    ("updates-found", page(Known::Newer, Known::Checking, Known::Checking, Known::Checking), Label::ValueOff),
    ("updates-newer", NEWER, Label::ValueOff),
    (
        "updates-downloading",
        page(Known::Downloading, Known::Checking, Known::Checking, Known::Checking),
        Label::ValueDownload,
    ),
    ("updates-downloading-checked", State { own: Known::Downloading, ..CURRENT }, Label::ValueDownload),
    ("updates-current", CURRENT, Label::ValueDownload),
    (
        "updates-current-old",
        State { is_old: true, ..page(Known::Checked, Known::Checked, Known::Checked, Known::Checked) },
        Label::ValueOff,
    ),
    ("updates-outdated", State { list: Known::Outdated, ..CURRENT }, Label::ValueDownload),
    (
        "updates-outdated-old",
        State { is_old: true, ..page(Known::Checked, Known::Outdated, Known::Checked, Known::Checked) },
        Label::ValueDownload,
    ),
    ("updates-failed", failed(Label::ErrorNoWifi), Label::ValueDownload),
    ("updates-failed-long", failed(Label::ErrorSiteAnswered), Label::ValueDownload),
    (
        "updates-homebrew-failed",
        State { list: Known::Failed(Label::ErrorSiteAnswered), ..CURRENT },
        Label::ValueDownload,
    ),
    ("updates-games-failed", State { games: Known::Failed(Label::ErrorSiteAnswered), ..CURRENT }, Label::ValueDownload),
    (
        "updates-download-failed",
        State { own: Known::NotDownloaded(Label::ErrorConnectionClosed), ..CURRENT },
        Label::ValueDownload,
    ),
    (
        "updates-mismatch",
        State { own: Known::NotDownloaded(Label::ErrorReleaseMismatch), ..CURRENT },
        Label::ValueDownload,
    ),
    (
        "updates-withdrawn",
        State { own: Known::NotDownloaded(Label::ErrorSiteAnswered), ..CURRENT },
        Label::ValueDownload,
    ),
    ("updates-ready", READY, Label::ValueDownload),
];

/// A check without Wi-Fi: a warning, with its cause.
fn failed_offline() -> JobDetail {
    let words = [Line::new(capital(Label::ErrorNoWifi), Tone::Warn)];
    ended(Kind::Check, &fill(Label::JobCheckApp, &[]), 1.0, (&text(Label::JobFailed), Tone::Warn), &words)
}

fn outdated_list_top(head: Label, action: Label, items: &[(&str, &str)], more: usize) -> TopScreen {
    let at = CURRENT.moment();
    let mut rows = vec![fact(head, fill(Label::ValueCheckedAt, &[&at]), Tone::Plain)];
    for (name, change) in items {
        rows.push(Fact { label: own(name), value: own(change), tone: Tone::Good, mark: None });
    }
    if more > 0 {
        rows.push(Fact {
            label: fill(Label::HomeAndMore, &[&more.to_string()]),
            value: String::new(),
            tone: Tone::Muted,
            mark: None,
        });
    }
    let body = Top::Readings(Readings { title: text(Label::HeadUpdates), rows });
    let hints = vec![
        Hint::new(vec![Key::A], text(action)),
        Hint::new(vec![Key::X], text(Label::ControlCheckAll)),
        Hint::new(vec![Key::B], text(Label::ControlBack)),
    ];
    TopScreen { hints, ..top(body, &[]) }
}

fn cores_quiet_top(state: State) -> TopScreen {
    let body = Top::Readings(Readings { title: text(Label::HeadUpdates), rows: facts(state) });
    let hints =
        vec![Hint::new(vec![Key::X], text(Label::ControlCheckAll)), Hint::new(vec![Key::B], text(Label::ControlBack))];
    TopScreen { hints, ..top(body, &[]) }
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let (at_start, from_row) = (ask(false), ask(true));
    let open = || TopScreen { hints: vec![Hint::new(vec![Key::A], text(Label::ControlOpen))], ..system_top() };
    let ask_top = TopScreen { hints: asked_hints(&from_row), ..page_top(READY) };
    let last = dates::with(&format!("{{2026-11-25}}, {CHECKED}"));
    let mut all = vec![
        ("home-update-ask", TopScreen { hints: asked_hints(&at_start), ..home_top() }),
        ("update-ask-row", ask_top),
        ("update-download", home::busy_top()),
        ("update-ready", home_top()),
        ("update-ready-options", choosing(home_top())),
        ("update-check-offline", home_top()),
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
    let three =
        [("Anvil Backup", "2.3.0 → 2.4.1"), ("Gearbox Saves", "1.8.0 → 2.0.0"), ("Moth Radio", "0.8.2 → 0.9.0")];
    let eight = [
        ("Anvil Backup", "2.3.0 → 2.4.1"),
        ("Compass", "1.0.0 → 1.1.0"),
        ("Ember Player", "5.0.0 → 5.0.2"),
        ("Gearbox Saves", "1.8.0 → 2.0.0"),
        ("Harbor Sync", "3.0.0 → 3.1.2"),
        ("Lantern Note", "0.9.0 → 1.0.0"),
        ("Moth Radio", "0.8.2 → 0.9.0"),
        ("Paper Comet", "1.1.0 → 1.1.3"),
    ];
    all.push(("updates-homebrew-outdated", outdated_list_top(Label::FactHomebrew, Label::ControlOpen, &three, 0)));
    all.push(("updates-homebrew-outdated-many", outdated_list_top(Label::FactHomebrew, Label::ControlOpen, &eight, 4)));
    let cores = [("Gambatte", "v1–v2 → v3 · 2 games"), ("Snes9x 2010", "v1 → v4 · 1 game")];
    all.push(("updates-cores-outdated", outdated_list_top(Label::FactCores, Label::ControlUpdate, &cores, 0)));
    all.push(("updates-cores-updating", cores_quiet_top(State { cores: Known::Updating, ..CURRENT })));
    all.push(("updates-cores-unavailable", cores_quiet_top(State { cores: Known::Unavailable, ..CURRENT })));
    all.extend(STATES.iter().map(|(name, state, _)| (*name, page_top(*state))));
    all
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let ready_page = page_bottom(READY, Label::ValueDownload, BOTH, 0, None);
    let mut all = vec![
        ("home-update-ask", BottomScreen { prompt: Some(ask(false).into()), ..home::bottom() }),
        ("update-ask-row", BottomScreen { prompt: Some(ask(true).into()), ..ready_page }),
        ("update-download", lone(downloading())),
        ("update-ready", found()),
        ("update-ready-options", options(&name(), [false, false, false, false, true, false])),
        ("update-check-offline", lone(failed_offline())),
        ("updates-system", system_menu(false)),
        ("update-system", system_menu(true)),
        ("updates-choice", page_bottom(CURRENT, Label::ValueDownload, BOTH, 4, None)),
        ("updates-choice-list", page_bottom(CURRENT, Label::ValueDownload, BOTH, 4, Some(choice_picker()))),
        ("updates-choice-install", page_bottom(CURRENT, Label::ValueInstall, BOTH, 4, None)),
        ("updates-homebrew", page_bottom(CURRENT, Label::ValueInstall, BOTH, 5, None)),
        ("updates-homebrew-off", page_bottom(CURRENT, Label::ValueDownload, [false, true], 5, None)),
        ("updates-homebrew-never", page_bottom(NEVER, Label::ValueDownload, BOTH, 5, None)),
        ("updates-games", page_bottom(CURRENT, Label::ValueDownload, BOTH, 6, None)),
        ("updates-games-off", page_bottom(CURRENT, Label::ValueDownload, [true, false], 6, None)),
        ("updates-games-never", page_bottom(NEVER, Label::ValueDownload, BOTH, 6, None)),
    ];
    let outdated = State { list: Known::Outdated, ..CURRENT };
    let cores_page = |cores| page_bottom(State { cores, ..CURRENT }, Label::ValueDownload, BOTH, 3, None);
    all.extend([
        ("updates-homebrew-outdated", page_bottom(outdated, Label::ValueDownload, BOTH, 1, None)),
        ("updates-homebrew-outdated-many", page_bottom(outdated, Label::ValueDownload, BOTH, 1, None)),
        ("updates-cores-outdated", cores_page(Known::Outdated)),
        ("updates-cores-updating", cores_page(Known::Updating)),
        ("updates-cores-unavailable", cores_page(Known::Unavailable)),
    ]);
    all.extend(STATES.iter().map(|(name, state, choice)| (*name, page_bottom(*state, *choice, BOTH, 0, None))));
    all
}

/// The notices of a check, here and on Home.
pub fn noted() -> Vec<(&'static str, Noted)> {
    let on_page = |state: State, text: String, tone: Tone| Noted {
        top: page_top(state),
        bottom: page_bottom(state, Label::ValueDownload, BOTH, 0, None),
        text,
        tone,
    };
    let found = || fill(Label::ToastUpdateFound, &[VERSION]);
    let arriving = page(Known::Downloading, Known::Checking, Known::Checking, Known::Checking);
    let failed_check = fill(Label::ToastNotChecked, &[NAME, &cause(Label::ErrorSiteAnswered)]);
    let lost = Label::ErrorConnectionClosed;
    let broken = State { own: Known::NotDownloaded(lost), ..CURRENT };
    let failed_download = fill(Label::ToastUpdateNotDownloaded, &[VERSION, &text(lost)]);
    let elsewhere = Noted { top: home::busy_top(), bottom: lone(downloading()), text: found(), tone: Tone::Plain };
    vec![
        ("updates-failed-toast", on_page(failed(Label::ErrorSiteAnswered), failed_check, Tone::Warn)),
        ("updates-found-toast", on_page(arriving, found(), Tone::Plain)),
        ("updates-download-failed-toast", on_page(broken, failed_download, Tone::Bad)),
        ("home-update-found-toast", elsewhere),
    ]
}
