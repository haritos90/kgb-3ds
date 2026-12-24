//! Clears a title's older tickets after an install.

use crate::cia;
use crate::platform::{Package, System};
use crate::state::{Note, State};
use crate::title_id;
use crate::titles::tickets;

use super::prefix::Prefix;

/// The ticket a package brings in place of older ones.
#[derive(Clone, Copy, Debug)]
pub(super) struct NewTicket {
    title: u64,
    id: u64,
}

impl NewTicket {
    /// Reads it from the package's first bytes.
    #[inline(never)]
    #[optimize(size)]
    pub fn of(prefix: &Prefix) -> Option<NewTicket> {
        let head = &prefix.buffer[..prefix.length];
        // An add-on's tickets may each cover other parts.
        if title_id::high(prefix.title) == title_id::DLC {
            return None;
        }
        let at = match prefix.package {
            Package::Cia => usize::try_from(cia::Header::parse(head)?.ticket_offset()).ok()?,
            Package::Ticket => 0,
        };
        let ticket = head.get(at..)?;
        // A package may carry another title's ticket.
        let title = tickets::title_of(ticket).filter(|title| *title == prefix.title)?;
        Some(NewTicket { title, id: tickets::id_of(ticket)? })
    }

    /// Deletes the title's other tickets, once it is in.
    #[inline(never)]
    #[optimize(size)]
    pub fn clear_older(self, system: &dyn System, state: &State) {
        let NewTicket { title, id } = self;
        let cleared = tickets::clear_others(system, title, id);
        state.log_err(cleared, |cause| Note::ticket_remove_failed(&title_id::hex(title).to_string(), cause));
    }
}

#[cfg(test)]
mod tests;
