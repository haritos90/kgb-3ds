//! Browser sessions: a token for each sign-in.

use std::io;
use std::net::IpAddr;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use super::{Proven, State};
use crate::config::is_same_secret;
use crate::failure::Failure;
use crate::lock::LockExt;
use crate::period::NAND_SESSION_IDLE;

/// Bytes in a browser session's token.
const TOKEN_BYTES: usize = 16;
/// Sessions kept for each realm; the least used goes first.
const MAX_SESSIONS: usize = 16;

/// What a PIN opens; the NAND PIN opens both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Realm {
    /// Everything but NAND.
    Normal,
    Nand,
}

impl Realm {
    /// Sign-in looks for the NAND PIN first.
    pub(crate) const ALL: [Realm; 2] = [Realm::Nand, Realm::Normal];
}

/// The counts a sign-in reads before it is judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Era {
    pub(super) access: u32,
    /// How often NAND access went on or off.
    nand_access: u32,
}

impl Era {
    /// Whether what was judged in `self` stands in `current`.
    pub(super) fn stands(self, realm: Realm, current: Era) -> bool {
        // NAND access moves its own realm only.
        self.access == current.access && (realm == Realm::Normal || self.nand_access == current.nand_access)
    }

    /// Whether `self` is no older than `current`, for `realm`.
    fn is_since(self, realm: Realm, current: Era) -> bool {
        self.access >= current.access && (realm == Realm::Normal || self.nand_access >= current.nand_access)
    }
}

/// One browser's sign-in: its era and its cookie.
struct Session {
    era: Era,
    token: String,
    used: Instant,
}

impl Session {
    fn is_live(&self, realm: Realm, current: Era, now: Instant) -> bool {
        self.era.stands(realm, current) && self.is_fresh(realm, now)
    }

    /// Kept beside `current`, which may be stale: newer ones stay.
    fn is_kept(&self, realm: Realm, current: Era, now: Instant) -> bool {
        self.era.is_since(realm, current) && self.is_fresh(realm, now)
    }

    fn is_fresh(&self, realm: Realm, now: Instant) -> bool {
        realm == Realm::Normal || now.saturating_duration_since(self.used) < NAND_SESSION_IDLE
    }
}

/// The sessions of both realms.
#[derive(Default)]
pub(super) struct Sessions {
    normal: Mutex<Vec<Session>>,
    nand: Mutex<Vec<Session>>,
}

impl Sessions {
    fn of(&self, realm: Realm) -> MutexGuard<'_, Vec<Session>> {
        match realm {
            Realm::Normal => self.normal.locked(),
            Realm::Nand => self.nand.locked(),
        }
    }

    /// A new token for a browser signed in under `judged`.
    fn open(
        &self,
        realm: Realm,
        judged: Era,
        current: Era,
        random: impl FnOnce(&mut [u8]) -> io::Result<()>,
        now: Instant,
    ) -> io::Result<String> {
        let mut bytes = [0u8; TOKEN_BYTES];
        random(&mut bytes)?;
        let token = format!("{:032x}", u128::from_be_bytes(bytes));
        let mut sessions = self.of(realm);
        sessions.retain(|session| session.is_kept(realm, current, now));
        // Judged before a move: dead, so kept nowhere.
        if !judged.stands(realm, current) {
            return Ok(token);
        }
        if sessions.len() >= MAX_SESSIONS
            && let Some(least) = (0..sessions.len()).min_by_key(|&at| sessions[at].used)
        {
            sessions.swap_remove(least);
        }
        sessions.push(Session { era: judged, token: token.clone(), used: now });
        Ok(token)
    }

    /// Whether `token` is live in `current`; marks it used.
    fn is_open(&self, realm: Realm, current: Era, token: &str, now: Instant) -> bool {
        let mut sessions = self.of(realm);
        sessions.retain(|session| session.is_kept(realm, current, now));
        let is_it = |session: &&mut Session| {
            session.is_live(realm, current, now) && is_same_secret(session.token.as_bytes(), token.as_bytes())
        };
        sessions.iter_mut().find(is_it).map(|session| session.used = now).is_some()
    }

    /// The live sessions of both realms in `current`.
    fn count(&self, current: Era, now: Instant) -> usize {
        let live = |realm| self.of(realm).iter().filter(|session| session.is_live(realm, current, now)).count();
        Realm::ALL.into_iter().map(live).sum()
    }

    /// Signs out the browser holding `token`.
    fn end(&self, realm: Realm, token: &str) {
        self.of(realm).retain(|session| !is_same_secret(session.token.as_bytes(), token.as_bytes()));
    }

    /// Signs out every browser of `realm`.
    pub(super) fn end_all(&self, realm: Realm) {
        self.of(realm).clear();
    }
}

impl State {
    /// The access number tickets begin under.
    pub(super) fn access(&self) -> u32 {
        self.access.load(Ordering::Acquire)
    }

    /// The era a sign-in reads before judging its PIN.
    pub(crate) fn era(&self) -> Era {
        Era { access: self.access(), nand_access: self.nand_turn() }
    }

    /// Fails once a move ended the NAND sign-ins of `era`.
    pub(crate) fn check_nand(&self, era: Era) -> io::Result<()> {
        if era.stands(Realm::Nand, self.era()) {
            return Ok(());
        }
        Err(Failure::Cancelled.io(io::ErrorKind::Interrupted))
    }

    /// Notes what `ip` showed, unless `judged` moved since.
    pub(crate) fn admit(&self, ip: IpAddr, shown: Proven, judged: Era) {
        self.throttle.admit_while(ip, shown, Instant::now(), || judged.stands(shown.realm, self.era()));
    }

    /// Ends sessions, NAND reads, tickets, proofs, pictures made before.
    pub(super) fn move_access(&self) {
        self.access.fetch_add(1, Ordering::AcqRel);
        self.cancel_nand_reads();
        self.tickets.clear();
        self.throttle.forget_proofs();
        self.follow_access();
    }

    /// A new cookie for a browser signed in under `judged`.
    pub(crate) fn open_session(
        &self,
        realm: Realm,
        judged: Era,
        random: impl FnOnce(&mut [u8]) -> io::Result<()>,
    ) -> io::Result<String> {
        self.sessions.open(realm, judged, self.era(), random, Instant::now())
    }

    /// Whether `token` is a live cookie of `realm`.
    pub(crate) fn is_session(&self, realm: Realm, token: &str) -> bool {
        self.sessions.is_open(realm, self.era(), token, Instant::now())
    }

    /// Signs out the browser whose cookie is `token`.
    pub(crate) fn end_session(&self, realm: Realm, token: &str) {
        self.sessions.end(realm, token);
    }

    /// How many browsers and NAND programs are signed in.
    pub fn signed_in(&self) -> usize {
        self.sessions.count(self.era(), Instant::now()) + self.count_programs()
    }

    /// Ends sessions, links and the pause; how many were in.
    pub fn sign_out_all(&self) -> usize {
        let count = self.signed_in();
        Realm::ALL.into_iter().for_each(|realm| self.spend_pins(realm));
        self.move_access();
        // Only the console presses it: let every new device in.
        self.throttle.clear_all();
        Realm::ALL.into_iter().for_each(|realm| self.sessions.end_all(realm));
        count
    }
}

/// Draws every byte as `with`.
#[cfg(test)]
pub(super) fn filled(with: u8) -> impl FnOnce(&mut [u8]) -> io::Result<()> {
    move |bytes| {
        bytes.fill(with);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::period::NAND_SESSION_IDLE;

    /// The era the tests sign in under.
    const ERA: Era = Era { access: 3, nand_access: 0 };
    /// After Sign out all, or PIN off and on.
    const MOVED: Era = Era { access: 4, ..ERA };

    fn open(sessions: &Sessions, realm: Realm, fill: u8, now: Instant) -> String {
        sessions.open(realm, ERA, ERA, filled(fill), now).unwrap()
    }

    #[test]
    fn each_sign_in_has_its_own_token_and_ends_alone() {
        let (sessions, now) = (Sessions::default(), Instant::now());
        let (first, second) = (open(&sessions, Realm::Normal, 1, now), open(&sessions, Realm::Normal, 2, now));
        assert!(first != second && sessions.is_open(Realm::Normal, ERA, &first, now));
        sessions.end(Realm::Normal, &first);
        assert!(
            !sessions.is_open(Realm::Normal, ERA, &first, now) && sessions.is_open(Realm::Normal, ERA, &second, now)
        );
        assert!(!sessions.is_open(Realm::Nand, ERA, &second, now));
    }

    #[test]
    fn nand_sessions_end_when_idle_and_normal_ones_stay() {
        let (sessions, now) = (Sessions::default(), Instant::now());
        let nand = open(&sessions, Realm::Nand, 3, now);
        let normal = open(&sessions, Realm::Normal, 4, now);
        let soon = now + NAND_SESSION_IDLE / 2;
        assert!(sessions.is_open(Realm::Nand, ERA, &nand, soon));
        assert!(sessions.is_open(Realm::Nand, ERA, &nand, soon + NAND_SESSION_IDLE / 2));
        let idle = soon + NAND_SESSION_IDLE * 2;
        assert!(
            !sessions.is_open(Realm::Nand, ERA, &nand, idle) && sessions.is_open(Realm::Normal, ERA, &normal, idle)
        );
    }

    #[test]
    fn the_least_used_session_makes_room() {
        let (sessions, now) = (Sessions::default(), Instant::now());
        let tokens: Vec<String> =
            (0..=MAX_SESSIONS as u8).map(|n| open(&sessions, Realm::Normal, n + 1, now)).collect();
        assert!(!sessions.is_open(Realm::Normal, ERA, &tokens[0], now));
        assert!(tokens[1..].iter().all(|token| sessions.is_open(Realm::Normal, ERA, token, now)));
    }

    #[test]
    fn a_session_lives_under_its_access_number_only_and_never_idles_out() {
        let (sessions, now) = (Sessions::default(), Instant::now());
        let token = open(&sessions, Realm::Normal, 5, now);
        let nand = open(&sessions, Realm::Nand, 6, now);
        assert_eq!(sessions.count(ERA, now), 2);
        // Days later it still opens: normal ones never idle out.
        let later = now + NAND_SESSION_IDLE * 400;
        assert!(sessions.is_open(Realm::Normal, ERA, &token, later));
        assert!(!sessions.is_open(Realm::Normal, MOVED, &token, later));
        assert!(!sessions.is_open(Realm::Nand, MOVED, &nand, now));
        assert_eq!((sessions.count(MOVED, now), sessions.count(ERA, now)), (0, 0));
        // NAND access moving ends NAND sessions only.
        let (token, nand) = (open(&sessions, Realm::Normal, 7, now), open(&sessions, Realm::Nand, 8, now));
        let nand_moved = Era { nand_access: 1, ..ERA };
        assert!(sessions.is_open(Realm::Normal, nand_moved, &token, now));
        assert!(!sessions.is_open(Realm::Nand, nand_moved, &nand, now));
    }

    #[test]
    fn a_sign_in_judged_before_a_move_ends_no_session_opened_since() {
        let state = State::new(crate::config::Settings::default());
        let before = state.era();
        state.sign_out_all();
        let after = state.open_session(Realm::Normal, state.era(), filled(1)).unwrap();
        let dead = state.open_session(Realm::Normal, before, filled(2)).unwrap();
        assert!(state.is_session(Realm::Normal, &after) && !state.is_session(Realm::Normal, &dead));
        // A stale reader ends no session opened since.
        let (sessions, now) = (Sessions::default(), Instant::now());
        let newer = sessions.open(Realm::Normal, MOVED, MOVED, filled(3), now).unwrap();
        assert!(!sessions.is_open(Realm::Normal, ERA, &newer, now));
        assert!(sessions.is_open(Realm::Normal, MOVED, &newer, now));
    }
}
