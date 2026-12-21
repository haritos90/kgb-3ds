use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::*;
use crate::config::Settings;
use crate::host::HostFs;
use crate::lock::LockExt;
use crate::platform::{Covers, RawTicket, Ticket, TicketCopy, Tie, Title};
use crate::state::{Finished, JobEnd, State};

mod cut;
mod guards;
mod kept;
mod removal;

const OWN: u32 = 0x0A1B_2C3D;
const OTHER: u32 = 0x0F0F_0F0F;
const ACCOUNT: u32 = 0x0123_4567;
/// RSA-2048 with SHA-256, as the shop signs.
const SIGNATURE_TYPE: u32 = 0x10004;
const SIGNATURE_BYTES: usize = 0x140;
/// The body after the signature, with a content index.
const DATA_BYTES: usize = 0x210;
const ISSUER: &[u8] = b"Root-CA00000003-XS0000000c";
/// Fields after the signature.
const TICKET_ID_AT: usize = 0x90;
const CONSOLE_ID_AT: usize = 0x98;
const TITLE_ID_AT: usize = 0x9C;
const ACCOUNT_AT: usize = 0xDC;
const CONTENT_INDEX_AT: usize = 0x164;
const INDEX_MARK: u32 = 0x0001_0014;

const ON_SD: u64 = 0x0004_0000_0012_6300;
const ON_NAND: u64 = 0x0004_8004_4B41_4C45;
const SYSTEM_APP: u64 = 0x0004_0010_0002_0000;
const GONE: u64 = 0x0004_0000_0005_5D00;
const GONE_UPDATE: u64 = 0x0004_000E_0005_5D00;
const BOUGHT: u64 = 0x0004_0000_0019_4F00;
const UNREAD: u64 = 0x0004_008C_0019_4F00;
const CARD: u64 = 0x0004_0000_0003_0800;

/// A signed ticket whole, content index included.
fn signed_by(title: u64, id: u64, console: u32, account: u32) -> Vec<u8> {
    let mut bytes = vec![0u8; SIGNATURE_BYTES + DATA_BYTES];
    bytes[..4].copy_from_slice(&SIGNATURE_TYPE.to_be_bytes());
    bytes[4..0x104].fill(0x5A);
    let data = &mut bytes[SIGNATURE_BYTES..];
    let mut put = |at: usize, field: &[u8]| data[at..at + field.len()].copy_from_slice(field);
    put(0, ISSUER);
    put(TICKET_ID_AT, &id.to_be_bytes());
    put(CONSOLE_ID_AT, &console.to_be_bytes());
    put(TITLE_ID_AT, &title.to_be_bytes());
    put(ACCOUNT_AT, &account.to_be_bytes());
    put(CONTENT_INDEX_AT, &INDEX_MARK.to_be_bytes());
    put(CONTENT_INDEX_AT + 4, &((DATA_BYTES - CONTENT_INDEX_AT) as u32).to_be_bytes());
    put(CONTENT_INDEX_AT + 12, &INDEX_MARK.to_be_bytes());
    bytes
}

fn signed(title: u64, id: u64, console: u32) -> Vec<u8> {
    signed_by(title, id, console, 0)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    title: u64,
    id: u64,
    bytes: Vec<u8>,
}

/// A title manager in memory.
#[derive(Default)]
struct Console {
    installed: Mutex<Vec<Title>>,
    tickets: Mutex<Vec<Kept>>,
    own: Option<u32>,
    /// Ticket IDs whose facts do not read when listed.
    unlisted: Vec<u64>,
    /// Ticket IDs read only through an export.
    exported: Vec<u64>,
    /// Ticket IDs whose copies come back short.
    short: Vec<u64>,
    /// Ticket IDs the console will not delete.
    stuck: Vec<u64>,
    /// Cancels the running jobs after this many deletes.
    stop_after: Option<(usize, Arc<State>)>,
    deleted: Mutex<usize>,
    /// Deletes asked, failed or not.
    asked: Mutex<usize>,
    /// A delete takes every ticket of the title.
    takes_title: bool,
    /// These deletes happen, then report an error.
    errs_after: Vec<u64>,
    /// Installs this title at each delete.
    installs_meanwhile: Option<u64>,
    /// This ticket lands at each delete.
    lands_meanwhile: Option<(u64, u64)>,
    /// Ticket lists fail once a delete was asked.
    blind_after_delete: bool,
    /// Installs report success and keep nothing.
    drops_installs: bool,
    pending: Vec<u64>,
}

impl Console {
    fn with(installed: &[(u64, Media)], tickets: &[(u64, u64, u32)]) -> Console {
        let console = Console::bought(installed, &[]);
        tickets.iter().for_each(|(title, id, tie)| console.hold(*title, *id, signed(*title, *id, *tie)));
        console
    }

    /// Like `with`; each ticket bought by `ACCOUNT`, on no console.
    fn bought(installed: &[(u64, Media)], tickets: &[(u64, u64)]) -> Console {
        let title = |(id, media): &(u64, Media)| Title { id: *id, media: Some(*media), ..Title::default() };
        let console = Console {
            installed: Mutex::new(installed.iter().map(title).collect()),
            own: Some(OWN),
            ..Console::default()
        };
        tickets.iter().for_each(|(title, id)| console.hold(*title, *id, signed_by(*title, *id, 0, ACCOUNT)));
        console
    }

    fn hold(&self, title: u64, id: u64, bytes: Vec<u8>) {
        self.tickets.locked().push(Kept { title, id, bytes });
    }

    fn install(&self, id: u64, media: Media) {
        self.installed.locked().push(Title { id, media: Some(media), ..Title::default() });
    }

    fn ids(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self.tickets.locked().iter().map(|kept| kept.id).collect();
        ids.sort_unstable();
        ids
    }
}

impl Titles for Console {
    fn own_title(&self) -> Option<(u64, Media)> {
        None
    }

    fn titles(&self, _reads_names: bool) -> io::Result<Vec<Title>> {
        Ok(self.installed.locked().clone())
    }

    /// Its tickets stay, as the console's own delete leaves them.
    fn delete_title(&self, id: u64, media: Media) -> io::Result<()> {
        self.installed.locked().retain(|title| (title.id, title.media) != (id, Some(media)));
        Ok(())
    }

    fn tickets(&self, titles: &[u64]) -> Vec<Ticket> {
        let listed = |kept: &Kept| {
            let raw = RawTicket::parse(&kept.bytes).filter(|_| !self.unlisted.contains(&kept.id));
            let console = Tie::of(raw.map(|raw| raw.console), self.own);
            let (title, id, size, is_stored) =
                (kept.title, kept.id, kept.bytes.len() as u32, !self.exported.contains(&kept.id));
            Ticket { title, id, version: 0, size, launch_limit: None, covers: Covers::All, raw, console, is_stored }
        };
        self.tickets.locked().iter().filter(|kept| titles.contains(&kept.title)).map(listed).collect()
    }

    /// One title per ticket, repeats and all, as consoles do.
    fn ticket_titles(&self) -> io::Result<Vec<u64>> {
        Ok(self.tickets.locked().iter().map(|kept| kept.title).collect())
    }

    fn ticket_ids(&self, title: u64) -> io::Result<Vec<u64>> {
        if self.blind_after_delete && *self.asked.locked() > 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(self.tickets.locked().iter().filter(|kept| kept.title == title).map(|kept| kept.id).collect())
    }

    fn pending_on(&self, media: Media) -> io::Result<Vec<u64>> {
        if media == Media::Sd { Ok(self.pending.clone()) } else { Err(io::ErrorKind::Unsupported.into()) }
    }

    fn ticket_export(&self, title: u64, id: u64) -> io::Result<Vec<u8>> {
        let tickets = self.tickets.locked();
        let found = tickets.iter().find(|kept| kept.title == title && kept.id == id && !self.short.contains(&id));
        found.map(|kept| kept.bytes.clone()).ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn ticket_copy(&self, title: u64, id: u64) -> io::Result<TicketCopy> {
        let tickets = self.tickets.locked();
        let found = tickets.iter().find(|kept| kept.title == title && kept.id == id);
        let mut bytes = found.map(|kept| kept.bytes.clone()).ok_or(io::ErrorKind::NotFound)?;
        let listed = Some(bytes.len() as u64);
        if self.short.contains(&id) {
            bytes.truncate(bytes.len() - 16);
        }
        Ok(TicketCopy { bytes, listed })
    }

    fn delete_ticket(&self, title: u64, id: u64) -> io::Result<()> {
        if self.stuck.contains(&id) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        *self.asked.locked() += 1;
        if let Some(installed) = self.installs_meanwhile {
            self.install(installed, Media::Sd);
        }
        if let Some((title, id)) = self.lands_meanwhile.filter(|landed| !self.ids().contains(&landed.1)) {
            self.hold(title, id, signed(title, id, 0));
        }
        if self.takes_title {
            self.tickets.locked().retain(|kept| kept.title != title);
        } else {
            self.tickets.locked().retain(|kept| (kept.title, kept.id) != (title, id));
        }
        if self.errs_after.contains(&id) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let mut deleted = self.deleted.locked();
        *deleted += 1;
        if let Some((after, state)) = &self.stop_after
            && *deleted == *after
        {
            state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
        }
        Ok(())
    }

    fn install_ticket(&self, ticket: &[u8]) -> io::Result<()> {
        let raw = RawTicket::parse(ticket).ok_or(io::ErrorKind::InvalidData)?;
        if !self.drops_installs {
            self.hold(raw.title, raw.id, ticket.to_vec());
        }
        Ok(())
    }

    fn pending_title_ids(&self) -> io::Result<Vec<u64>> {
        Ok(self.pending.clone())
    }
}

/// A fresh empty card's folder.
fn root(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/unused-unit").join(name)
}

/// A fresh empty card, and a state with `settings`.
fn card(name: &str, settings: &Settings) -> (HostFs, Arc<State>) {
    let root = root(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    (HostFs::new(&root).unwrap(), State::new(*settings))
}

fn unused(title: u64, id: u64) -> Unused {
    Unused { title, id, size: (SIGNATURE_BYTES + DATA_BYTES) as u32, console: 0, account: 0 }
}

fn tied(title: u64, id: u64, console: u32) -> Unused {
    Unused { console, ..unused(title, id) }
}

/// How the sweep's jobs ended, with their undo entries.
fn ends(state: &State) -> Vec<(JobEnd, Option<u32>)> {
    let ended = |finished: Finished| match finished {
        Finished::Job(job) if job.job.subject == crate::state::Subject::UnusedTickets => Some((job.end, job.undo)),
        _ => None,
    };
    state.finished().into_iter().filter_map(ended).collect()
}

fn lines(state: &State) -> Vec<String> {
    state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(lang::Language::DEFAULT.locale())).collect())
}

#[test]
fn only_tickets_of_games_in_use_nowhere_are_offered_purchases_apart() {
    let console = Console {
        unlisted: vec![8],
        ..Console::with(
            &[(ON_SD, Media::Sd), (ON_NAND, Media::Nand)],
            &[
                (ON_SD, 1, 0),
                (ON_NAND, 2, 0),
                (SYSTEM_APP, 3, 0),
                (GONE, 4, 0),
                (GONE_UPDATE, 5, 0),
                (BOUGHT, 6, OWN),
                (BOUGHT, 7, 0),
                (UNREAD, 8, OWN),
            ],
        )
    };
    let found = survey(&console).unwrap();
    assert_eq!(found.plain, [unused(GONE, 4), unused(BOUGHT, 7), unused(GONE_UPDATE, 5)]);
    assert_eq!(found.purchases, [tied(BOUGHT, 6, OWN)]);
    assert_eq!(found.unreadable, [unused(UNREAD, 8)]);
    assert_eq!(found.len(), 4);
}

#[test]
fn a_purchase_made_on_another_console_is_asked_apart() {
    let console = Console::with(&[(ON_SD, Media::Sd)], &[(BOUGHT, 6, OTHER)]);
    let found = survey(&console).unwrap();
    assert_eq!((found.plain, found.purchases), (vec![], vec![tied(BOUGHT, 6, OTHER)]));
}

#[test]
fn a_ticket_bought_with_an_account_on_no_console_is_a_purchase() {
    let console = Console::bought(&[(ON_SD, Media::Sd)], &[(BOUGHT, 6)]);
    let found = survey(&console).unwrap();
    assert_eq!(found.purchases, [Unused { account: ACCOUNT, ..unused(BOUGHT, 6) }]);
    assert!(found.plain.is_empty());
}

#[test]
fn a_ticket_read_only_through_an_export_stays() {
    let console = Console { exported: vec![4], ..Console::with(&[(ON_SD, Media::Sd)], &[(GONE, 4, 0)]) };
    let found = survey(&console).unwrap();
    assert_eq!((found.len(), found.unreadable), (0, vec![unused(GONE, 4)]));
}

#[test]
fn dlc_rights_and_updates_of_a_game_still_installed_are_not_offered() {
    let dlc = title_id::with_high(BOUGHT, title_id::DLC);
    let update = title_id::with_high(BOUGHT, title_id::UPDATE);
    let tickets = [(BOUGHT, 6, OWN), (dlc, 9, OWN), (update, 10, 0)];
    let console = Console::with(&[(BOUGHT, Media::Sd)], &tickets);
    assert!(survey(&console).unwrap().is_empty());
    let only_dlc = Console::with(&[(ON_SD, Media::Sd), (dlc, Media::Sd)], &tickets);
    assert!(survey(&only_dlc).unwrap().is_empty());
}

#[test]
fn a_pending_install_or_an_inserted_card_keeps_its_tickets() {
    let tickets = [(BOUGHT, 6, 0), (CARD, 11, 0), (GONE, 4, 0)];
    let console =
        Console { pending: vec![BOUGHT], ..Console::with(&[(ON_SD, Media::Sd), (CARD, Media::GameCard)], &tickets) };
    assert_eq!(survey(&console).unwrap().plain, [unused(GONE, 4)]);
}

#[test]
fn an_sd_card_that_lists_no_titles_offers_nothing_and_says_why() {
    let console = Console::with(&[(ON_NAND, Media::Nand)], &[(GONE, 4, 0)]);
    let refused = survey(&console).unwrap_err();
    assert_eq!(Failure::carried(&refused), Some(Failure::NoSdTitles));
    let nothing = Console::with(&[(ON_NAND, Media::Nand)], &[(ON_NAND, 2, 0), (SYSTEM_APP, 3, 0)]);
    assert!(survey(&nothing).unwrap().is_empty());
}

#[test]
fn a_debug_look_logs_lengths_and_a_match_never_the_ticket() {
    let installed = [(ON_SD, Media::Sd), (CARD, Media::GameCard), (ON_NAND, Media::Nand)];
    let console = Console {
        pending: vec![GONE],
        short: vec![3],
        ..Console::with(&installed, &[(ON_SD, 2, OWN), (ON_NAND, 3, 0), (GONE, 4, 0)])
    };
    let state = State::new(Settings { is_debug: true, ..Settings::default() });
    log_stats(&console, &state);
    let size = signed(ON_SD, 2, OWN).len();
    let looked = [
        format!("STAT ticket 0004000000126300: record {size}, list {size}, AM {size}, export same yes"),
        format!("STAT ticket 000480044B414C45: record {}, list {size}, AM {size}, export same no", size - 16),
        "STAT pending installs: SD 1, NAND -".to_string(),
    ];
    assert_eq!(lines(&state), looked);
}

#[test]
fn an_uninstall_leaves_the_ticket_and_the_sweep_offers_it() {
    let console = Console::with(&[(ON_SD, Media::Sd), (GONE, Media::Sd)], &[(ON_SD, 1, 0), (GONE, 4, 0)]);
    assert!(survey(&console).unwrap().is_empty());
    let state = State::new(Settings::default());
    let part = crate::titles::Removal { id: GONE, media: Media::Sd, size: 0, name: "Gone".into() };
    crate::titles::uninstall(&console, &state, "Gone", &[part]).unwrap();
    assert_eq!(console.ids(), [1, 4]);
    assert_eq!(survey(&console).unwrap().plain, [unused(GONE, 4)]);
}
