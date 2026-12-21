//! A title's tickets, and the selected one's card.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Key, List, Part, Slot, Tab, TicketFact, TicketList, TicketPanel, TicketPart, TicketRow, Tone,
    Top, TopScreen,
};
use ui::screens::{TICKET_LIST_ROWS, size};

use super::lists::{MONSTER, lone};
use super::{LONG_TITLE, fill, hints, language, own, text};

/// Shown for a value that does not apply.
const NONE: &str = "—";
const HUNTERS: u64 = 0x0004_0000_0012_6300;
const HUNTERS_UPDATE: u64 = 0x0004_000E_0012_6300;
const HUNTERS_DLC: u64 = 0x0004_008C_0012_6300;
/// This console's own ID, as the title manager gives it.
const THIS_CONSOLE: u32 = 0x0A1B_2C3D;
const ANOTHER_CONSOLE: u32 = 0x7B2C_3D4E;
const SHOP_TICKET_BYTES: u64 = 848;
const DLC_TICKET_BYTES: u64 = 1124;

/// What the exported ticket tells.
#[derive(Clone, Copy)]
struct Raw {
    console: u32,
    is_retail: bool,
    account: u32,
}

/// One ticket as the app reads it.
#[derive(Clone)]
struct Read {
    slot: Slot,
    part: Part,
    title: u64,
    id: u64,
    /// None when the export is refused.
    raw: Option<Raw>,
    version: &'static str,
    bytes: u64,
    launch_limit: Option<u8>,
    covers: String,
}

fn all_content() -> String {
    text(Label::ValueAllContent)
}

fn items(owned: u32, total: u32) -> String {
    fill(Label::ValueItemsOf, &[&owned.to_string(), &total.to_string()])
}

/// The four samples: shop, installer, update and DLC tickets.
fn board() -> [Read; 4] {
    let shop = Raw { console: THIS_CONSOLE, is_retail: true, account: 0x1A2B_3C4D };
    let base = Read {
        slot: Slot::Game,
        part: Part::Whole,
        title: HUNTERS,
        id: 0x0004_A1B2_C3D4_E5F6,
        raw: Some(shop),
        version: "1.0.0",
        bytes: SHOP_TICKET_BYTES,
        launch_limit: None,
        covers: all_content(),
    };
    let installed =
        Read { id: 0x0004_F000_0000_0001, raw: Some(Raw { console: 0, is_retail: false, account: 0 }), ..base.clone() };
    let update = Read {
        slot: Slot::Update,
        title: HUNTERS_UPDATE,
        id: 0x0004_B3C4_7A1C_0E22,
        raw: Some(Raw { console: 0, is_retail: true, account: 0 }),
        version: "1.2.0",
        ..base.clone()
    };
    let dlc = Read {
        slot: Slot::Dlc,
        part: Part::Partial,
        title: HUNTERS_DLC,
        id: 0x0004_C5D6_5F00_B1D2,
        raw: Some(Raw { console: ANOTHER_CONSOLE, account: 0x5E6F_7A8B, ..shop }),
        bytes: DLC_TICKET_BYTES,
        covers: items(14, 14),
        ..base.clone()
    };
    [base, installed, update, dlc]
}

/// The four samples when the console will not export them.
fn refused() -> Vec<Read> {
    board().into_iter().map(|read| Read { raw: None, ..read }).collect()
}

/// Such as "Matches" as success; `plain` is the uncoloured tone.
fn verdict(raw: Option<Raw>, plain: Tone) -> Option<(String, Tone)> {
    let (label, tone) = match raw?.console {
        0 => (Label::ConsoleUnrestricted, plain),
        THIS_CONSOLE => (Label::ConsoleMatches, Tone::Good),
        _ => (Label::ConsoleNoMatch, Tone::Warn),
    };
    Some((text(label), tone))
}

fn hex(id: Option<u32>) -> String {
    id.map_or_else(|| own(NONE), |id| format!("{id:08X}"))
}

fn row(read: &Read) -> TicketRow {
    let name = match read.slot {
        Slot::Game => Label::TicketBase,
        Slot::Update => Label::TicketUpdate,
        Slot::Dlc => Label::TicketDlc,
    };
    let (console, tone) = verdict(read.raw, Tone::Muted).unwrap_or_else(|| (own(NONE), Tone::Muted));
    TicketRow { slot: read.slot, part: read.part, name: text(name), id: format!("{:016X}", read.id), console, tone }
}

fn tickets(title: &str, reads: &[Read], cursor: usize, empty: Label) -> TopScreen {
    let total = reads.len();
    let summary = match total {
        0 => String::new(),
        n => language().locale().counted(Label::Tickets, n),
    };
    let first = cursor.saturating_sub(TICKET_LIST_ROWS - 1);
    let rows = reads.iter().skip(first).take(TICKET_LIST_ROWS).map(row).collect();
    let list = List { rows, cursor: (total > 0).then_some(cursor - first), first, total };
    let body = Top::Tickets(TicketList { title: own(title), summary, empty: text(empty), rows: list });
    TopScreen { hints: hints(&[(&[Key::B], &text(Label::HintBack))]), ..lone(body) }
}

fn fact(label: Label, value: String) -> TicketFact {
    TicketFact { label: text(label), value, verdict: String::new(), tone: Tone::Plain }
}

/// The ticket's card as the app builds it.
fn card(title: &str, read: &Read, position: &str) -> BottomScreen {
    let (verdict, tone) = verdict(read.raw, Tone::Plain).unwrap_or((String::new(), Tone::Plain));
    let console = TicketFact { verdict, tone, ..fact(Label::FactConsole, hex(read.raw.map(|raw| raw.console))) };
    let issuer = |raw: Raw| text(if raw.is_retail { Label::ValueRetail } else { Label::ValueOther });
    let limit = match read.launch_limit {
        None => text(Label::ValueNoLimit),
        Some(most) => language().locale().counted(Label::ValueLaunches, usize::from(most)),
    };
    let left = vec![
        fact(Label::FactTitleId, format!("{:016X}", read.title)),
        fact(Label::FactTicketId, format!("{:016X}", read.id)),
        console,
        fact(Label::FactAccount, hex(read.raw.map(|raw| raw.account).filter(|account| *account != 0))),
        fact(Label::FactLaunchLimit, limit),
    ];
    let right = vec![
        fact(Label::FactIssuedFor, own(read.version)),
        fact(Label::FactSize, size(read.bytes, language().locale())),
        fact(Label::FactIssuer, read.raw.map_or_else(|| own(NONE), issuer)),
        fact(Label::FactCovers, read.covers.clone()),
    ];
    let body = TicketPanel {
        name: own(title),
        part: Some(TicketPart { slot: read.slot, part: read.part }),
        position: own(position),
        left,
        right,
    };
    BottomScreen { tab: Tab::Titles, body: Bottom::TicketPanel(body), prompt: None, flow: None, held: None }
}

fn no_ticket() -> BottomScreen {
    let body = TicketPanel {
        name: text(Label::HeadTickets),
        part: None,
        position: String::new(),
        left: Vec::new(),
        right: Vec::new(),
    };
    BottomScreen { tab: Tab::Titles, body: Bottom::TicketPanel(body), prompt: None, flow: None, held: None }
}

/// The widest values each fact can take.
fn widest() -> Read {
    Read {
        slot: Slot::Dlc,
        part: Part::Partial,
        title: 0x0004_008C_0DDD_DD00,
        id: 0x0004_DDDD_DDDD_DDDD,
        raw: Some(Raw { console: 0, is_retail: true, account: 0xDDDD_DDDD }),
        version: "63.63.15",
        bytes: 1023,
        launch_limit: Some(u8::MAX),
        covers: items(999, 999),
    }
}

/// A homebrew CIA's lone ticket.
fn checkpoint() -> Read {
    Read {
        title: 0x0004_0000_00BC_B500,
        id: 0,
        raw: Some(Raw { console: 0, is_retail: true, account: 0 }),
        ..board()[0].clone()
    }
}

/// Ten tickets: the four samples, then six of one DLC.
fn many() -> Vec<Read> {
    let dlc = board()[3].clone();
    let common = Raw { console: 0, is_retail: true, account: 0 };
    let more =
        (1..=6).map(|i| Read { id: dlc.id + i, raw: if i % 2 == 0 { Some(common) } else { dlc.raw }, ..dlc.clone() });
    board().into_iter().chain(more).collect()
}

/// The widest rows: updates, then DLC, by ticket ID.
fn widest_rows() -> Vec<Read> {
    let dlc = widest();
    let update = Read { slot: Slot::Update, part: Part::Whole, title: 0x0004_000E_0DDD_DD00, ..dlc.clone() };
    let elsewhere = Raw { console: ANOTHER_CONSOLE, is_retail: true, account: 0 };
    let parts = std::iter::repeat_n(update, 20).chain(std::iter::repeat_n(dlc, 12));
    // IDs end in DDDDDDDD; their high halves count up.
    let each = |(i, read): (usize, Read)| Read {
        id: 0x0004_0000_DDDD_DDDD + ((i as u64) << 32),
        raw: if i % 2 == 0 { read.raw } else { Some(elsewhere) },
        ..read
    };
    parts.enumerate().map(each).collect()
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("titles-tickets", tickets(MONSTER, &board(), 0, Label::EmptyNoTickets)),
        ("titles-tickets-refused", tickets(MONSTER, &refused(), 3, Label::EmptyNoTickets)),
        ("titles-tickets-one", tickets("Checkpoint", &[checkpoint()], 0, Label::EmptyNoTickets)),
        ("titles-tickets-empty", tickets("Checkpoint", &[], 0, Label::EmptyNoTickets)),
        ("titles-tickets-loading", tickets(MONSTER, &[], 0, Label::EmptyLoading)),
        ("titles-tickets-many", tickets(LONG_TITLE, &many(), 9, Label::EmptyNoTickets)),
        ("titles-tickets-widest", tickets(LONG_TITLE, &widest_rows(), 23, Label::EmptyNoTickets)),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let [base, installed, update, dlc] = board();
    let refused = refused();
    vec![
        ("titles-ticket", card(MONSTER, &base, "1 of 4")),
        ("titles-ticket-unrestricted", card(MONSTER, &installed, "2 of 4")),
        ("titles-ticket-update", card(MONSTER, &update, "3 of 4")),
        ("titles-ticket-no-match", card(MONSTER, &dlc, "4 of 4")),
        ("titles-ticket-refused", card(MONSTER, &refused[3], "4 of 4")),
        ("titles-ticket-widest", card(LONG_TITLE, &widest(), "32 of 32")),
        ("titles-ticket-empty", no_ticket()),
    ]
}
