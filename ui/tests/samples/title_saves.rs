//! A game's save data page, its backups, the restore prompt.

use server::time::{self, TimeFormat};
use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Command, Fact, Focus, Hint, Key, Line, List, Menu, MenuRow, Opens, Prompt, Tab, Tone,
    TopScreen,
};

use super::lists::{MONSTER, NAMES, detail, focused, title_list, title_panel, title_rows, titles_bottom};
use super::title_menus::row;
use super::{LONG_TITLE, art, dates, own, text};

/// Shown while a value is read.
const PENDING: &str = "…";
/// The backups' days, newest first, and their sizes.
const BACKUPS: [(&str, u64, &str); 6] = [
    ("2026-11-29", 8 * 3600 + 1800, "512 KB"),
    ("2026-11-28", 22 * 3600 + 15 * 60, "512 KB"),
    ("2026-11-20", 19 * 3600, "498 KB"),
    ("2026-11-02", 7 * 3600 + 5 * 60, "498 KB"),
    ("2026-10-31", 23 * 3600 + 59 * 60 + 59, "1.2 MB"),
    ("2026-09-14", 12 * 3600, "128 KB"),
];

/// A save page's menu over `rows`, under `note`.
fn page(title: &str, note: Label, rows: Vec<MenuRow>, cursor: usize) -> BottomScreen {
    let menu = Menu {
        title: own(title),
        note: text(note),
        has_back: true,
        rows: List { total: rows.len(), rows, cursor: Some(cursor), first: 0 },
        shift: 0,
        actions: Vec::new(),
        header: None,
        picker: None,
    };
    BottomScreen { tab: Tab::Titles, body: Bottom::Menu(menu), prompt: None, flow: None, held: None }
}

/// The Save data page; `idle` while no job runs.
fn save_data(title: &str, idle: bool, count: &str) -> BottomScreen {
    let has_backups = count != "0" && count != PENDING;
    let rows = vec![
        row(Label::SaveBackUp, if idle { "" } else { PENDING }, Tone::Muted, false, idle),
        row(Label::SaveRestore, count, Tone::Muted, true, idle && has_backups),
        row(Label::TitleShowInFiles, "", Tone::Plain, true, true),
    ];
    page(title, Label::HeadSaveData, rows, 0)
}

/// A backup's day and time, as the settings write them.
fn made(day: &str, seconds: u64, clock: TimeFormat) -> String {
    let moment = time::parse_day(day).unwrap_or_default() + seconds;
    super::fill(Label::TimeMomentTight, &[&dates::full(day), &dates::clock(moment, clock)])
}

/// The backups to restore from, newest first.
fn backups(title: &str, clock: TimeFormat, cursor: usize) -> BottomScreen {
    let line = |(day, seconds, size): &(&str, u64, &str)| MenuRow {
        name: made(day, *seconds, clock),
        value: own(size),
        note: String::new(),
        tone: Tone::Muted,
        opens: Opens::Nothing,
        is_enabled: true,
    };
    page(title, Label::HeadBackups, BACKUPS.iter().map(line).collect(), cursor)
}

/// Asked before the backup replaces the save.
fn restore(clock: TimeFormat) -> BottomScreen {
    let (day, seconds, size) = BACKUPS[1];
    let fact = |label, value: String| Fact { label: text(label), value, tone: Tone::Plain, mark: None };
    let prompt = Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: text(Label::PromptRestoreTitle),
        name: own(MONSTER),
        lines: vec![
            Line::new(text(Label::PromptRestoreReplaces), Tone::Warn),
            Line::new(text(Label::PromptRestoreKept), Tone::Muted),
        ],
        cancel: Command::new(Key::B, text(Label::ButtonKeep)),
        facts: vec![fact(Label::FactBackup, made(day, seconds, clock)), fact(Label::FactSize, own(size))],
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: Some(art(48, 0)),
        confirm: Some(Command::new(Key::Y, text(Label::ButtonRestore))),
        is_dangerous: true,
        hint: String::new(),
    };
    BottomScreen { prompt: Some(prompt.into()), ..titles_bottom(title_panel(Some(detail(MONSTER)))) }
}

/// The list while the restore prompt asks.
fn asked() -> TopScreen {
    let hints = vec![Hint::new(vec![Key::B], text(Label::ButtonKeep))];
    focused(TopScreen { hints, ..title_list(title_rows(&NAMES, true), "21.4 GB", Some(5)) }, Focus::Item)
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![("titles-list-restore", asked())]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("titles-save-data", save_data(MONSTER, true, "6")),
        ("titles-save-data-busy", save_data(MONSTER, false, "6")),
        ("titles-save-data-none", save_data(LONG_TITLE, true, "0")),
        ("titles-save-data-reading", save_data(MONSTER, true, PENDING)),
        ("titles-backups", backups(MONSTER, TimeFormat::TwentyFourHour, 0)),
        ("titles-backups-widest", backups(LONG_TITLE, TimeFormat::TwelveHourSeconds, 4)),
        ("titles-panel-restore", restore(TimeFormat::TwentyFourHour)),
        ("titles-panel-restore-widest", restore(TimeFormat::TwelveHourSeconds)),
    ]
}
