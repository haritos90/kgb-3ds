//! System's sweeps: tickets and mods folders of titles installed nowhere.

mod mods;
#[cfg(test)]
mod tests;
mod tickets;

use server::failure::Failure;
use server::titles::unused::{Share, Unused};
use server::undo;
use ui::Label;
use ui::model::{Bottom, Command, Key, Line, List, Menu, MenuRow, Opens, Prompt, Tone};
use ui::screens::MENU_WINDOW;

pub use self::mods::Mods;
pub use self::tickets::Tickets;
use super::State;
use crate::app::App;
use crate::language;
use crate::nav::{Ask, Control, Keys};

/// A sweep's questions, in order.
pub enum Sweep {
    /// Unused tickets; purchases are asked about next.
    Tickets { plain: Vec<Unused>, purchases: Vec<Unused>, share: Share },
    /// The purchases among them, asked about apart.
    Purchases { plain: Vec<Unused>, purchases: Vec<Unused> },
    /// Mods folders of games installed nowhere; `keeps` promises Undo.
    Mods { folders: Vec<String>, summary: String, keeps: bool },
}

impl Sweep {
    pub fn prompt(&self) -> Prompt {
        match self {
            Sweep::Tickets { plain, purchases, share } => tickets::first_prompt(plain, purchases, *share),
            Sweep::Purchases { plain, purchases } => tickets::purchases_prompt(plain, purchases),
            Sweep::Mods { folders, summary, keeps } => mods::prompt(folders.len(), summary, *keeps),
        }
    }
}

impl State {
    /// After a sweep's question: the next question, or the job.
    pub fn confirm_sweep(&mut self, app: &App, sweep: Sweep) -> Option<Ask> {
        match sweep {
            Sweep::Tickets { plain, purchases, .. } if !purchases.is_empty() => {
                return Some(Ask::Sweep(Sweep::Purchases { plain, purchases }));
            }
            Sweep::Tickets { plain, .. } => self.tickets.remove(app, plain),
            Sweep::Purchases { plain, purchases } => self.tickets.remove(app, [plain, purchases].concat()),
            Sweep::Mods { folders, keeps, .. } => self.mods.remove(app, folders, keeps),
        }
        None
    }

    /// Removes the unused `tickets` as an Activity job.
    pub fn remove_tickets(&mut self, app: &App, tickets: Vec<Unused>) {
        self.tickets.remove(app, tickets);
    }
}

/// What each sweep page offers below.
fn controls(can_remove: bool) -> Vec<Control> {
    let remove = can_remove.then_some(Control::named(&[Key::A], Label::ControlRemove));
    let scroll = Control::named(&[Key::Up, Key::Down], Label::ControlScroll);
    remove.into_iter().chain([scroll, Control::named(&[Key::B], Label::ControlBack)]).collect()
}

/// Why a sweep may not start; `needs_undo` wants the space.
fn refusal(app: &App, is_running: bool, needs_undo: bool) -> Option<Failure> {
    if is_running {
        Some(Failure::AlreadyRunning)
    } else if app.state.is_changing_titles() {
        Some(Failure::TransfersRunning)
    } else {
        (needs_undo && undo::limit_now(&app.state) == 0).then_some(Failure::UndoNeeded)
    }
}

/// A dimmed row: the list is empty, or why unread.
fn quiet(name: String) -> MenuRow {
    MenuRow {
        name,
        value: String::new(),
        note: String::new(),
        tone: Tone::Muted,
        opens: Opens::Nothing,
        is_enabled: false,
    }
}

/// One listed item; it opens nothing.
fn item(name: String, value: String, is_enabled: bool) -> MenuRow {
    MenuRow { name, value, note: String::new(), tone: Tone::Muted, opens: Opens::Nothing, is_enabled }
}

/// Up and Down scroll a row; a drag scrolls freely.
fn scrolled(offset: i32, keys: &Keys, total: usize) -> i32 {
    MENU_WINDOW.clamp(keys.scroll.unwrap_or(offset) + keys.up_down * MENU_WINDOW.pitch, total)
}

/// A sweep's list, scrolled `offset` pixels; no row is chosen.
fn page(title: Label, note: String, rows: Vec<MenuRow>, offset: i32) -> Bottom {
    let total = rows.len();
    let offset = MENU_WINDOW.clamp(offset, total);
    let touched = MENU_WINDOW.touched(offset, total);
    let first = touched.start;
    let rows = rows.into_iter().skip(first).take(touched.len()).collect();
    Bottom::Menu(Menu {
        title: language::string(title),
        note,
        has_back: true,
        rows: List { rows, cursor: None, first, total },
        shift: MENU_WINDOW.shift(offset),
        actions: Vec::new(),
        header: None,
        picker: None,
    })
}

/// A sweep's question; B keeps everything.
fn question(title: Label, name: String, lines: Vec<Line>, alternative: Option<Command>) -> Prompt {
    Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: language::string(title),
        name,
        lines,
        cancel: Command::new(Key::B, language::string(Label::ButtonKeep)),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative,
        icon: None,
        confirm: Some(Command::new(Key::A, language::string(Label::ButtonRemove))),
        is_dangerous: true,
        hint: String::new(),
    }
}
