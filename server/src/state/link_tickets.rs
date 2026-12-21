//! Tickets: what a link carries in place of the PIN.

use std::io;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::config::{LinkLife, is_same_secret};
use crate::lock::LockExt;

/// The address's query key that carries a ticket.
pub(crate) const LINK_TICKET_QUERY: &str = "ticket";
/// Random bytes per ticket: 128 bits, as in a session.
const TICKET_BYTES: usize = 16;
/// Tickets alive at once; the longest kept goes first.
const MAX_TICKETS: usize = 4;

/// One link's key to a session, under one access number.
struct Ticket {
    access: u32,
    code: String,
    made: Instant,
    /// Its life when made, whatever the setting says later.
    life: Duration,
}

impl Ticket {
    /// The life left at `now`; none once it is spent.
    fn left(&self, now: Instant) -> Option<Duration> {
        self.life.checked_sub(now.saturating_duration_since(self.made)).filter(|left| !left.is_zero())
    }
}

/// An address that signs one browser in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInLink {
    address: String,
    ticket: Option<String>,
    /// Its ticket's life; none for a plain address.
    life: Option<LinkLife>,
}

impl SignInLink {
    /// What a QR code or a browser opens.
    pub fn address(&self) -> &str {
        &self.address
    }

    pub(super) fn plain(url: &str) -> SignInLink {
        SignInLink { address: format!("{url}/"), ticket: None, life: None }
    }

    pub(super) fn with(url: &str, ticket: String, life: LinkLife) -> SignInLink {
        SignInLink { address: format!("{url}/?{LINK_TICKET_QUERY}={ticket}"), ticket: Some(ticket), life: Some(life) }
    }

    /// How long its ticket works; none without one.
    pub fn life(&self) -> Option<LinkLife> {
        self.life
    }

    /// The ticket the address carries.
    pub(super) fn ticket(&self) -> Option<&str> {
        self.ticket.as_deref()
    }
}

/// Tickets that can still sign in, oldest first.
#[derive(Default)]
pub(super) struct LinkTickets {
    live: Mutex<Vec<Ticket>>,
}

impl LinkTickets {
    /// A new ticket under `access`; the cap drops the oldest.
    pub(super) fn make(
        &self,
        access: u32,
        life: Duration,
        random: impl FnOnce(&mut [u8]) -> io::Result<()>,
        now: Instant,
    ) -> io::Result<String> {
        let mut bytes = [0u8; TICKET_BYTES];
        random(&mut bytes)?;
        let code = format!("{:032x}", u128::from_be_bytes(bytes));
        let mut live = self.live.locked();
        live.retain(|ticket| ticket.access == access && ticket.code != code && ticket.left(now).is_some());
        if live.len() >= MAX_TICKETS {
            live.remove(0);
        }
        live.push(Ticket { access, code: code.clone(), made: now, life });
        Ok(code)
    }

    /// Whether `code` was live under `access`; spent either way.
    pub(super) fn spend(&self, access: u32, code: &str, now: Instant) -> bool {
        let mut live = self.live.locked();
        // Every ticket is compared: time never shows the match.
        let found = live.iter().enumerate().fold(None, |found, (at, ticket)| {
            if is_same_secret(ticket.code.as_bytes(), code.as_bytes()) { Some(at) } else { found }
        });
        let spent = found.map(|at| live.remove(at));
        live.retain(|ticket| ticket.left(now).is_some());
        spent.is_some_and(|ticket| ticket.access == access && ticket.left(now).is_some())
    }

    /// Drops every ticket.
    pub(super) fn clear(&self) {
        self.live.locked().clear();
    }

    /// The life `code` has left under `access`, if any.
    pub(super) fn left(&self, access: u32, code: &str, now: Instant) -> Option<Duration> {
        let live = self.live.locked();
        live.iter().find(|ticket| ticket.access == access && ticket.code == code).and_then(|ticket| ticket.left(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Pin, Settings};
    use crate::period::{LINK_TICKET_LIFE, PAGE_PIN_WINDOW};
    use crate::state::State;

    /// The access number tickets are made under.
    const ACCESS: u32 = 4;

    /// A draw of `fill` in every byte.
    fn filled(fill: u8) -> impl FnMut(&mut [u8]) -> io::Result<()> {
        move |bytes| {
            bytes.fill(fill);
            Ok(())
        }
    }

    fn made(tickets: &LinkTickets, fill: u8, now: Instant) -> String {
        tickets.make(ACCESS, LINK_TICKET_LIFE, filled(fill), now).unwrap()
    }

    #[test]
    fn a_ticket_is_128_random_bits_in_hex() {
        let tickets = LinkTickets::default();
        let code = tickets.make(ACCESS, LINK_TICKET_LIFE, filled(0xab), Instant::now());
        assert_eq!(code.unwrap(), "ab".repeat(TICKET_BYTES));
        assert_eq!(TICKET_BYTES * 8, 128);
        let failed = tickets.make(ACCESS, LINK_TICKET_LIFE, |_| Err(io::ErrorKind::Unsupported.into()), Instant::now());
        assert!(failed.is_err() && tickets.live.locked().len() == 1);
    }

    #[test]
    fn a_ticket_is_spent_once() {
        let (tickets, now) = (LinkTickets::default(), Instant::now());
        let code = made(&tickets, 1, now);
        assert!(tickets.spend(ACCESS, &code, now));
        assert!(!tickets.spend(ACCESS, &code, now));
        assert_eq!(tickets.left(ACCESS, &code, now), None);
    }

    #[test]
    fn a_ticket_lives_for_its_period_and_no_longer() {
        let (tickets, now) = (LinkTickets::default(), Instant::now());
        let code = made(&tickets, 2, now);
        assert_eq!(tickets.left(ACCESS, &code, now), Some(LINK_TICKET_LIFE));
        let last = now + LINK_TICKET_LIFE.saturating_sub(Duration::from_millis(1));
        assert_eq!(tickets.left(ACCESS, &code, last), Some(Duration::from_millis(1)));
        assert_eq!(tickets.left(ACCESS, &code, now + LINK_TICKET_LIFE), None);
        assert!(!tickets.spend(ACCESS, &code, now + LINK_TICKET_LIFE));
        let again = made(&tickets, 3, now);
        assert!(tickets.spend(ACCESS, &again, last));
    }

    #[test]
    fn every_life_the_setting_offers_is_the_life_a_ticket_has() {
        let (tickets, now) = (LinkTickets::default(), Instant::now());
        for life in LinkLife::ALL {
            let code = tickets.make(ACCESS, life.after(), filled(life.minutes() as u8), now).unwrap();
            assert_eq!(tickets.left(ACCESS, &code, now), Some(life.after()));
            let last = now + life.after().saturating_sub(Duration::from_secs(1));
            assert_eq!(tickets.left(ACCESS, &code, last), Some(Duration::from_secs(1)), "{life:?}");
            assert_eq!(tickets.left(ACCESS, &code, now + life.after()), None, "{life:?}");
        }
    }

    #[test]
    fn a_new_setting_applies_to_the_next_link_and_the_one_made_keeps_its_life() {
        let state = State::new(Settings { link_life: LinkLife::ALL[0], ..Settings::default() });
        let (url, now) = ("http://192.168.1.20", Instant::now());
        let short = state.sign_in_link(url, filled(1), now).unwrap();
        assert_eq!(short.life(), Some(LinkLife::ALL[0]));
        assert_eq!(state.link_left(&short, now), Some(Duration::from_mins(1)));
        state.edit_settings(|settings| settings.link_life = LinkLife::ALL[5]);
        let long = state.sign_in_link(url, filled(2), now).unwrap();
        assert_eq!((long.life(), state.link_left(&long, now)), (Some(LinkLife::ALL[5]), Some(Duration::from_mins(15))));
        let almost = now + Duration::from_secs(59);
        assert_eq!(state.link_left(&short, almost), Some(Duration::from_secs(1)));
        assert_eq!(state.link_left(&short, now + Duration::from_mins(1)), None);
        let last = now + Duration::from_secs(15 * 60 - 1);
        assert_eq!(state.link_left(&long, last), Some(Duration::from_secs(1)));
        assert_eq!(state.link_left(&long, now + Duration::from_mins(15)), None);
    }

    #[test]
    fn an_unknown_or_cut_ticket_is_refused_and_spends_nothing() {
        let (tickets, now) = (LinkTickets::default(), Instant::now());
        let code = made(&tickets, 0xcd, now);
        let flipped = format!("{}5", &code[..code.len() - 1]);
        let first = format!("5{}", &code[1..]);
        for wrong in ["", "0", &code[1..], &flipped, &first, &format!("{code}0"), &code.to_uppercase()] {
            assert!(!tickets.spend(ACCESS, wrong, now), "{wrong}");
        }
        assert!(tickets.spend(ACCESS, &code, now));
    }

    #[test]
    fn a_ticket_opens_only_under_the_access_number_it_was_made_for() {
        let (tickets, now) = (LinkTickets::default(), Instant::now());
        let code = made(&tickets, 6, now);
        assert_eq!(tickets.left(ACCESS + 1, &code, now), None);
        assert!(!tickets.spend(ACCESS + 1, &code, now));
        assert!(!tickets.spend(ACCESS, &code, now), "a refused ticket is gone");
    }

    #[test]
    fn at_most_a_few_tickets_live_and_the_oldest_goes_first() {
        let (tickets, now) = (LinkTickets::default(), Instant::now());
        let codes: Vec<String> = (0..=MAX_TICKETS as u8).map(|fill| made(&tickets, fill + 1, now)).collect();
        assert_eq!(tickets.live.locked().len(), MAX_TICKETS);
        assert!(!tickets.spend(ACCESS, &codes[0], now));
        assert!(codes[1..].iter().all(|code| tickets.spend(ACCESS, code, now)));
    }

    #[test]
    fn making_a_ticket_clears_the_ended_and_the_other_access_numbers() {
        let (tickets, now) = (LinkTickets::default(), Instant::now());
        let old = made(&tickets, 7, now);
        let later = now + LINK_TICKET_LIFE;
        let fresh = tickets.make(ACCESS + 1, LINK_TICKET_LIFE, filled(8), later).unwrap();
        assert_eq!(tickets.live.locked().len(), 1);
        assert!(!tickets.spend(ACCESS, &old, later) && tickets.spend(ACCESS + 1, &fresh, later));
    }

    #[test]
    fn the_same_draw_replaces_a_ticket_rather_than_doubling_it() {
        let (tickets, now) = (LinkTickets::default(), Instant::now());
        let (first, second) = (made(&tickets, 9, now), made(&tickets, 9, now));
        assert_eq!((first.as_str(), tickets.live.locked().len()), (second.as_str(), 1));
        assert!(tickets.spend(ACCESS, &first, now) && !tickets.spend(ACCESS, &second, now));
    }

    #[test]
    fn a_link_names_its_ticket_in_the_address() {
        let link = SignInLink::with("http://192.168.1.20", "ab".repeat(TICKET_BYTES), LinkLife::default());
        assert_eq!(link.address(), format!("http://192.168.1.20/?{LINK_TICKET_QUERY}={}", "ab".repeat(TICKET_BYTES)));
        assert_eq!((link.ticket(), link.life()), (Some("ab".repeat(TICKET_BYTES).as_str()), Some(LinkLife::default())));
        let plain = SignInLink::plain("http://192.168.1.20:8080");
        assert_eq!((plain.address(), plain.ticket(), plain.life()), ("http://192.168.1.20:8080/", None, None));
    }

    #[test]
    fn a_state_makes_links_that_live_with_their_tickets() {
        let state = State::new(Settings::default());
        state.show_screens(true);
        let (url, now) = ("http://192.168.1.20", Instant::now());
        let shown = state.page_pin(now, filled(0xcd)).unwrap().unwrap();
        let link = state.sign_in_link(url, filled(0xcd), now).unwrap();
        assert_eq!(link.address(), format!("{url}/?{LINK_TICKET_QUERY}={}", "cd".repeat(TICKET_BYTES)));
        assert!(!link.address().contains(shown.pin.as_str()));
        assert_eq!(state.link_left(&link, now), Some(LINK_TICKET_LIFE));
        assert_eq!(state.link_left(&link, now + LINK_TICKET_LIFE), None);
        let failed = state.sign_in_link(url, |_| Err(io::ErrorKind::Unsupported.into()), now);
        assert!(failed.is_err() && state.link_left(&link, now).is_some());
        assert!(state.spend_link_ticket(state.era(), link.ticket().unwrap()));
        assert_eq!(state.link_left(&link, now), None);
    }

    #[test]
    fn a_plain_link_needs_no_draw_and_ends_when_a_pin_is_turned_on() {
        let state = State::new(Settings { is_pin_enabled: false, ..Settings::default() });
        let draw: fn(&mut [u8]) -> io::Result<()> = |_| panic!("a plain address needs no draw");
        let link = state.sign_in_link("http://192.168.1.20:8080", draw, Instant::now()).unwrap();
        assert_eq!(link.address(), "http://192.168.1.20:8080/");
        assert_eq!(state.link_left(&link, Instant::now()), Some(Duration::MAX));
        state.edit_settings(|settings| settings.is_pin_enabled = true);
        assert_eq!(state.link_left(&link, Instant::now()), None);
    }

    #[test]
    fn ending_the_links_drops_every_ticket() {
        let state = State::new(Settings::default());
        let now = Instant::now();
        let links: Vec<_> =
            (1..=3).map(|fill| state.sign_in_link("http://192.168.1.20", filled(fill), now).unwrap()).collect();
        assert!(links.iter().all(|link| state.link_left(link, now).is_some()));
        state.end_links();
        assert!(links.iter().all(|link| state.link_left(link, now).is_none()));
        assert!(!state.spend_link_ticket(state.era(), links[0].ticket().unwrap()));
    }

    #[test]
    fn turning_the_pin_off_ends_the_tickets_and_no_other_change_does() {
        let state = State::new(Settings::default());
        let now = Instant::now();
        let live = |state: &State, fill| {
            let link = state.sign_in_link("http://192.168.1.20", filled(fill), now).unwrap();
            move |state: &State| state.link_left(&link, now).is_some()
        };
        let kept = live(&state, 1);
        state.edit_settings(|settings| settings.is_debug = !settings.is_debug);
        state.edit_settings(|settings| (settings.nand_pin, settings.is_nand_on) = (Pin::parse("135791"), true));
        state.edit_settings(|settings| (settings.has_app_password, settings.link_life) = (true, LinkLife::ALL[5]));
        // Page PINs turn; a ticket lives on.
        for window in 0..4u8 {
            let later = now + PAGE_PIN_WINDOW * u32::from(window);
            state.page_pin(later, filled(window)).unwrap();
        }
        assert!(kept(&state));
        // Off and on leaves none.
        state.edit_settings(|settings| settings.is_pin_enabled = false);
        assert!(!kept(&state));
        state.edit_settings(|settings| settings.is_pin_enabled = true);
        assert!(!kept(&state));
    }

    #[test]
    fn signing_every_browser_out_ends_the_tickets_too() {
        let state = State::new(Settings::default());
        let now = Instant::now();
        let link = state.sign_in_link("http://192.168.1.20", filled(9), now).unwrap();
        assert_eq!(state.sign_out_all(), 0);
        assert!(state.link_left(&link, now).is_none() && !state.spend_link_ticket(state.era(), link.ticket().unwrap()));
        let next = state.sign_in_link("http://192.168.1.20", filled(10), now).unwrap();
        assert!(state.spend_link_ticket(state.era(), next.ticket().unwrap()));
    }
}
