//! A title's tickets: the rights to use its parts.

use std::io;

use crate::bytes::{c_str, u16_be, u32_be, u64_be};
use crate::cia::sig_size;
use crate::failure::{Failure, Fault};
use crate::platform::{Covers, Issuer, OwnedItems, RawTicket, Ticket, TicketCopy, Tie, Titles};
use crate::title_id::{self, DLC, GAME, SYSTEM, Slot, UPDATE};

/// Most tickets read for one title.
pub const TICKETS_PER_TITLE_MAX: usize = 32;
/// After the signature: the content index, its length second.
pub(super) const CONTENT_INDEX_AT: usize = 0x164;
pub(super) const CONTENT_INDEX_BYTES_AT: usize = 4;
/// RSA-2048 with SHA-256: what the shop signs tickets with.
const SHOP_SIGNATURE_TYPE: u32 = 0x0001_0004;
/// The content index opens with this, again at 12.
const INDEX_MARK: u32 = 0x0001_0014;
const INDEX_MARK_AGAIN_AT: usize = 12;
const INDEX_ZERO_AT: usize = 16;
const INDEX_HEADER_BYTES: u32 = 0x14;
/// Who signs the shop's tickets.
const RETAIL_ISSUER: &[u8] = b"Root-CA00000003-XS0000000c";
/// Fields after the signature; the title key is skipped.
const ISSUER_AT: usize = 0x00;
const ISSUER_BYTES: usize = 0x40;
pub(super) const TICKET_ID_AT: usize = 0x90;
const CONSOLE_ID_AT: usize = 0x98;
const TITLE_ID_AT: usize = 0x9C;
pub const VERSION_AT: usize = 0xA6;
const ACCOUNT_AT: usize = 0xDC;

impl RawTicket {
    /// The fields above, from an exported ticket.
    pub fn parse(ticket: &[u8]) -> Option<RawTicket> {
        let data = ticket.get(sig_size(ticket)?..)?;
        let issuer = data.get(ISSUER_AT..ISSUER_AT + ISSUER_BYTES)?;
        let name = c_str(issuer);
        Some(RawTicket {
            issuer: if name == RETAIL_ISSUER { Issuer::Retail } else { Issuer::Other },
            id: u64_be(data, TICKET_ID_AT)?,
            console: u32_be(data, CONSOLE_ID_AT)?,
            title: u64_be(data, TITLE_ID_AT)?,
            version: u16_be(data, VERSION_AT)?,
            account: u32_be(data, ACCOUNT_AT)?,
        })
    }
}

/// Checks a ticket's bytes may fail, named in errors.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Check {
    SignatureType,
    Length,
    /// Another title's ticket, or another ticket ID.
    Identity,
}

impl Check {
    /// The first check `export` fails, read as `RawTicket::parse` reads.
    fn failed_by(export: &[u8]) -> Check {
        if sig_size(export).is_none() {
            Check::SignatureType
        } else if RawTicket::parse(export).is_none() {
            Check::Length
        } else {
            Check::Identity
        }
    }
}

/// The ticket ID every package of the app carries.
pub const APP_TICKET_ID: u64 = 0x0000_0068_7562_3364;

/// Gives the ticket `id`, written over its own.
pub fn set_id(ticket: &mut [u8], id: u64) -> Option<()> {
    let at = sig_size(ticket)? + TICKET_ID_AT;
    ticket.get_mut(at..at + size_of::<u64>())?.copy_from_slice(&id.to_be_bytes());
    Some(())
}

/// The title ID of a ticket, from its first bytes.
pub fn title_of(ticket: &[u8]) -> Option<u64> {
    u64_be(ticket, sig_size(ticket)? + TITLE_ID_AT)
}

/// The ticket ID of a ticket, from its first bytes.
pub fn id_of(ticket: &[u8]) -> Option<u64> {
    u64_be(ticket, sig_size(ticket)? + TICKET_ID_AT)
}

/// The length a shop-signed ticket's content index demands.
fn demanded_length(ticket: &[u8]) -> Option<usize> {
    if u32_be(ticket, 0)? != SHOP_SIGNATURE_TYPE {
        return None;
    }
    let index_at = sig_size(ticket)? + CONTENT_INDEX_AT;
    let word = |at: usize| u32_be(ticket, index_at + at);
    let is_sound = word(0)? == INDEX_MARK && word(INDEX_MARK_AGAIN_AT)? == INDEX_MARK && word(INDEX_ZERO_AT)? == 0;
    let size = word(CONTENT_INDEX_BYTES_AT)?.checked_sub(INDEX_HEADER_BYTES)? + INDEX_HEADER_BYTES;
    is_sound.then(|| index_at.checked_add(usize::try_from(size).ok()?)).flatten()
}

/// Signatures are not verified: every ticket passes this step.
fn passes_signature_check(_ticket: &[u8]) -> bool {
    true
}

/// What the title manager lists for a ticket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Expected {
    pub title: u64,
    pub id: u64,
    pub console: u32,
    pub account: u32,
}

/// Whether `copy` is all of the ticket `expected` describes.
pub fn is_whole(copy: &TicketCopy, expected: Expected) -> bool {
    let bytes = copy.bytes.as_slice();
    let Some(raw) = RawTicket::parse(bytes) else { return false };
    let found = Expected { title: raw.title, id: raw.id, console: raw.console, account: raw.account };
    let has_issuer = sig_size(bytes).and_then(|at| bytes.get(at + ISSUER_AT)).is_some_and(|first| *first != 0);
    let is_listed = copy.listed == Some(bytes.len() as u64);
    let is_sized = demanded_length(bytes) == Some(bytes.len());
    found == expected && has_issuer && is_listed && is_sized && passes_signature_check(bytes)
}

impl Tie {
    /// A ticket's console ID against this console's own.
    pub fn of(ticket: Option<u32>, own: Option<u32>) -> Tie {
        match (ticket, own) {
            (Some(0), _) => Tie::Unrestricted,
            (Some(id), Some(own)) if id == own => Tie::Matches,
            (Some(_), Some(_)) => Tie::NoMatch,
            (None, _) | (Some(_), None) => Tie::Unknown,
        }
    }
}

impl OwnedItems {
    /// Counts one content in; items start at content 1.
    pub fn count(self, index: u16, is_owned: bool) -> OwnedItems {
        if index == 0 {
            return self;
        }
        OwnedItems { owned: self.owned + u32::from(is_owned), total: self.total + 1 }
    }
}

impl Covers {
    /// All for a base or update; else a DLC's `items`.
    pub fn of(title: u64, items: impl FnOnce() -> Option<OwnedItems>) -> Covers {
        match Slot::of(title) {
            Slot::Dlc => items().map_or(Covers::Unknown, Covers::Items),
            Slot::Game | Slot::Update => Covers::All,
        }
    }
}

impl Ticket {
    /// The part of its family it is for.
    pub fn slot(&self) -> Slot {
        Slot::of(self.title)
    }

    /// Adds what `export` tells, if it is this ticket.
    pub fn with_export(self, export: &[u8], own: Option<u32>) -> Ticket {
        let raw = RawTicket::parse(export).filter(|raw| raw.title == self.title && raw.id == self.id);
        let version = raw.map_or(self.version, |raw| raw.version);
        Ticket { version, raw, console: Tie::of(raw.map(|raw| raw.console), own), ..self }
    }

    /// Like `with_export`, refused unless `export` is this ticket.
    pub fn read_from(self, export: &[u8], own: Option<u32>) -> Result<Ticket, Fault> {
        let read = self.with_export(export, own);
        let unread =
            || Fault { failure: Failure::TicketUnreadable, detail: Some(format!("{:?}", Check::failed_by(export))) };
        read.raw.is_some().then_some(read).ok_or_else(unread)
    }
}

/// Titles whose tickets a family may hold, even uninstalled.
pub fn family_titles(family: u64) -> Vec<u64> {
    match title_id::high(family) {
        base @ (GAME | SYSTEM) => [base, UPDATE, DLC].map(|high| title_id::with_high(family, high)).to_vec(),
        _ => vec![family],
    }
}

/// Every title of the game `title` is part of.
pub fn game_family(title: u64) -> Vec<u64> {
    let base = match title_id::high(title) {
        UPDATE | DLC => title_id::with_high(title, GAME),
        _ => title,
    };
    family_titles(base)
}

/// Every ID but `keep`, when `keep` is there.
fn stale(ids: &[u64], keep: u64) -> Vec<u64> {
    if ids.contains(&keep) { ids.iter().copied().filter(|id| *id != keep).collect() } else { Vec::new() }
}

/// Deletes `title`'s tickets but `keep`; how many went.
#[inline(never)]
#[optimize(size)]
pub fn clear_others(system: &dyn Titles, title: u64, keep: u64) -> io::Result<usize> {
    let old = stale(&system.ticket_ids(title)?, keep);
    old.iter().try_for_each(|id| system.delete_ticket(title, *id))?;
    Ok(old.len())
}

/// Base, update and DLC in turn, by ticket ID, once.
pub fn grouped(mut tickets: Vec<Ticket>) -> Vec<Ticket> {
    let order = |ticket: &Ticket| (Slot::ALL.iter().position(|slot| *slot == ticket.slot()), ticket.id, ticket.title);
    tickets.sort_unstable_by_key(order);
    tickets.dedup_by_key(|ticket| (ticket.title, ticket.id));
    tickets
}

#[cfg(test)]
mod tests;
