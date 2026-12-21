//! A debug look at how tickets read, logging nothing secret.

use std::collections::HashSet;

use lang::Label;

use crate::platform::{Media, Titles};
use crate::state::{Note, State};
use crate::title_id;

/// Installed titles a look reads, at most.
const LOOKED_MAX: usize = 3;

/// A length, or a dash when unknown.
fn length(known: Option<u64>) -> String {
    known.map_or_else(|| "-".into(), |bytes| bytes.to_string())
}

/// Logs a few installed titles' tickets, and pending installs.
pub fn log_stats(system: &dyn Titles, state: &State) {
    let held: HashSet<u64> = system.ticket_titles().unwrap_or_default().into_iter().collect();
    let installed = system.titles(false).unwrap_or_default();
    let looked = installed.iter().map(|title| title.id).filter(|id| held.contains(id)).take(LOOKED_MAX);
    for title in looked {
        let Some(ticket) = system.tickets(&[title]).into_iter().next() else { continue };
        let mut stored = system.ticket_copy(title, ticket.id).ok();
        let mut export = system.ticket_export(title, ticket.id).ok();
        let is_same = matches!((&stored, &export), (Some(copy), Some(bytes)) if copy.bytes == *bytes);
        let record = length(stored.as_ref().map(|copy| copy.bytes.len() as u64));
        let list = length(stored.as_ref().and_then(|copy| copy.listed));
        let same = if is_same { Label::DiagYes } else { Label::DiagNo };
        let hex = title_id::hex(title).to_string();
        state.log(Note::ticket_stats(&hex, &record, &list, u64::from(ticket.size), same));
        // Wipes the title keys.
        stored.iter_mut().for_each(|copy| copy.bytes.fill(0));
        export.iter_mut().for_each(|bytes| bytes.fill(0));
    }
    let count = |media| length(system.pending_on(media).ok().map(|ids| ids.len() as u64));
    state.log(Note::pending_stats(&count(Media::Sd), &count(Media::Nand)));
}
