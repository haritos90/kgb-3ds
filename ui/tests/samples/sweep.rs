//! System's sweeps: unused tickets and mods, their questions and results.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Choice, Command, Hint, Key, Kind, Line, List, Menu, MenuRow, Opens, Prompt, Tab, Tone,
    TopScreen,
};

use super::lists::{MONSTER, activity, detail, job_row, marked, named, title_panel, titles_bottom};
use super::picture::Noted;
use super::title_pages::{group, properties_top};
use super::{art, fill, language, own, system_top, text};

/// Leftovers of removed games: title, part.
const OTHERS: [(&str, Label); 3] = [
    ("0004000000055D00", Label::FilesPartBase),
    ("0004000E00055D00", Label::FilesPartUpdate),
    ("0004008C00055D00", Label::FilesPartDlc),
];
const BOUGHT: [(&str, Label); 1] = [("0004000000194F00", Label::FilesPartBase)];
const UNREADABLE: [(&str, Label); 1] = [("0004000E00030800", Label::FilesPartUpdate)];
/// Mods of games installed nowhere: folder, size.
const MODS: [(&str, &str); 3] =
    [("0004000000055D00", "1.1 MB"), ("0004000000194F00", "212.4 MB"), ("0004000000030800", "31.6 MB")];

fn counted(label: Label, n: usize) -> String {
    language().locale().counted(label, n)
}

fn item(name: &str, value: String, is_enabled: bool) -> MenuRow {
    MenuRow { name: own(name), value, note: String::new(), tone: Tone::Muted, opens: Opens::Nothing, is_enabled }
}

/// A heading, then its tickets.
fn group_rows(heading: Label, tickets: &[(&str, Label)], is_enabled: bool) -> Vec<MenuRow> {
    let rows = tickets.iter().map(|(title, part)| item(title, text(*part), is_enabled));
    std::iter::once(MenuRow::heading(text(heading), tickets.len().to_string())).chain(rows).collect()
}

/// A sweep page from row `first`; none is chosen.
fn page(title: Label, note: String, rows: Vec<MenuRow>, first: usize) -> BottomScreen {
    let total = rows.len();
    let rows = rows.into_iter().skip(first).take(6).collect();
    let menu = Menu {
        title: text(title),
        note,
        has_back: true,
        rows: List { rows, cursor: None, first, total },
        shift: 0,
        actions: Vec::new(),
        header: None,
        picker: None,
    };
    BottomScreen { tab: Tab::System, body: Bottom::Menu(menu), prompt: None, flow: None, held: None }
}

fn tickets(first: usize) -> BottomScreen {
    let rows = [
        group_rows(Label::GroupOtherTickets, &OTHERS, true),
        group_rows(Label::GroupPurchases, &BOUGHT, true),
        group_rows(Label::GroupUnreadable, &UNREADABLE, false),
    ];
    page(Label::HeadUnusedTickets, counted(Label::PromptTicketsCount, 4), rows.concat(), first)
}

/// Past the copies' room: `now` of the four go now.
fn tickets_waiting(now: &str) -> BottomScreen {
    let mut screen = tickets(0);
    if let Bottom::Menu(menu) = &mut screen.body {
        menu.note = fill(Label::PromptTicketsNow, &[now, "4"]);
    }
    screen
}

/// After the removal: only the unreadable ticket is left.
fn tickets_after() -> BottomScreen {
    let rows = group_rows(Label::GroupUnreadable, &UNREADABLE, false);
    page(Label::HeadUnusedTickets, String::new(), rows, 0)
}

fn mods() -> BottomScreen {
    let rows = MODS.iter().map(|(name, size)| item(name, own(size), true)).collect();
    let note = fill(Label::FilesSummary, &[&counted(Label::CountFolders, 3), "245.1 MB"]);
    page(Label::HeadUnusedMods, note, rows, 0)
}

fn mods_after() -> BottomScreen {
    let quiet = MenuRow { is_enabled: false, ..item(&text(Label::EmptyNoUnusedMods), String::new(), false) };
    page(Label::HeadUnusedMods, String::new(), vec![quiet], 0)
}

/// A sweep's question: Y removes, B keeps.
fn question(title: Label, name: String, lines: Vec<Line>) -> Prompt {
    Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: text(title),
        name,
        lines,
        cancel: Command::new(Key::B, text(Label::ButtonKeep)),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: None,
        confirm: Some(Command::new(Key::Y, text(Label::ButtonRemove))),
        is_dangerous: true,
        hint: String::new(),
    }
}

fn asked(screen: BottomScreen, prompt: Prompt) -> BottomScreen {
    BottomScreen { prompt: Some(prompt.into()), ..screen }
}

fn ask_tickets() -> BottomScreen {
    let lines = vec![
        Line::new(text(Label::PromptTicketsElsewhere), Tone::Warn),
        Line::new(text(Label::PromptTicketsUndo), Tone::Muted),
    ];
    let base = question(Label::PromptUnusedTickets, counted(Label::PromptTicketsCount, 4), lines);
    asked(tickets(0), Prompt { hint: counted(Label::PromptPurchasesNext, 1), ..base })
}

/// The question when one sweep cannot take them all.
fn ask_tickets_waiting() -> BottomScreen {
    let lines = vec![
        Line::new(text(Label::PromptTicketsElsewhere), Tone::Warn),
        Line::new(text(Label::PromptTicketsUndo), Tone::Muted),
        Line::new(counted(Label::PromptPurchasesNext, 1), Tone::Muted),
    ];
    let base = question(Label::PromptUnusedTickets, fill(Label::PromptTicketsNow, &["3", "4"]), lines);
    asked(tickets_waiting("3"), Prompt { hint: fill(Label::PromptTicketsLater, &["1"]), ..base })
}

fn ask_purchases() -> BottomScreen {
    let lines = vec![
        Line::new(text(Label::PromptPurchasesNeeded), Tone::Bad),
        Line::new(text(Label::PromptTicketsUndo), Tone::Muted),
    ];
    let base = question(Label::PromptRemovePurchases, counted(Label::PromptPurchasesCount, 1), lines);
    let prompt = Prompt {
        alternative: Some(Command::new(Key::X, text(Label::ButtonKeepThem))),
        hint: fill(Label::PromptOthersGo, &[&counted(Label::PromptTicketsCount, 3)]),
        cancel: Command::new(Key::B, text(Label::ButtonCancel)),
        ..base
    };
    asked(tickets(0), prompt)
}

fn ask_mods(keeps: bool) -> BottomScreen {
    let undo = if keeps {
        Line::new(counted(Label::PromptModsUndo, 3), Tone::Muted)
    } else {
        Line::new(counted(Label::PromptModsForever, 3), Tone::Bad)
    };
    let lines = vec![Line::new(text(Label::PromptModsCardOut), Tone::Warn), undo];
    let name = fill(Label::FilesSummary, &[&counted(Label::CountFolders, 3), "245.1 MB"]);
    asked(mods(), question(Label::PromptUnusedMods, name, lines))
}

/// Forgetting a sweep's undo entry: its ticket goes for good.
fn forget_tickets() -> BottomScreen {
    let lines = vec![
        Line::new(fill(Label::PromptFrees, &["848 B"]), Tone::Muted),
        Line::new(counted(Label::PromptTicketsLost, 1), Tone::Bad),
    ];
    let prompt = Prompt {
        confirm: Some(Command::new(Key::Y, text(Label::ButtonDelete))),
        ..question(Label::PromptDeleteTitle, own("0004000000194F00.tik"), lines)
    };
    let job = named(Label::JobDelete, &text(Label::JobUnusedTickets));
    asked(super::activity::options(&job, [false, false, true, true, false, false], false), prompt)
}

/// A sweep page whose list did not read, and why.
fn tickets_unlisted() -> BottomScreen {
    let quiet = MenuRow { is_enabled: false, ..item(&text(Label::EmptyNoSdTitles), String::new(), false) };
    page(Label::HeadUnusedTickets, String::new(), vec![quiet], 0)
}

fn choice(label: &str, value: &str, is_on: bool) -> Choice {
    Choice { label: own(label), value: own(value), tone: Tone::Plain, is_on, is_enabled: true, key: None }
}

/// Uninstalling a game whose mods folder is on the card.
fn uninstall_with_mods() -> BottomScreen {
    let choices = vec![
        choice(&text(Label::UninstallBaseWithSaves), "2.7 GB", true),
        choice(&text(Label::FilesPartUpdate), "48.3 MB", false),
        choice(&text(Label::UninstallMods), "1.1 MB", false),
    ];
    let prompt = Prompt {
        name: own(MONSTER),
        choices,
        alternative: Some(Command::new(Key::Select, text(Label::ButtonSelect))),
        icon: Some(art(48, 0)),
        cancel: Command::new(Key::B, text(Label::ButtonKeep)),
        confirm: Some(Command::new(Key::Y, text(Label::ButtonUninstall))),
        ..question(Label::UninstallTitle, String::new(), Vec::new())
    };
    asked(titles_bottom(title_panel(Some(detail(MONSTER)))), prompt)
}

/// The System menu with the two sweeps, Unused tickets chosen.
fn system_menu() -> BottomScreen {
    let row = |name: Label, value: &str, tone: Tone, opens: Opens| MenuRow {
        name: text(name),
        value: own(value),
        note: String::new(),
        tone,
        opens,
        is_enabled: true,
    };
    let rows = vec![
        row(Label::MenuReleaseNotes, "", Tone::Muted, Opens::Page),
        row(Label::MenuPending, "0", Tone::Muted, Opens::Nothing),
        row(Label::MenuUnusedTickets, "4", Tone::Muted, Opens::Page),
        row(Label::MenuUnusedMods, "3", Tone::Muted, Opens::Page),
        row(Label::MenuReboot, "", Tone::Muted, Opens::Nothing),
        row(Label::MenuPowerOff, "", Tone::Muted, Opens::Nothing),
    ];
    let menu = Menu {
        title: text(Label::HeadSystem),
        note: format!("{} 0.3.0", ui::lang::app::NAME),
        has_back: false,
        rows: List { rows, cursor: Some(2), first: 2, total: 8 },
        shift: 0,
        actions: Vec::new(),
        header: None,
        picker: None,
    };
    BottomScreen { tab: Tab::System, body: Bottom::Menu(menu), prompt: None, flow: None, held: None }
}

/// The System panels above a sweep page, with its keys.
fn sweep_top(keys: &[(Key, Label)]) -> TopScreen {
    let hints = keys.iter().map(|(key, label)| Hint::new(vec![*key], text(*label))).collect();
    TopScreen { hints, ..system_top() }
}

/// Activity's Done list: the sweep, which Undo brings back.
fn done(subject: Label) -> TopScreen {
    let row = marked(job_row(Kind::Delete, &named(Label::JobDelete, &text(subject)), 1.0, 1.0, "OK"), "", Tone::Good);
    let lines = super::activity::finished(vec![row]);
    let rows = List { cursor: Some(1), total: lines.len(), rows: lines, first: 0 };
    activity(ui::model::JobList {
        summary: String::new(),
        when_done: String::new(),
        empty: text(Label::EmptyNoActivity),
        rows,
    })
}

/// A game's package facts, its mods folder last.
fn properties() -> TopScreen {
    let fact = |label: Label, value: &str| ui::model::Pair::new(text(label), value);
    let package = vec![
        fact(Label::FactSize, "2.8 GB"),
        fact(Label::FactStorage, "SD card"),
        fact(Label::FilesPartBase, "2.7 GB"),
        fact(Label::FilesPartUpdate, "1.2.0 · 48.3 MB"),
        fact(Label::FactContents, "3"),
        fact(Label::FactTickets, "2"),
        fact(Label::FactMods, "1.1 MB"),
    ];
    properties_top(&[group(Label::GroupPackage, package)], 0)
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let page = [(Key::A, Label::ControlRemove), (Key::B, Label::ControlBack)];
    let asked = [(Key::B, Label::ButtonKeep)];
    let purchases = [(Key::B, Label::ButtonCancel)];
    vec![
        ("sweep-system", sweep_top(&[(Key::A, Label::ControlOpen)])),
        ("sweep-tickets", sweep_top(&page)),
        ("sweep-tickets-ask", sweep_top(&asked)),
        ("sweep-tickets-ask-purchases", sweep_top(&purchases)),
        ("sweep-tickets-waiting", sweep_top(&page)),
        ("sweep-tickets-ask-waiting", sweep_top(&asked)),
        ("sweep-tickets-done", done(Label::JobUnusedTickets)),
        ("sweep-tickets-unlisted", sweep_top(&[(Key::B, Label::ControlBack)])),
        ("sweep-tickets-forget", sweep_top(&asked)),
        ("sweep-mods", sweep_top(&page)),
        ("sweep-mods-ask", sweep_top(&asked)),
        ("sweep-mods-done", done(Label::JobUnusedMods)),
        ("sweep-properties-mods", properties()),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("sweep-system", system_menu()),
        ("sweep-tickets", tickets(0)),
        ("sweep-tickets-end", tickets(4)),
        ("sweep-tickets-ask", ask_tickets()),
        ("sweep-tickets-ask-purchases", ask_purchases()),
        ("sweep-tickets-waiting", tickets_waiting("3")),
        ("sweep-tickets-ask-waiting", ask_tickets_waiting()),
        ("sweep-tickets-done", tickets_after()),
        ("sweep-tickets-unlisted", tickets_unlisted()),
        ("sweep-tickets-forget", forget_tickets()),
        ("sweep-mods", mods()),
        ("sweep-mods-ask", ask_mods(true)),
        ("sweep-mods-ask-forever", ask_mods(false)),
        ("sweep-mods-done", mods_after()),
        ("titles-panel-uninstall-mods", uninstall_with_mods()),
    ]
}

/// The refusal without the undo space; a ticket left unreadable.
pub fn noted() -> Vec<(&'static str, Noted)> {
    let said = |text: String, tone: Tone| Noted { top: sweep_top(&[]), bottom: tickets(0), text, tone };
    let off = fill(Label::ToastNotStarted, &[&text(Label::ErrorUndoNeeded)]);
    let kept = fill(Label::ToastTicketsKept, &[&counted(Label::PromptTicketsCount, 1)]);
    let in_use = fill(Label::ToastTicketsInUse, &[&counted(Label::PromptTicketsCount, 2)]);
    let full = fill(Label::ToastNotStarted, &[&text(Label::ErrorTicketCopiesFull)]);
    let later = fill(Label::ToastTicketsLater, &[&counted(Label::PromptTicketsCount, 1)]);
    vec![
        ("sweep-tickets-refused", said(off, Tone::Bad)),
        ("sweep-tickets-full", Noted { bottom: tickets_waiting("0"), ..said(full, Tone::Bad) }),
        ("sweep-tickets-later", said(later, Tone::Warn)),
        ("sweep-tickets-kept", said(kept, Tone::Warn)),
        ("sweep-tickets-in-use", said(in_use, Tone::Warn)),
    ]
}
