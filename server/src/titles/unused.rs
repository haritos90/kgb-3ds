//! Tickets of games in use nowhere, sorted for the sweep.

mod removal;
mod stats;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::io;

use super::tickets::game_family;
use crate::failure::Failure;
use crate::platform::{Media, RawTicket, Ticket, Titles};
use crate::title_id::{self, Kind};

pub use self::removal::{Removed, Share, remove, share};
pub use self::stats::log_stats;

/// One ticket the sweep may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unused {
    pub title: u64,
    pub id: u64,
    /// Bytes, as the title manager counts them.
    pub size: u32,
    /// The console it is tied to; 0 for any.
    pub console: u32,
    /// The shop account that bought it; 0 for none.
    pub account: u32,
}

impl Unused {
    fn of(ticket: &Ticket, raw: Option<RawTicket>) -> Unused {
        let (console, account) = raw.map_or((0, 0), |raw| (raw.console, raw.account));
        Unused { title: ticket.title, id: ticket.id, size: ticket.size, console, account }
    }

    /// Bought, or tied to a console: asked apart.
    pub fn is_purchase(&self) -> bool {
        self.console != 0 || self.account != 0
    }
}

/// Unused tickets in three groups, by title and ticket ID.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Survey {
    /// Tied to no console and no account: one question.
    pub plain: Vec<Unused>,
    /// Tied to a console or an account: asked apart.
    pub purchases: Vec<Unused>,
    /// Their stored bytes did not read; they stay.
    pub unreadable: Vec<Unused>,
}

impl Survey {
    /// Every ticket the sweep could take.
    pub fn len(&self) -> usize {
        self.plain.len() + self.purchases.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The titles the console uses, as the sweeps see them.
pub struct Uses {
    listed: HashSet<u64>,
    pending: HashSet<u64>,
    /// Titles the SD card lists.
    on_sd: usize,
}

impl Uses {
    /// The title list and unfinished installs, both or nothing.
    pub fn read(system: &dyn Titles) -> io::Result<Uses> {
        let (mut listed, mut on_sd) = (HashSet::new(), 0);
        system.with_titles(&mut |all| {
            listed.extend(all.iter().map(|title| title.id));
            on_sd = all.iter().filter(|title| title.media == Some(Media::Sd)).count();
        })?;
        let pending = system.pending_title_ids()?.into_iter().collect();
        Ok(Uses { listed, pending, on_sd })
    }

    /// Whether `id` is listed, pending, or installed or inserted now.
    fn has(&self, system: &dyn Titles, id: u64) -> bool {
        let is_on = |media| system.installed_version(id, media).is_some();
        self.listed.contains(&id) || self.pending.contains(&id) || Media::ALL.into_iter().any(is_on)
    }

    /// Whether any part of `title`'s game is in use.
    pub fn has_game(&self, system: &dyn Titles, title: u64) -> bool {
        game_family(title).into_iter().any(|id| self.has(system, id))
    }
}

/// Whether the sweep may offer `title`'s tickets; never system ones.
fn is_offered(title: u64) -> bool {
    !title_id::is_system(title) && Kind::of(title) != Kind::Other
}

/// The tickets of games in use nowhere, read now; slow.
pub fn survey(system: &dyn Titles) -> io::Result<Survey> {
    let uses = Uses::read(system)?;
    let mut titles = system.ticket_titles()?;
    titles.sort_unstable();
    titles.dedup();
    titles.retain(|title| is_offered(*title) && !uses.has_game(system, *title));
    // Another console's card, or a damaged list, hides every use.
    if !titles.is_empty() && uses.on_sd == 0 {
        return Err(Failure::NoSdTitles.io(io::ErrorKind::NotFound));
    }
    let mut tickets = system.tickets(&titles);
    tickets.retain(|ticket| titles.binary_search(&ticket.title).is_ok());
    tickets.sort_unstable_by_key(|ticket| (ticket.title, ticket.id));
    tickets.dedup_by_key(|ticket| (ticket.title, ticket.id));
    let mut survey = Survey::default();
    for ticket in &tickets {
        let unused = Unused::of(ticket, ticket.raw);
        let group = match ticket.raw.filter(|_| ticket.is_stored) {
            None => &mut survey.unreadable,
            Some(_) if unused.is_purchase() => &mut survey.purchases,
            Some(_) => &mut survey.plain,
        };
        group.push(unused);
    }
    Ok(survey)
}
