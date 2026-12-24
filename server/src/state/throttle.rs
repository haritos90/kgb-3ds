//! Wrong PINs: an address is locked, then all wait.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{Note, Realm};
use crate::lock::LockExt;
use crate::period::{PIN_FAILURE_FADE, PIN_FIRST_LOCK, PIN_FIRST_PAUSE, PIN_LONGEST_LOCK, PIN_LONGEST_PAUSE};

/// Wrong PINs an address may make before it is locked.
const FREE_FAILURES: u32 = 5;
/// Wrong PINs from all addresses before new ones wait.
const FREE_FAILURES_OF_ALL: u32 = 10;
/// Addresses remembered at most; the stalest goes first.
const MAX_ADDRESSES: usize = 64;
/// Refusal lines a window, of every kind together.
const TOLD_PER_WINDOW: usize = 8;

/// Wrong PINs, of one address or of all.
struct Strikes {
    /// When every wrong PIN counted so far is forgiven.
    clear_at: Instant,
    /// Last heard from, a repeat included.
    last: Instant,
    locked_until: Instant,
    /// The last wrong PIN and its window, hashed.
    guess: Option<u64>,
}

impl Strikes {
    fn none(now: Instant) -> Strikes {
        Strikes { clear_at: now, last: now, locked_until: now, guess: None }
    }

    /// Wrong PINs not forgiven by `now`.
    fn failures(&self, now: Instant) -> u32 {
        let left = self.clear_at.saturating_duration_since(now).as_nanos();
        u32::try_from(left.div_ceil(PIN_FAILURE_FADE.as_nanos())).unwrap_or(u32::MAX)
    }

    /// Counts one more; past `free` a doubling wait begins.
    fn count(&mut self, now: Instant, free: u32, first: Duration, longest: Duration) -> u32 {
        self.clear_at = self.clear_at.max(now) + PIN_FAILURE_FADE;
        self.last = now;
        let past_free = self.failures(now).saturating_sub(free);
        if past_free > 0 {
            self.locked_until = now + doubled(first, past_free, longest);
        }
        past_free
    }

    /// Takes `failures` out, as if forgiven long ago.
    fn forgive(&mut self, failures: u32, now: Instant) {
        let earlier = self.clear_at.checked_sub(PIN_FAILURE_FADE.saturating_mul(failures));
        self.clear_at = earlier.unwrap_or(now).max(now);
    }

    /// Whether nothing of it matters any more.
    fn is_spent(&self, now: Instant) -> bool {
        self.clear_at.max(self.locked_until).max(self.last + PIN_FAILURE_FADE) <= now
    }
}

/// What an address proved, and when it last did.
struct Proof {
    realm: Realm,
    at: Instant,
}

/// What a right PIN or ticket does for its address.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Proven {
    pub realm: Realm,
    /// No PIN is left to guess past it.
    pub is_widest: bool,
    /// The address's wrong PINs are forgotten.
    pub forgives: bool,
}

/// What a wrong PIN led to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Struck {
    /// The address's wrong PINs not yet forgiven.
    pub failures: u32,
    /// The address's first lock began.
    pub is_first_lock: bool,
    /// The pause for all new addresses began.
    pub is_first_pause: bool,
}

/// The addresses behind `all`, as guessers at one realm's PIN.
#[derive(Default)]
struct Guessers {
    known: HashSet<IpAddr>,
    /// Joined one guesser with one typo: it may try again.
    retrying: Option<IpAddr>,
}

impl Guessers {
    /// Whether the pause for all holds `ip` back.
    fn hold(&self, ip: IpAddr) -> bool {
        // One address's wrong PINs lock only that address.
        (self.known.len() > 1 || self.known.contains(&ip)) && self.retrying != Some(ip)
    }

    /// Adds `ip` after its `failures`th wrong PIN.
    fn add(&mut self, ip: IpAddr, failures: u32) {
        if failures == 1 && self.known.len() == 1 && !self.known.contains(&ip) {
            self.retrying = Some(ip);
        }
        if self.known.len() < MAX_ADDRESSES {
            self.known.insert(ip);
        }
    }

    /// `ip` tried again, or needs no second try.
    fn end_retry(&mut self, ip: IpAddr) {
        self.retrying.take_if(|retrying| *retrying == ip);
    }

    fn remove(&mut self, ip: IpAddr) {
        self.known.remove(&ip);
        self.end_retry(ip);
    }
}

#[derive(Default)]
struct Book {
    addresses: HashMap<IpAddr, Strikes>,
    /// Addresses that last showed a right PIN or ticket.
    proven: HashMap<IpAddr, Proof>,
    all: Option<Strikes>,
    /// Held from the page; any proof takes its address out.
    normal: Guessers,
    /// Held from NAND; the page PIN takes none out.
    nand: Guessers,
}

impl Book {
    /// When the pause for all ends, if it holds `ip`.
    fn pause(&self, ip: IpAddr, realm: Realm) -> Option<Instant> {
        let guessers = match realm {
            Realm::Normal => &self.normal,
            Realm::Nand => &self.nand,
        };
        self.all.as_ref().map(|all| all.locked_until).filter(|_| guessers.hold(ip))
    }

    /// Whether the pause for all, at `past_free`, holds new addresses.
    fn is_pausing(&self, past_free: u32) -> bool {
        past_free > 0 && self.nand.known.len() > 1
    }

    /// The wait before `ip`'s PIN for `needed` is read.
    fn wait(&self, ip: IpAddr, needed: Realm, now: Instant) -> Option<Duration> {
        let own = self.addresses.get(&ip).map(|strikes| strikes.locked_until);
        // A proof passes the pause until its holder's wrong PIN.
        let is_proven = self.proven.get(&ip).is_some_and(|proof| proof.realm >= needed);
        let of_all = self.pause(ip, needed).filter(|_| !is_proven);
        let until = own.into_iter().chain(of_all).max()?;
        Some(until.saturating_duration_since(now)).filter(|left| !left.is_zero())
    }

    /// What `ip`'s PIN may open; past a pause, its proof.
    fn reach(&self, ip: IpAddr, now: Instant) -> Realm {
        if self.pause(ip, Realm::Nand).is_none_or(|until| until <= now) {
            return Realm::Nand;
        }
        self.proven.get(&ip).map_or(Realm::Normal, |proof| proof.realm)
    }

    /// Counts `ip`'s wrong PIN, `guess` hashed; none when repeated.
    fn strike(&mut self, ip: IpAddr, guess: u64, now: Instant) -> Option<Struck> {
        self.proven.remove(&ip);
        self.normal.end_retry(ip);
        self.nand.end_retry(ip);
        self.addresses.retain(|_, strikes| !strikes.is_spent(now));
        make_room(&mut self.addresses, ip, |strikes| strikes.last);
        let own = self.addresses.entry(ip).or_insert(Strikes::none(now));
        if own.guess == Some(guess) {
            own.last = now;
            return None;
        }
        own.guess = Some(guess);
        let past_free = own.count(now, FREE_FAILURES, PIN_FIRST_LOCK, PIN_LONGEST_LOCK);
        let failures = own.failures(now);
        let is_first_pause = self.count_of_all(ip, failures, now);
        Some(Struck { failures, is_first_lock: past_free == 1, is_first_pause })
    }

    /// Counts `ip`'s `failures`th wrong PIN against all; whether pausing began.
    fn count_of_all(&mut self, ip: IpAddr, failures: u32, now: Instant) -> bool {
        let before = self.all.as_ref().map_or(0, |all| all.failures(now));
        if before == 0 {
            (self.normal, self.nand) = Default::default();
        }
        let was_pausing = self.is_pausing(before.saturating_sub(FREE_FAILURES_OF_ALL));
        self.normal.add(ip, failures);
        self.nand.add(ip, failures);
        let all = self.all.get_or_insert(Strikes::none(now));
        let past_free = all.count(now, FREE_FAILURES_OF_ALL, PIN_FIRST_PAUSE, PIN_LONGEST_PAUSE);
        self.is_pausing(past_free) && !was_pausing
    }
}

/// A kind of refusal logged a few times a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Refused {
    /// A password that is no PIN.
    Password,
    /// A PIN of the minutes before.
    Expired,
    /// A link's ticket not accepted.
    Link,
    /// Any other request from an address not let in.
    Request,
}

/// What a refusal writes in the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tell {
    Line,
    /// The window's lines ran out, which one line says.
    Unwritten,
    Nothing,
}

/// Refusals logged once, kept apart from wrong PINs.
#[derive(Default)]
struct Told {
    /// The window `lines` belongs to.
    window: u64,
    /// The kinds logged in `window`, and for which addresses.
    lines: HashSet<(Refused, IpAddr)>,
    /// Whether `window` said that more went unwritten.
    is_cut: bool,
    /// Each address's last expired PIN, hashed, and when.
    expired: HashMap<IpAddr, (u64, Instant)>,
}

/// Wrong PINs of every address.
#[derive(Default)]
pub(crate) struct Throttle {
    book: Mutex<Book>,
    told: Mutex<Told>,
    /// Hashes wrong PINs, so none is kept.
    salt: RandomState,
}

/// Makes room for `ip` in a full map.
fn make_room<T>(map: &mut HashMap<IpAddr, T>, ip: IpAddr, at: impl Fn(&T) -> Instant) {
    if map.len() >= MAX_ADDRESSES && !map.contains_key(&ip) {
        let stalest = map.iter().min_by_key(|(_, kept)| at(kept)).map(|(stale, _)| *stale);
        if let Some(stale) = stalest {
            map.remove(&stale);
        }
    }
}

impl Throttle {
    /// The wait before `ip`'s PIN for `needed` is read.
    pub(crate) fn wait(&self, ip: IpAddr, needed: Realm, now: Instant) -> Option<Duration> {
        self.book.locked().wait(ip, needed, now)
    }

    /// Unless held, `judge` reads `ip`'s PIN; a wrong one counts.
    pub(crate) fn read<T>(
        &self,
        ip: IpAddr,
        needed: Realm,
        guess: &str,
        window: u64,
        now: Instant,
        judge: impl FnOnce(Realm) -> (T, bool),
    ) -> Option<(T, Option<Struck>)> {
        let guess = self.salt.hash_one((guess, window));
        // One section: a parallel guess waits for this one's count.
        let mut book = self.book.locked();
        if book.wait(ip, needed, now).is_some() {
            return None;
        }
        let (judged, is_wrong) = judge(book.reach(ip, now));
        Some((judged, if is_wrong { book.strike(ip, guess, now) } else { None }))
    }

    /// Wrong PINs not yet forgiven, and who typed the last.
    pub(crate) fn refused(&self, now: Instant) -> Option<(u32, IpAddr)> {
        let book = self.book.locked();
        let counted = || book.addresses.iter().filter(|(_, strikes)| strikes.failures(now) > 0);
        let (latest, _) = counted().max_by_key(|(_, strikes)| strikes.last)?;
        Some((counted().map(|(_, strikes)| strikes.failures(now)).sum(), *latest))
    }

    /// Forgets every proof.
    pub(crate) fn forget_proofs(&self) {
        self.book.locked().proven.clear();
    }

    /// Keeps a proof `ip` still has among those used last.
    pub(crate) fn keep_proof(&self, ip: IpAddr, now: Instant) {
        if let Some(proof) = self.book.locked().proven.get_mut(&ip) {
            proof.at = now;
        }
    }

    /// Clears the count of all and who is behind it.
    pub(crate) fn clear_all(&self) {
        let mut book = self.book.locked();
        book.all = None;
        (book.normal, book.nand) = Default::default();
    }

    /// Forgets the proofs that showed a NAND PIN.
    pub(crate) fn forget_nand_proofs(&self) {
        self.book.locked().proven.retain(|_, proof| proof.realm < Realm::Nand);
    }

    /// What `ip`'s refusal of `kind` writes in `window`: once each.
    pub(crate) fn tell(&self, kind: Refused, ip: IpAddr, window: u64) -> Tell {
        let mut told = self.told.locked();
        if told.window != window {
            told.window = window;
            told.lines.clear();
            told.is_cut = false;
        }
        if told.lines.contains(&(kind, ip)) {
            Tell::Nothing
        } else if told.lines.len() < TOLD_PER_WINDOW {
            told.lines.insert((kind, ip));
            Tell::Line
        } else if std::mem::replace(&mut told.is_cut, true) {
            Tell::Nothing
        } else {
            Tell::Unwritten
        }
    }

    /// Whether `ip` typed an expired `pin` new to it.
    pub(crate) fn is_new_expired(&self, ip: IpAddr, pin: &str, now: Instant) -> bool {
        let hashed = self.salt.hash_one(pin);
        let mut told = self.told.locked();
        make_room(&mut told.expired, ip, |&(_, at)| at);
        told.expired.insert(ip, (hashed, now)).is_none_or(|(before, _)| before != hashed)
    }

    /// Notes what `ip` showed, if that still `is_current`.
    pub(crate) fn admit_while(
        &self,
        ip: IpAddr,
        Proven { realm, is_widest, forgives }: Proven,
        now: Instant,
        is_current: impl FnOnce() -> bool,
    ) {
        let mut book = self.book.locked();
        // Asked inside: a reset's forgetting waits for this lock.
        if !is_current() {
            return;
        }
        make_room(&mut book.proven, ip, |proof| proof.at);
        let proof = book.proven.entry(ip).or_insert(Proof { realm, at: now });
        *proof = Proof { realm: proof.realm.max(realm), at: now };
        // No guesser, though its wrong PINs still count.
        book.normal.remove(ip);
        if is_widest {
            book.nand.remove(ip);
        }
        if !forgives {
            return;
        }
        // Its own wrong PINs no longer count against all.
        let forgiven = book.addresses.remove(&ip).map_or(0, |strikes| strikes.failures(now));
        if let Some(all) = &mut book.all {
            all.forgive(forgiven, now);
        }
    }
}

/// `first` doubled `steps - 1` times, `longest` at most.
fn doubled(first: Duration, steps: u32, longest: Duration) -> Duration {
    first.saturating_mul(2u32.saturating_pow(steps - 1)).min(longest)
}

#[cfg(test)]
impl Throttle {
    /// Notes that `ip` proved `realm` while NAND has its PIN.
    pub(crate) fn admit(&self, ip: IpAddr, realm: Realm, forgives: bool, now: Instant) {
        self.admit_while(ip, Proven { realm, is_widest: forgives || realm == Realm::Nand, forgives }, now, || true);
    }

    /// Counts a wrong PIN past every wait: tests set holds.
    pub(crate) fn strike(&self, ip: IpAddr, guess: &str, window: u64, now: Instant) -> Option<Struck> {
        let guess = self.salt.hash_one((guess, window));
        self.book.locked().strike(ip, guess, now)
    }
}

#[cfg(test)]
mod tests;

impl super::State {
    /// Wrong PINs not yet forgiven, and who typed the last.
    pub fn refused_sign_ins(&self) -> Option<(u32, IpAddr)> {
        self.throttle.refused(Instant::now())
    }

    /// Logs a few a window; then one line: more unwritten.
    pub(crate) fn log_refusal(&self, kind: Refused, ip: IpAddr, note: impl FnOnce() -> Note) {
        match self.throttle.tell(kind, ip, self.pin_window(Instant::now())) {
            Tell::Line => self.log(note()),
            Tell::Unwritten => self.log(Note::auth_unwritten()),
            Tell::Nothing => {}
        }
    }
}
