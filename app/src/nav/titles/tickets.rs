//! The selected family's tickets: list above, ticket below. Read only.

use std::time::Instant;

use server::platform::{Covers, Issuer, RawTicket, Ticket, Tie};
use server::title_id::Slot;
use server::titles::Family;
use server::titles::tickets;
use server::version::Version;
use ui::Label;
use ui::model::{Bottom, Key, List, Part, TicketFact, TicketList, TicketPanel, TicketPart, TicketRow, Tone, Top};
use ui::screens::TICKET_LIST_ROWS;

use super::panel::{self, NONE};
use super::{Page, State};
use crate::app::App;
use crate::language;
use crate::nav::lane::Lane;
use crate::nav::{Keys, RowCursor};
use crate::period::RETRY_PAUSE;

/// A family's tickets, once read.
struct Read {
    family: u64,
    tickets: Vec<Ticket>,
}

#[derive(Default)]
pub struct Tickets {
    lane: Lane<Read>,
    /// The last family read.
    known: Option<Read>,
    /// The earliest the next reading starts.
    pause: Option<Instant>,
    /// Readings taken, so pages built from them follow.
    readings: u32,
    pub cursor: RowCursor,
}

impl Tickets {
    /// `family`'s tickets, once read.
    pub fn of(&self, family: u64) -> Option<&[Ticket]> {
        self.known.as_ref().filter(|read| read.family == family).map(|read| read.tickets.as_slice())
    }

    pub fn forget(&mut self) {
        self.known = None;
        self.readings = self.readings.wrapping_add(1);
    }

    pub fn readings(&self) -> u32 {
        self.readings
    }

    /// Takes a finished reading; starts one for `family` if needed.
    pub fn prepare(&mut self, app: &App, family: u64) {
        if let Some(read) = self.lane.take() {
            self.known = Some(read);
            self.readings = self.readings.wrapping_add(1);
        }
        let is_paused = self.pause.is_some_and(|until| Instant::now() < until);
        if self.of(family).is_some() || !self.lane.is_free() || is_paused {
            return;
        }
        let (plat, titles) = (app.plat.clone(), tickets::family_titles(family));
        let job = move || Read { family, tickets: tickets::grouped(plat.tickets(&titles)) };
        self.pause = (!self.lane.start(app, job)).then(|| Instant::now() + RETRY_PAUSE);
    }
}

fn slot(slot: Slot) -> ui::model::Slot {
    match slot {
        Slot::Game => ui::model::Slot::Game,
        Slot::Update => ui::model::Slot::Update,
        Slot::Dlc => ui::model::Slot::Dlc,
    }
}

/// The part's state, as in the family's row.
fn part(family: &Family, of: Slot) -> Part {
    let at = Slot::ALL.iter().position(|each| *each == of).unwrap_or_default();
    panel::part(family.parts()[at])
}

/// Such as "Matches" in `Good`; `plain` is the neutral tone.
fn verdict(console: Tie, plain: Tone) -> Option<(String, Tone)> {
    let (label, tone) = match console {
        Tie::Matches => (Label::ConsoleMatches, Tone::Good),
        Tie::NoMatch => (Label::ConsoleNoMatch, Tone::Warn),
        Tie::Unrestricted => (Label::ConsoleUnrestricted, plain),
        Tie::Unknown => return None,
    };
    Some((language::string(label), tone))
}

/// Eight hex digits, or a dash.
fn hex(id: Option<u32>) -> String {
    id.map_or_else(|| NONE.to_string(), |id| format!("{id:08X}"))
}

fn row(family: &Family, ticket: &Ticket) -> TicketRow {
    let name = match ticket.slot() {
        Slot::Game => Label::TicketBase,
        Slot::Update => Label::TicketUpdate,
        Slot::Dlc => Label::TicketDlc,
    };
    let (console, tone) = verdict(ticket.console, Tone::Muted).unwrap_or_else(|| (NONE.to_string(), Tone::Muted));
    TicketRow {
        slot: slot(ticket.slot()),
        part: part(family, ticket.slot()),
        name: language::string(name),
        id: format!("{:016X}", ticket.id),
        console,
        tone,
    }
}

fn fact(label: Label, value: String) -> TicketFact {
    TicketFact { label: language::string(label), value, verdict: String::new(), tone: Tone::Plain }
}

/// The ticket's console ID, then whether it is this console's.
fn console(ticket: &Ticket) -> TicketFact {
    let (verdict, tone) = verdict(ticket.console, Tone::Plain).unwrap_or((String::new(), Tone::Plain));
    TicketFact { verdict, tone, ..fact(Label::FactConsole, hex(ticket.raw.map(|raw| raw.console))) }
}

fn issuer(ticket: &Ticket) -> String {
    let label = |raw: RawTicket| match raw.issuer {
        Issuer::Retail => Label::ValueRetail,
        Issuer::Other => Label::ValueOther,
    };
    ticket.raw.map_or_else(|| NONE.to_string(), |raw| language::string(label(raw)))
}

/// Such as "14 of 14" for DLC.
fn covers(ticket: &Ticket) -> String {
    match ticket.covers {
        Covers::All => language::string(Label::ValueAllContent),
        Covers::Items(items) => language::fill(
            Label::ValueItemsOf,
            &[&language::count(u64::from(items.owned)), &language::count(u64::from(items.total))],
        ),
        Covers::Unknown => NONE.to_string(),
    }
}

/// IDs, console, account and limit; then version, size, issuer, covers.
fn panel_of(family: &Family, ticket: &Ticket, position: String) -> TicketPanel {
    let limit = ticket.launch_limit.map_or_else(
        || language::string(Label::ValueNoLimit),
        |most| language::counted(Label::ValueLaunches, usize::from(most)),
    );
    let account = ticket.raw.map(|raw| raw.account).filter(|account| *account != 0);
    let left = vec![
        fact(Label::FactTitleId, format!("{:016X}", ticket.title)),
        fact(Label::FactTicketId, format!("{:016X}", ticket.id)),
        console(ticket),
        fact(Label::FactAccount, hex(account)),
        fact(Label::FactLaunchLimit, limit),
    ];
    let right = vec![
        fact(Label::FactIssuedFor, Version::of_title(ticket.version).to_string()),
        fact(Label::FactSize, language::size(u64::from(ticket.size))),
        fact(Label::FactIssuer, issuer(ticket)),
        fact(Label::FactCovers, covers(ticket)),
    ];
    let part = Some(TicketPart { slot: slot(ticket.slot()), part: part(family, ticket.slot()) });
    TicketPanel { name: family.name.clone(), part, position, left, right }
}

impl State {
    /// The selected family's tickets, once read.
    fn listed(&self) -> Option<&[Ticket]> {
        self.selected_family().and_then(|family| self.tickets.of(family))
    }

    /// Keeps the ticket cursor on screen.
    pub(super) fn fit_tickets(&mut self) {
        let total = self.listed().map_or(0, <[_]>::len);
        self.tickets.cursor.fit(total, TICKET_LIST_ROWS);
    }

    /// Up and Down move, Left and Right page, B returns.
    pub(super) fn tickets_input(&mut self, keys: &Keys) {
        if keys.is_pressed(Key::B) {
            self.page = Page::Menu;
            return;
        }
        let total = self.listed().map_or(0, <[_]>::len);
        self.tickets.cursor.step(keys.up_down, total, TICKET_LIST_ROWS);
        self.tickets.cursor.page(keys.side, total, TICKET_LIST_ROWS);
    }

    pub(super) fn tickets_top(&self) -> Top {
        let family = self.current();
        let listed = self.listed();
        let total = listed.map_or(0, <[_]>::len);
        let summary = match total {
            0 => String::new(),
            count => language::counted(Label::Tickets, count),
        };
        let rows = match family.zip(listed) {
            Some((family, listed)) => self.tickets.cursor.list(total, TICKET_LIST_ROWS, |i| row(family, &listed[i])),
            None => List { rows: Vec::new(), cursor: None, first: 0, total: 0 },
        };
        Top::Tickets(TicketList {
            title: family.map_or_default(|family| family.name.clone()),
            summary,
            empty: language::string(if listed.is_some() { Label::EmptyNoTickets } else { Label::EmptyLoading }),
            rows,
        })
    }

    pub(super) fn tickets_bottom(&self) -> Bottom {
        let listed = self.listed().unwrap_or_default();
        let at = self.tickets.cursor.cursor().min(listed.len().saturating_sub(1));
        let body = match self.current().zip(listed.get(at)) {
            Some((family, ticket)) => {
                let position = language::fill(
                    Label::TicketPosition,
                    &[&language::count(at as u64 + 1), &language::count(listed.len() as u64)],
                );
                panel_of(family, ticket, position)
            }
            None => TicketPanel {
                name: language::string(Label::HeadTickets),
                part: None,
                position: String::new(),
                left: Vec::new(),
                right: Vec::new(),
            },
        };
        Bottom::TicketPanel(body)
    }
}
