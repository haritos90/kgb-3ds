//! Titles and Activity with their lists on the top screen.

use ui::lang::Label;
use ui::model::Binding;
use ui::model::controls::{activity, titles};
use ui::model::{
    Action, Badge, Bottom, BottomScreen, Choice, Command, Counts, Focus, JobDetail, JobList, JobPanel, JobRow, Key,
    Kind, Line, List, Part, Prompt, Tab, TitleDetail, TitleFilter, TitleLine, TitleList, TitlePanel, TitleRow, Tone,
    Top, TopScreen, WhenDone,
};
use ui::screens::{list_icon, title_chips_rest, title_pills_rest};

use super::title_table::game;
use super::{GB, LONG_FILE, LONG_TITLE, MB, art, fill, history, language, own, status, text};

/// Games in the middle of their section, by name.
pub(super) const NAMES: [(&str, &str); 8] = [
    ("Island Villa: New Day", "1.4 GB"),
    ("Ember Crest Fates", "3.1 GB"),
    ("Cloud Archer: Rising", "1.9 GB"),
    ("Puffy: Planet Rover", "1.2 GB"),
    ("Keeper's Manor 2", "1.6 GB"),
    ("Quarry Hunters 4 Ultimate", "2.7 GB"),
    ("Skyglider Resort", "512.0 MB"),
    ("Super Jumper 3D Land", "1.0 GB"),
];
pub(super) const MONSTER: &str = "Quarry Hunters 4 Ultimate";
/// Names that wrap, and one that is cut.
pub(super) const FULL_NAME: &str = "Island Villa: New Day - Welcome Pack";
pub(super) const FULL_NAME_WIDEST: &str = "Quarry Hunters 4 Ultimate: the Complete Hunter's Edition with every update and all downloadable content packs ever released";
/// A game with neither update nor DLC.
pub(super) const SKYGLIDER: &str = "Skyglider Resort";
/// Titles and the five section lines.
const LISTED: usize = 84;
const LINES: usize = LISTED + 5;
/// Titles each filter shows: all, 3DS, DS, GBA, system, homebrew.
pub(super) const COUNTS: [usize; 7] = [LISTED, 54, 15, 1, 0, 5, 9];
const THEME: &str = "Sleeping Giants Valley Theme by Example__Maker (10020).7z";

/// Where the app rests the strip's pills under `filter`.
pub(super) fn pills_at(filter: TitleFilter, counts: &[usize; TitleFilter::ALL.len()]) -> i32 {
    title_pills_rest(language().locale(), counts, filter, "", 0)
}

pub(super) fn lone(body: Top) -> TopScreen {
    TopScreen { status: status(), body, hints: Vec::new(), has_tabs: true, screenshot: None, held: None }
}

/// Activity's list.
pub(super) fn activity(body: JobList) -> TopScreen {
    lone(Top::Jobs(body))
}

/// A game's row: its parts and region.
pub(super) fn game_row(icon: Option<usize>, name: &str, region: &str, size: &str, parts: [Part; 3]) -> TitleLine {
    let icon = icon.and_then(|hue| list_icon(&art(24, hue as u32)));
    let badge = Some(Badge::Parts(parts));
    TitleLine::Title(TitleRow { icon, name: own(name), badge, detail: own(region), tone: Tone::Muted, size: own(size) })
}

pub(super) fn title_rows(names: &[(&str, &str)], has_icons: bool) -> Vec<TitleLine> {
    // One row keeps the placeholder shown without an icon.
    let icon = |i: usize| (has_icons && i != 2).then_some(i);
    // Locked games show their region; the others are open.
    let region = |name: &str| match name {
        "Island Villa: New Day" | "Puffy: Planet Rover" => "EUR",
        "Quarry Hunters 4 Ultimate" => "USA",
        _ => "",
    };
    let parts = [Part::Whole, Part::Absent, Part::Absent];
    let row = |(i, (name, size)): (usize, &(&str, &str))| game_row(icon(i), name, region(name), size, parts);
    names.iter().enumerate().map(row).collect()
}

/// Gives each game row the next of `states`.
fn with_states(mut rows: Vec<TitleLine>, states: impl Iterator<Item = [Part; 3]>) -> Vec<TitleLine> {
    for (line, parts) in rows.iter_mut().zip(states) {
        if let TitleLine::Title(row) = line {
            row.badge = Some(Badge::Parts(parts));
        }
    }
    rows
}

/// A opens the options of a selected row; then search.
pub(super) fn actions_hint(is_selected: bool) -> Vec<ui::model::Hint> {
    let open = is_selected.then(|| ui::model::Hint::new(vec![Key::A], text(Label::ControlOptions)));
    let search = ui::model::Hint::chord(vec![Key::L, Key::R], text(Label::ControlSearch));
    open.into_iter().chain([search]).collect()
}

/// The list inside the Games section.
pub(super) fn title_list(rows: Vec<TitleLine>, summary: &str, cursor: Option<usize>) -> TopScreen {
    let total = if rows.is_empty() { 0 } else { LINES };
    let counts = if rows.is_empty() { [0; 7] } else { COUNTS };
    let body = TitleList {
        search: String::new(),
        summary: own(summary),
        empty: own("No titles"),
        filter: TitleFilter::All,
        shift: pills_at(TitleFilter::All, &counts),
        focus: Focus::None,
        counts,
        rows: List { rows, cursor, first: if total > 0 { 3 } else { 0 }, total },
    };
    TopScreen { hints: actions_hint(cursor.is_some()), ..lone(Top::Titles(body)) }
}

/// The screen with its list marked for a menu.
pub(super) fn focused(mut screen: TopScreen, focus: Focus) -> TopScreen {
    screen.body.set_focus(focus);
    // An open menu has no search chord.
    screen.hints.retain(|hint| hint.keys.as_ref() != [Key::L, Key::R]);
    screen
}

/// A job's name from its kind's label.
pub(super) fn named(label: Label, subject: &str) -> String {
    fill(label, &[subject])
}

/// A count of files and folders, as a job's subject.
pub(super) fn items(count: u32) -> String {
    language().locale().counted(Label::CountItems, count as usize)
}

/// The extract the samples show, by its archive.
fn theme() -> String {
    named(Label::JobExtract, THEME)
}

/// A row; a name with slashes is a path, split.
pub(super) fn job_row(kind: Kind, name: &str, part: f64, total: f64, note: &str) -> JobRow {
    let (done, total) = ((total * part) as u64, total as u64);
    let (folder, name) = name.rfind('/').map_or(("", name), |at| (&name[..=at], &name[at + 1..]));
    let (version, note, tone) = (String::new(), own(note), Tone::Muted);
    JobRow {
        kind,
        folder: own(folder),
        name: own(name),
        version,
        done,
        total,
        note,
        tone,
        size: super::sized(kind),
        when: String::new(),
    }
}

/// A row with its version part and status tone.
pub(super) fn marked(row: JobRow, version: &str, tone: Tone) -> JobRow {
    JobRow { version: own(version), tone, ..row }
}

fn job_list(is_done: bool, rows: Vec<JobRow>, summary: &str) -> TopScreen {
    let lines = if is_done { super::activity::finished(rows) } else { super::activity::running(rows) };
    let total = lines.len();
    let rows = List { cursor: (total > 0).then_some(1), rows: lines, first: 0, total };
    activity(JobList { summary: own(summary), when_done: String::new(), empty: text(Label::EmptyNoActivity), rows })
}

fn running() -> Vec<JobRow> {
    vec![
        marked(job_row(Kind::Install, MONSTER, 0.41, 3.4 * GB, "41% · 17:40"), "0.0.0", Tone::Muted),
        job_row(Kind::Upload, "Fist Arena 3 (USA).bin", 0.78, 512.3 * MB, "78% · 1:52"),
        job_row(Kind::Queued, "FBI.cia", 0.0, 1.9 * MB, "Next"),
    ]
}

/// Installs and file work ended: done or stopped.
fn finished() -> Vec<JobRow> {
    vec![
        marked(
            job_row(Kind::Install, &named(Label::JobInstalled, "Checkpoint"), 1.0, 2.1 * MB, "OK"),
            "3.8.0",
            Tone::Good,
        ),
        marked(job_row(Kind::Copy, &items(3), 1.0, 12.0 * MB, "OK"), "", Tone::Good),
        marked(job_row(Kind::Delete, &items(2), 0.5, 2.0, "Cancelled"), "", Tone::Muted),
        marked(job_row(Kind::Move, &items(5), 0.4, 40.0 * MB, "Cancelled"), "", Tone::Muted),
    ]
}

fn extracting() -> Vec<JobRow> {
    vec![
        job_row(Kind::Files, &theme(), 0.41, 96.0 * MB, "41% · 0:35"),
        job_row(Kind::Upload, "Dash Karts 7.cia", 0.78, 512.3 * MB, "78% · 1:52"),
        job_row(Kind::Copy, &items(3), 0.12, 40.0 * MB, "12% · 4:10"),
        job_row(Kind::Download, "Unknown size.bin", 0.0, 0.0, "Waiting"),
    ]
}

fn many_jobs() -> Vec<JobRow> {
    let more =
        (0..4).map(|i| job_row(Kind::Upload, &format!("Part {}.bin", i + 1), 0.2 * f64::from(i), 90.0 * MB, "20%"));
    running().into_iter().chain(more).collect()
}

/// A game's card: base, update and DLC whole.
pub(super) fn detail(name: &str) -> TitleDetail {
    game(name).detail()
}

fn action(binding: Binding, is_primary: bool, is_enabled: bool) -> Action {
    Action { binding, is_primary, is_enabled }
}

/// Options, Details and View; the first two need a row.
pub(super) fn title_actions(has_row: bool) -> Vec<Action> {
    vec![
        action(titles::OPTIONS, true, has_row),
        action(titles::PROPERTIES, false, has_row),
        action(titles::VIEW, false, true),
    ]
}

pub(super) fn title_panel(item: Option<TitleDetail>) -> TitlePanel {
    let actions = title_actions(item.is_some());
    let position = own(if item.is_some() { "7 of 54" } else { "" });
    TitlePanel { position, item, filter: TitleFilter::All, shift: 0, actions, is_searched: false }
}

/// The card's screen, chips rested as the app does.
pub(super) fn titles_bottom(panel: TitlePanel) -> BottomScreen {
    let panel = TitlePanel { shift: title_chips_rest(language(), panel.filter, panel.shift), ..panel };
    BottomScreen { tab: Tab::Titles, body: Bottom::TitlePanel(panel), prompt: None, flow: None, held: None }
}

fn job_detail(kind: Kind, name: &str, peer: &str, part: f64, total: f64) -> JobDetail {
    let peak = (2.1 * MB) as u32;
    JobDetail {
        kind,
        name: own(name),
        version: String::new(),
        peer: own(peer),
        note: String::new(),
        done: (total * part).ceil() as u64,
        total: total as u64,
        rate: if part >= 1.0 { 0 } else { (1.9 * MB) as u64 },
        elapsed: if part >= 1.0 { 1475 } else { 735 },
        left: (part < 1.0).then_some(1060),
        history: history(peak),
        peak,
        counts: Counts::Bytes,
        tone: Tone::Muted,
        found: 0,
        advice: Vec::new(),
    }
}

/// A delete, which counts items.
fn delete_detail() -> JobDetail {
    JobDetail {
        counts: Counts::Items,
        done: 2,
        total: 3,
        rate: 0,
        history: Vec::new(),
        peak: 0,
        ..job_detail(Kind::Delete, &items(3), "", 0.5, 3.0)
    }
}

/// An extract, half done.
fn extract_detail() -> JobDetail {
    JobDetail {
        elapsed: 24,
        left: Some(35),
        rate: (1.6 * MB) as u64,
        ..job_detail(Kind::Files, &theme(), "192.168.1.20", 0.41, 96.0 * MB)
    }
}

/// A new game installing: its version follows its name.
fn installing(detail: JobDetail) -> JobDetail {
    JobDetail { version: own("0.0.0"), ..detail }
}

/// The widest plausible facts.
fn widest_detail() -> JobDetail {
    JobDetail {
        elapsed: 35_999,
        left: Some(35_999),
        rate: (99.9 * MB) as u64,
        ..installing(job_detail(Kind::Install, MONSTER, "192.168.1.20", 0.99999, 999.9 * MB))
    }
}

fn job_panel(item: Option<JobDetail>, actions: Vec<Action>) -> BottomScreen {
    let position = own(if item.is_some() { "1 of 3" } else { "" });
    let when_done = when_done("Nothing", false, item.is_some());
    let item = item.map(Box::new);
    let body = Bottom::JobPanel(JobPanel { item, position, actions, when_done, picker: None });
    BottomScreen { tab: Tab::Activity, body, prompt: None, flow: None, held: None }
}

/// The When done control; dimmed while no job runs.
pub(super) fn when_done(value: &str, is_set: bool, is_enabled: bool) -> WhenDone {
    WhenDone { value: own(value), is_set, is_enabled }
}

/// X opens the Options of the list shown.
pub(super) fn job_options() -> Vec<Action> {
    vec![action(activity::OPTIONS, false, true)]
}

/// Kept in place, greyed, while nothing runs.
fn idle() -> Vec<Action> {
    vec![action(activity::OPTIONS, false, false)]
}

fn choice(label: &str, value: &str, tone: Tone, is_on: bool) -> Choice {
    Choice { label: own(label), value: own(value), tone, is_on, is_enabled: true, key: None }
}

fn asking(prompt: Prompt) -> BottomScreen {
    let body = Bottom::TitlePanel(title_panel(Some(detail(MONSTER))));
    BottomScreen { tab: Tab::Titles, body, prompt: Some(prompt.into()), flow: None, held: None }
}

fn prompt(title: &str, name: &str, cancel: &str, confirm: (Key, &str)) -> Prompt {
    Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: own(title),
        name: own(name),
        lines: Vec::new(),
        cancel: Command::new(Key::B, own(cancel)),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: None,
        confirm: Some(Command::new(confirm.0, own(confirm.1))),
        is_dangerous: false,
        hint: String::new(),
    }
}

fn uninstall(disabled: Option<usize>) -> BottomScreen {
    let mut choices = vec![
        choice("Game", "2.7 GB", Tone::Plain, true),
        choice("Update", "48.3 MB", Tone::Plain, false),
        choice("DLC · 12 of 14", "12.7 MB", Tone::Plain, false),
    ];
    if let Some(i) = disabled {
        choices[i].is_enabled = false;
    }
    // Tick prompts confirm with Y; A ticks.
    let base = prompt("Uninstall?", "Quarry Hunters 4 Ultimate", "Keep", (Key::Y, "Uninstall"));
    let alternative = Some(Command::new(Key::Select, own("Select")));
    asking(Prompt { choices, cursor: 0, alternative, icon: Some(art(48, 0)), is_dangerous: true, ..base })
}

fn install() -> BottomScreen {
    let base = prompt("Install 2 packages?", "Checkpoint.cia, kgb.cia", "Cancel", (Key::Y, "Install"));
    let lines =
        vec![Line::new(own("1 other item skipped:"), Tone::Muted), Line::new(own("Luma3DS v13.3.zip"), Tone::Muted)];
    let choices = vec![choice("Delete the files after install", "", Tone::Plain, false)];
    asking(Prompt { lines, choices, alternative: Some(Command::new(Key::Select, own("Select"))), ..base })
}

fn new_item() -> BottomScreen {
    let base = prompt("New", "/cias", "Cancel", (Key::Y, "Folder"));
    asking(Prompt { alternative: Some(Command::new(Key::X, own("File"))), ..base })
}

fn tagged_rows() -> Vec<TitleLine> {
    use Part::{Absent, Missing, Partial, Whole};
    let states = [[Whole, Whole, Absent], [Whole, Absent, Whole], [Whole, Absent, Absent], [Missing, Whole, Absent]];
    with_states(title_rows(&NAMES, true), states.into_iter().chain(std::iter::repeat([Whole, Whole, Partial])))
}

/// A warning update, a muted update and a muted DLC.
fn known_rows() -> Vec<TitleLine> {
    use Part::{Absent, Missing, Partial, Whole};
    let states = [[Whole, Partial, Partial], [Whole, Missing, Absent], [Whole, Absent, Missing], [Whole, Whole, Whole]];
    with_states(title_rows(&NAMES, true), states.into_iter().chain(std::iter::repeat([Whole, Absent, Absent])))
}

/// The list screens of the top screen.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let rows = |icons| title_rows(&NAMES, icons);
    let long: Vec<(&str, &str)> =
        NAMES.iter().map(|(n, size)| if *size == "2.7 GB" { (LONG_TITLE, *size) } else { (*n, *size) }).collect();
    vec![
        ("titles-list", title_list(rows(true), "21.4 GB", Some(5))),
        ("titles-list-plain", title_list(rows(false), "21.4 GB", Some(0))),
        ("titles-list-long", title_list(title_rows(&long, true), "21.4 GB", Some(5))),
        ("titles-list-last", title_list(rows(true), "21.4 GB", Some(7))),
        ("titles-list-empty", title_list(Vec::new(), "", None)),
        ("titles-list-tags", title_list(tagged_rows(), "21.4 GB", Some(5))),
        ("titles-list-known", title_list(known_rows(), "21.4 GB", Some(1))),
        ("jobs-list", job_list(false, running(), "3.5 MB/s in all")),
        ("jobs-list-done", job_list(true, finished(), "")),
        ("jobs-list-extract", job_list(false, extracting(), "3.3 MB/s in all")),
        ("jobs-list-many", job_list(false, many_jobs(), "3.5 MB/s in all")),
        ("jobs-list-empty", job_list(false, Vec::new(), "")),
    ]
}

/// The list screens of the touch screen.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let long = LONG_TITLE;
    let jobs = |kind, name, part, total| Some(job_detail(kind, name, "192.168.1.20", part, total));
    vec![
        ("titles-panel", titles_bottom(title_panel(Some(detail(MONSTER))))),
        ("titles-panel-long", titles_bottom(title_panel(Some(detail(long))))),
        ("titles-panel-full-name", titles_bottom(title_panel(Some(detail(FULL_NAME))))),
        ("titles-panel-full-name-widest", titles_bottom(title_panel(Some(detail(FULL_NAME_WIDEST))))),
        ("titles-panel-empty", titles_bottom(title_panel(None))),
        ("titles-panel-uninstall", uninstall(None)),
        ("titles-panel-uninstall-off", uninstall(Some(0))),
        ("titles-panel-install", install()),
        ("titles-panel-new", new_item()),
        ("jobs-panel", job_panel(jobs(Kind::Install, MONSTER, 0.41, 3.4 * GB).map(installing), job_options())),
        ("jobs-panel-done", job_panel(jobs(Kind::Upload, "Fist Arena 3 (USA).bin", 1.0, 512.3 * MB), job_options())),
        ("jobs-panel-long", job_panel(jobs(Kind::Hash, LONG_FILE, 0.62, 560.0 * MB), job_options())),
        ("jobs-panel-extract", job_panel(Some(extract_detail()), job_options())),
        ("jobs-panel-items", job_panel(Some(delete_detail()), job_options())),
        ("jobs-panel-widest", job_panel(Some(widest_detail()), job_options())),
        ("jobs-panel-off", job_panel(jobs(Kind::Download, "save.sav", 0.5, 0.25 * MB), idle())),
        ("jobs-panel-empty", job_panel(None, idle())),
    ]
}
