//! Unused tickets, purchases listed apart, removed as a job.

use std::io;
use std::iter;
use std::sync::Arc;

use server::failure::Failure;
use server::platform::{Fs, Titles};
use server::state::{Note, State};
use server::title_id::{self, Kind};
use server::titles::unused::{self, Removed, Share, Survey, Unused};
use server::toast::Toast;
use ui::Label;
use ui::model::{Bottom, Command, Key, Line, MenuRow, Prompt, Tone};

use super::{Sweep, controls, item, page, question, quiet, refusal, scrolled};
use crate::app::App;
use crate::language;
use crate::nav::lane::Lane;
use crate::nav::{Ask, Control, Effect, Keys};

/// A reading: the tickets, and how many one sweep takes.
pub struct Listed {
    survey: Survey,
    share: Share,
}

#[derive(Default)]
pub struct Tickets {
    /// The last reading; none until one ends.
    listed: Option<Listed>,
    /// Why the last reading failed.
    failed: Option<String>,
    reading: Lane<io::Result<Listed>>,
    removal: Lane<io::Result<Removed>>,
    /// Read again once the lanes are free.
    is_stale: bool,
    /// The page opened: the next reading logs a debug look.
    is_opened: bool,
    /// A title was installing or uninstalling at the last look.
    was_changing: bool,
    /// Pixels the list is scrolled.
    offset: i32,
}

/// Such as "Update", for a ticket's title.
fn part(title: u64) -> String {
    language::string(match Kind::of(title) {
        Kind::Update => Label::FilesPartUpdate,
        Kind::Dlc => Label::FilesPartDlc,
        _ => Label::FilesPartBase,
    })
}

/// A group's heading, then its tickets, dimmed unless `is_enabled`.
fn group(label: Label, tickets: &[Unused], is_enabled: bool) -> impl Iterator<Item = MenuRow> + '_ {
    let heading = MenuRow::heading(language::string(label), language::count(tickets.len() as u64));
    let row = move |ticket: &Unused| item(title_id::hex(ticket.title).to_string(), part(ticket.title), is_enabled);
    iter::once(heading).chain(tickets.iter().map(row))
}

fn counted(tickets: &[Unused]) -> String {
    language::counted(Label::PromptTicketsCount, tickets.len())
}

/// The tickets, and what one sweep of them takes now.
#[inline(never)]
#[optimize(size)]
fn read(plat: &dyn Titles, fs: &dyn Fs, state: &State) -> io::Result<Listed> {
    let survey = unused::survey(plat)?;
    let all = [survey.plain.as_slice(), &survey.purchases].concat();
    // Unknown room: the sweep itself says why it stops.
    let share = unused::share(plat, fs, state, &all).unwrap_or(Share { now: all.len(), later: 0 });
    Ok(Listed { survey, share })
}

/// Such as "3 of 4 tickets": how many go now.
fn now_of(share: Share) -> String {
    let all = share.now + share.later;
    language::fill(Label::PromptTicketsNow, &[&language::count(share.now as u64), &language::count(all as u64)])
}

impl Tickets {
    /// How many could go, once read.
    pub fn count(&self) -> Option<usize> {
        self.listed.as_ref().map(|listed| listed.survey.len())
    }

    /// The page opens at its top, read anew.
    pub fn open(&mut self) {
        (self.is_stale, self.is_opened) = (true, true);
        self.offset = 0;
    }

    /// Takes finished work; reads when due.
    pub fn prepare(&mut self, app: &App, is_shown: bool) {
        if let Some(read) = self.reading.take() {
            if let Err(error) = &read {
                app.state.log(Note::tickets_listed_failed(error));
            }
            self.failed = read.as_ref().err().map(|error| why_unread(Failure::of_io(error)));
            self.listed = read.ok();
        }
        if let Some(removed) = self.removal.take() {
            match removed {
                Ok(removed) => toast_kept(app, &removed),
                Err(error) => app.refusals.because(Toast::NotStarted, Failure::of_io(&error)),
            }
            // The menu's count is read again too.
            (self.listed, self.is_stale) = (None, true);
        }
        // A list read before a title change ended is old.
        let is_changing = app.state.is_changing_titles();
        self.is_stale |= self.was_changing && !is_changing;
        self.was_changing = is_changing;
        let is_due = self.is_stale || is_shown && self.listed.is_none() && self.failed.is_none();
        if is_due && !is_changing && self.reading.is_free() && self.removal.is_free() {
            let (plat, fs, state): (_, Arc<dyn Fs>, _) = (app.plat.clone(), app.storages.clone(), app.state.clone());
            let looks = std::mem::take(&mut self.is_opened) && app.state.settings().is_debug;
            let reading = move || {
                looks.then(|| unused::log_stats(plat.as_ref(), &state));
                read(plat.as_ref(), fs.as_ref(), &state)
            };
            self.is_stale = !self.reading.start(app, reading);
        }
    }

    #[inline(never)]
    #[optimize(size)]
    fn rows(&self) -> Vec<MenuRow> {
        let Some(Listed { survey, .. }) = &self.listed else {
            return vec![quiet(self.failed.clone().unwrap_or_else(|| language::string(Label::EmptyLoading)))];
        };
        if survey.is_empty() && survey.unreadable.is_empty() {
            return vec![quiet(language::string(Label::EmptyNoUnusedTickets))];
        }
        let groups = [
            (Label::GroupOtherTickets, survey.plain.as_slice(), true),
            (Label::GroupPurchases, survey.purchases.as_slice(), true),
            (Label::GroupUnreadable, survey.unreadable.as_slice(), false),
        ];
        let shown = groups.into_iter().filter(|(_, tickets, _)| !tickets.is_empty());
        shown.flat_map(|(label, tickets, is_enabled)| group(label, tickets, is_enabled)).collect()
    }

    /// Only a list read since the last title change counts.
    fn can_remove(&self) -> bool {
        let is_fresh = self.reading.is_free() && !self.is_stale && !self.was_changing;
        is_fresh && self.listed.as_ref().is_some_and(|listed| !listed.survey.is_empty())
    }

    /// Scrolls; A asks before removing them all, unless refused.
    pub fn input(&mut self, app: &App, keys: &Keys) -> Effect {
        self.offset = scrolled(self.offset, keys, self.rows().len());
        let Some(listed) = self.listed.as_ref().filter(|_| keys.is_pressed(Key::A) && self.can_remove()) else {
            return Effect::None;
        };
        let is_full = listed.share.now == 0 && listed.share.later > 0;
        if let Some(failure) =
            refusal(app, !self.removal.is_free(), true).or(is_full.then_some(Failure::TicketCopiesFull))
        {
            app.refusals.because(Toast::NotStarted, failure);
            return Effect::None;
        }
        let (plain, purchases) = (listed.survey.plain.clone(), listed.survey.purchases.clone());
        Effect::Ask(Ask::Sweep(Sweep::Tickets { plain, purchases, share: listed.share }))
    }

    pub fn controls(&self) -> Vec<Control> {
        controls(self.can_remove())
    }

    #[inline(never)]
    pub fn bottom(&self) -> Bottom {
        let share = self.listed.as_ref().map(|listed| listed.share).filter(|share| share.now + share.later > 0);
        let note = share.map_or_default(|share| {
            if share.later > 0 { now_of(share) } else { language::counted(Label::PromptTicketsCount, share.now) }
        });
        page(Label::HeadUnusedTickets, note, self.rows(), self.offset)
    }

    /// Removes `tickets` as a job, each kept for Undo.
    pub fn remove(&mut self, app: &App, tickets: Vec<Unused>) {
        if let Some(failure) = refusal(app, !self.removal.is_free(), true) {
            app.refusals.because(Toast::NotStarted, failure);
            return;
        }
        let open = app.installer_opener();
        let (plat, fs, state): (_, Arc<dyn Fs>, _) = (app.plat.clone(), app.storages.clone(), app.state.clone());
        let started = self.removal.start(app, move || {
            let installer = open()?;
            // Installs wait until the sweep ends.
            let Some(_held) = installer.hold() else {
                return Err(Failure::TransfersRunning.io(io::ErrorKind::ResourceBusy));
            };
            unused::remove(plat.as_ref(), fs.as_ref(), &state, &tickets)
        });
        if !started {
            app.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
    }
}

/// Why the list did not read, as its only row.
fn why_unread(failure: Failure) -> String {
    match failure {
        Failure::NoSdTitles => language::string(Label::EmptyNoSdTitles),
        other => language::cause(&other.into()),
    }
}

/// Says which tickets stayed, and why.
fn toast_kept(app: &App, removed: &Removed) {
    let kept = [
        (Toast::TicketsInUse, removed.in_use),
        (Toast::TicketsKept, removed.unreadable),
        (Toast::TicketsLater, removed.later),
    ];
    for (toast, count) in kept.into_iter().filter(|(_, count)| *count > 0) {
        app.refusals.toast(toast, &[&language::counted(Label::PromptTicketsCount, count)]);
    }
}

/// The first question: all that fit; purchases are asked next.
#[inline(never)]
#[optimize(size)]
pub fn first_prompt(plain: &[Unused], purchases: &[Unused], share: Share) -> Prompt {
    let elsewhere = Line::new(language::string(Label::PromptTicketsElsewhere), Tone::Warn);
    let undo = Line::new(language::string(Label::PromptTicketsUndo), Tone::Muted);
    let next = (!purchases.is_empty()).then(|| language::counted(Label::PromptPurchasesNext, purchases.len()));
    if share.later == 0 {
        let name = language::counted(Label::PromptTicketsCount, plain.len() + purchases.len());
        return Prompt {
            hint: next.unwrap_or_default(),
            ..question(Label::PromptUnusedTickets, name, vec![elsewhere, undo], None)
        };
    }
    // The purchases' line moves up; the hint says what waits.
    let lines = [elsewhere, undo].into_iter().chain(next.map(|next| Line::new(next, Tone::Muted))).collect();
    let later = language::fill(Label::PromptTicketsLater, &[&language::count(share.later as u64)]);
    Prompt { hint: later, ..question(Label::PromptUnusedTickets, now_of(share), lines, None) }
}

/// The purchases' own question; X keeps them, others still go.
#[inline(never)]
#[optimize(size)]
pub fn purchases_prompt(plain: &[Unused], purchases: &[Unused]) -> Prompt {
    let lines = vec![
        Line::new(language::string(Label::PromptPurchasesNeeded), Tone::Bad),
        Line::new(language::string(Label::PromptTicketsUndo), Tone::Muted),
    ];
    let keep = (!plain.is_empty()).then(|| Command::new(Key::X, language::string(Label::ButtonKeepThem)));
    let name = language::counted(Label::PromptPurchasesCount, purchases.len());
    let hint = if plain.is_empty() { String::new() } else { language::fill(Label::PromptOthersGo, &[&counted(plain)]) };
    // Keep and Keep them would read alike.
    let cancel = Command::new(Key::B, language::string(Label::ButtonCancel));
    Prompt { hint, cancel, ..question(Label::PromptRemovePurchases, name, lines, keep) }
}
