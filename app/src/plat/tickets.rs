//! A title's tickets: listed, read or exported, and counted.

use std::io;

use ctru_sys::{
    AM_CONTENT_OWNED, AM_ContentInfo, AM_GetDeviceId, AM_GetTicketCount, AM_GetTicketLimitInfo, AM_GetTicketList,
    AM_TicketInfo, AM_TicketLimitInfo, AMAPP_GetDLCContentInfoCount, AMAPP_ListDLCContentInfos, AMNET_DeleteTicket,
    AMNET_ExportLicenseTicket, AMNET_GetTicketInfos, AMNET_GetTitleNumTickets, AMNET_GetTitleTicketIds, MEDIATYPE_SD,
    TICKET_LIMIT_PLAY_COUNT,
};
use server::failure::Fault;
use server::paths;
use server::platform::{Covers, Fs, OwnedItems, Ticket, TicketCopy, Tie};
use server::state::Note;
use server::storage::Storage;
use server::titles::ticket_db::{TICKET_BYTES_MAX, TicketDb};
use server::titles::tickets::{APP_TICKET_ID, TICKETS_PER_TITLE_MAX, stale};

use super::fs::Archive;
use super::result::check;

/// The console's ticket database, on CTR NAND.
const TICKET_DB: &str = "dbs/ticket.db";
/// Most ticket IDs read for the title being cleaned.
const STALE_SCAN_MAX: usize = 256;
/// Most entries read of the console's list of ticket titles.
const TICKET_TITLES_MAX: usize = 4096;
const CONTENT_INFOS_PER_CALL: usize = 64;

/// This console's own ID, when the title manager tells.
fn own_id() -> Option<u32> {
    let (mut inner, mut id) = (0i32, 0u32);
    // SAFETY: both pointers are to live locals.
    check(unsafe { AM_GetDeviceId(&raw mut inner, &raw mut id) }).ok()?;
    (inner >= 0).then_some(id)
}

/// The launches `title`'s ticket allows, when limited.
fn launch_limit(title: u64) -> Option<u8> {
    let mut limit = AM_TicketLimitInfo::default();
    let mut titles = [title];
    // SAFETY: one title in, one limit out, both live.
    check(unsafe { AM_GetTicketLimitInfo(&raw mut limit, titles.as_mut_ptr(), titles.len() as u32) }).ok()?;
    (limit.flags & TICKET_LIMIT_PLAY_COUNT != 0).then_some(limit.maxPlaycount)
}

/// A DLC's owned and total items, on the SD card.
fn owned_items(title: u64) -> Option<OwnedItems> {
    let mut total: u32 = 0;
    // SAFETY: the count pointer is to a live local.
    check(unsafe { AMAPP_GetDLCContentInfoCount(&raw mut total, MEDIATYPE_SD, title) }).ok()?;
    let mut infos = vec![AM_ContentInfo::default(); CONTENT_INFOS_PER_CALL];
    let (mut items, mut offset) = (OwnedItems::default(), 0);
    while offset < total {
        let (mut read, room) = (0u32, infos.len() as u32);
        let page = infos.as_mut_ptr();
        // SAFETY: `page` holds `room` content infos.
        check(unsafe { AMAPP_ListDLCContentInfos(&raw mut read, MEDIATYPE_SD, title, room, offset, page) }).ok()?;
        if read == 0 {
            return None;
        }
        let owned = |info: &AM_ContentInfo| info.flags & AM_CONTENT_OWNED != 0;
        items = infos.iter().take(read as usize).fold(items, |sum, info| sum.count(info.index, owned(info)));
        offset += read;
    }
    Some(items)
}

/// The ticket database, or why it did not open.
type Database = Result<TicketDb, Fault>;

/// Why a ticket's own bytes went unread, each way.
pub struct Unread {
    stored: Fault,
    exported: Fault,
}

impl Unread {
    /// Its line in the log, with both causes.
    pub fn note(self) -> Note {
        Note::tickets_unread(self.stored, self.exported)
    }
}

/// The ticket database in `nand`, read-only.
fn database(nand: &Archive) -> io::Result<TicketDb> {
    nand.open(&paths::join(Storage::CtrNand.root(), TICKET_DB)).and_then(TicketDb::open)
}

/// The ticket database for one listing.
fn open_database(nand: &Archive) -> Database {
    Ok(database(nand)?)
}

/// `ticket` with the facts of `bytes`, then wiped.
fn parsed(ticket: Ticket, bytes: &mut [u8], own: Option<u32>) -> Result<Ticket, Fault> {
    let read = ticket.read_from(bytes, own);
    // Wipes the title key.
    bytes.fill(0);
    read
}

/// `ticket` as the ticket database stores it.
fn stored(ticket: Ticket, database: &mut Database, buffer: &mut [u8], own: Option<u32>) -> Result<Ticket, Fault> {
    let database = database.as_mut().map_err(|why| why.clone())?;
    let record = database.ticket(ticket.title, ticket.id, buffer)?;
    // A record holding more than this ticket does not count.
    parsed(Ticket { is_stored: record.listed.is_some(), ..ticket }, record.bytes, own)
}

/// Exports ticket `id` of `title` into `buffer`; the bytes written.
fn export_into(title: u64, id: u64, buffer: &mut [u8]) -> io::Result<usize> {
    let (mut size, room) = (0u32, buffer.len() as u32);
    let out = buffer.as_mut_ptr().cast();
    // SAFETY: `out` is a live buffer of `room` bytes.
    check(unsafe { AMNET_ExportLicenseTicket(&raw mut size, out, room, title, id) })?;
    Ok((size as usize).min(room as usize))
}

/// `ticket` as the title manager exports it.
fn exported(ticket: Ticket, buffer: &mut [u8], own: Option<u32>) -> Result<Ticket, Fault> {
    let size = export_into(ticket.title, ticket.id, buffer)?;
    parsed(ticket, &mut buffer[..size], own)
}

/// Ticket `id` of `title` as the title manager exports it.
pub fn export(title: u64, id: u64) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0u8; TICKET_BYTES_MAX];
    let size = export_into(title, id, &mut bytes)?;
    bytes.truncate(size);
    Ok(bytes)
}

/// Reads each ticket's own bytes during one listing.
struct Details {
    database: Database,
    /// One ticket at a time, wiped after each.
    buffer: Vec<u8>,
    own: Option<u32>,
    /// The archive the database was opened in.
    _nand: io::Result<Archive>,
}

impl Details {
    fn open() -> Details {
        let nand = Archive::open_on(Storage::CtrNand);
        let database = nand.as_ref().map_err(Fault::of_io).and_then(open_database);
        Details { database, buffer: vec![0u8; TICKET_BYTES_MAX], own: own_id(), _nand: nand }
    }

    /// `ticket` with its own facts, or why both ways failed.
    fn of(&mut self, ticket: Ticket) -> (Ticket, Option<Unread>) {
        let own = self.own;
        stored(ticket, &mut self.database, &mut self.buffer, own)
            .or_else(|stored| exported(ticket, &mut self.buffer, own).map_err(|exported| Unread { stored, exported }))
            .map_or_else(|why| (ticket, Some(why)), |read| (read, None))
    }
}

/// One title's tickets; empty when the manager refuses.
fn of_title(title: u64, details: &mut Details, unread: &mut Option<Unread>) -> Vec<Ticket> {
    let mut count: u32 = 0;
    // SAFETY: the count pointer is to a live local.
    if unsafe { AMNET_GetTitleNumTickets(&raw mut count, title) } < 0 || count == 0 {
        return Vec::new();
    }
    let mut infos = vec![AM_TicketInfo::default(); (count as usize).min(TICKETS_PER_TITLE_MAX)];
    let mut read: u32 = 0;
    // SAFETY: `infos` holds as many entries as asked for.
    if unsafe { AMNET_GetTicketInfos(&raw mut read, infos.as_mut_ptr(), 0, infos.len() as u32, title) } < 0 {
        return Vec::new();
    }
    infos.truncate(read as usize);
    let (launch_limit, covers) = (launch_limit(title), Covers::of(title, || owned_items(title)));
    let listed = |info: &AM_TicketInfo| Ticket {
        title,
        id: info.ticketId,
        version: info.titleVersion,
        size: info.size,
        launch_limit,
        covers,
        raw: None,
        console: Tie::Unknown,
        is_stored: false,
    };
    let mut each = |info: &AM_TicketInfo| {
        let (ticket, why) = details.of(listed(info));
        *unread = unread.take().or(why);
        ticket
    };
    infos.iter().map(&mut each).collect()
}

/// The tickets of `titles` in order, and the first failure.
pub fn tickets(titles: &[u64]) -> (Vec<Ticket>, Option<Unread>) {
    let (mut details, mut unread) = (Details::open(), None);
    let read = titles.iter().flat_map(|title| of_title(*title, &mut details, &mut unread)).collect();
    (read, unread)
}

/// A title per ticket held; titles may repeat.
pub fn titles() -> io::Result<Vec<u64>> {
    let mut count: u32 = 0;
    // SAFETY: the count pointer is to a live local.
    check(unsafe { AM_GetTicketCount(&raw mut count) })?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let mut ids = vec![0u64; (count as usize).min(TICKET_TITLES_MAX)];
    let (mut read, room) = (0u32, ids.len() as u32);
    // SAFETY: `ids` holds `room` entries.
    check(unsafe { AM_GetTicketList(&raw mut read, room, 0, ids.as_mut_ptr()) })?;
    ids.truncate(read as usize);
    Ok(ids)
}

/// Ticket `id` of `title` as the database stores it now.
pub fn copy(title: u64, id: u64) -> io::Result<TicketCopy> {
    let nand = Archive::open_on(Storage::CtrNand)?;
    let mut buffer = vec![0u8; TICKET_BYTES_MAX];
    let read = |buffer: &mut [u8]| {
        let record = database(&nand)?.ticket(title, id, buffer)?;
        Ok(TicketCopy { bytes: record.bytes.to_vec(), listed: record.listed })
    };
    let copy = read(&mut buffer);
    buffer.fill(0);
    copy
}

/// The IDs of `title`'s tickets, read now.
pub fn ids(title: u64) -> io::Result<Vec<u64>> {
    let mut count: u32 = 0;
    // SAFETY: the count pointer is to a live local.
    check(unsafe { AMNET_GetTitleNumTickets(&raw mut count, title) })?;
    let mut ids = vec![0u64; count as usize];
    let (mut read, room) = (0u32, count);
    // SAFETY: `ids` holds `room` entries.
    check(unsafe { AMNET_GetTitleTicketIds(&raw mut read, ids.as_mut_ptr(), room, title, false) })?;
    ids.truncate(read as usize);
    Ok(ids)
}

/// Deletes ticket `id` of `title`; its other tickets stay.
pub fn delete(title: u64, id: u64) -> io::Result<()> {
    // SAFETY: takes two plain IDs.
    check(unsafe { AMNET_DeleteTicket(title, id) })
}

/// Deletes the tickets besides the fixed one; how many went.
pub fn remove_stale(title: u64) -> io::Result<usize> {
    let mut count: u32 = 0;
    // SAFETY: the count pointer is to a live local.
    check(unsafe { AMNET_GetTitleNumTickets(&raw mut count, title) })?;
    let mut ids = vec![0u64; (count as usize).min(STALE_SCAN_MAX)];
    let (mut read, room) = (0u32, ids.len() as u32);
    // SAFETY: `ids` holds `room` entries.
    check(unsafe { AMNET_GetTitleTicketIds(&raw mut read, ids.as_mut_ptr(), room, title, false) })?;
    ids.truncate(read as usize);
    let old = stale(&ids, APP_TICKET_ID);
    old.iter().try_for_each(|id| delete(title, *id))?;
    Ok(old.len())
}
