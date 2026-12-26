//! Locks and pauses on a made-up clock; what guessing gains.

use std::sync::{Arc, mpsc};
use std::thread;

use super::*;
use crate::period::PIN_TURN;
use crate::tests::waiting::is_silent;

const HOME: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 20));
const DAY: Duration = Duration::from_hours(24);

fn address(n: usize) -> IpAddr {
    IpAddr::V4(std::net::Ipv4Addr::from(u32::try_from(n).unwrap()))
}

/// `count` different wrong PINs from `ip` at `now`.
fn strikes(throttle: &Throttle, ip: IpAddr, count: u32, now: Instant) -> Vec<Struck> {
    (0..count).map(|n| throttle.strike(ip, &format!("{n:06}"), 0, now).unwrap()).collect()
}

#[test]
fn locks_and_pauses_double_up_to_their_longest() {
    let locks = (1..=12).map(|past| doubled(PIN_FIRST_LOCK, past, PIN_LONGEST_LOCK).as_secs()).collect::<Vec<_>>();
    assert_eq!(locks, [2, 4, 8, 16, 32, 64, 128, 256, 300, 300, 300, 300]);
    let pauses = (1..=11).map(|past| doubled(PIN_FIRST_PAUSE, past, PIN_LONGEST_PAUSE).as_secs()).collect::<Vec<_>>();
    assert_eq!(pauses, [1, 2, 4, 8, 16, 32, 64, 128, 256, 300, 300]);
    assert_eq!(doubled(PIN_FIRST_LOCK, u32::MAX, PIN_LONGEST_LOCK), PIN_LONGEST_LOCK);
}

#[test]
fn the_free_failures_come_before_any_lock() {
    let (throttle, now) = (Throttle::default(), Instant::now());
    let struck = strikes(&throttle, HOME, 8, now);
    assert_eq!(struck.iter().map(|strike| strike.failures).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(struck.iter().position(|strike| strike.is_first_lock), Some(5));
    assert!(struck.iter().all(|strike| !strike.is_first_pause));
    assert_eq!(throttle.wait(HOME, Realm::Nand, now), Some(PIN_FIRST_LOCK * 4));
    // A program's right PIN, sent with each request, forgives nothing.
    throttle.admit(HOME, Realm::Nand, false, now);
    assert_eq!(throttle.wait(HOME, Realm::Nand, now), Some(PIN_FIRST_LOCK * 4));
    // A person's sign-in to the widest realm forgives.
    throttle.admit(HOME, Realm::Nand, true, now);
    assert_eq!((throttle.wait(HOME, Realm::Nand, now), strikes(&throttle, HOME, 1, now)[0].failures), (None, 1));
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_guess_read_meanwhile_waits_for_the_count_and_is_held() {
    let (throttle, now) = (Arc::new(Throttle::default()), Instant::now());
    strikes(&throttle, HOME, FREE_FAILURES, now);
    let (sender, meanwhile) = mpsc::channel();
    let first = throttle.read(HOME, Realm::Normal, "700000", 0, now, |_| {
        // A second guess from here while this one is judged.
        let (throttle, sender) = (Arc::clone(&throttle), sender.clone());
        thread::spawn(move || sender.send(throttle.read(HOME, Realm::Normal, "700001", 0, now, |_| ((), true))));
        (!is_silent(&meanwhile), true)
    });
    assert_eq!(first.map(|(is_judged_meanwhile, _)| is_judged_meanwhile), Some(false), "read inside the wait");
    assert_eq!(meanwhile.recv().ok(), Some(None), "read past the lock the first one set");
}

#[test]
fn a_typo_beside_one_guesser_may_be_tried_again_once() {
    let (throttle, now) = (Throttle::default(), Instant::now());
    strikes(&throttle, address(99), 14, now);
    strikes(&throttle, HOME, 1, now);
    assert!(throttle.wait(HOME, Realm::Nand, now).is_none() && throttle.wait(NEW, Realm::Nand, now).is_some());
    throttle.strike(HOME, "123457", 0, now);
    assert!(throttle.wait(HOME, Realm::Nand, now).is_some());
    // Only the address that made two behind gets it.
    throttle.strike(address(98), "123456", 0, now);
    assert!(throttle.wait(address(98), Realm::Nand, now).is_some());
}

#[test]
fn a_repeated_wrong_pin_counts_once_in_each_window() {
    let (throttle, now) = (Throttle::default(), Instant::now());
    assert!(throttle.strike(HOME, "111111", 0, now).is_some_and(|struck| struck.failures == 1));
    assert!((0..20).all(|_| throttle.strike(HOME, "111111", 0, now).is_none()));
    assert_eq!(throttle.wait(HOME, Realm::Nand, now), None);
    assert!(throttle.strike(HOME, "222222", 0, now).is_some_and(|struck| struck.failures == 2));
    assert!(throttle.strike(HOME, "111111", 0, now).is_some_and(|struck| struck.failures == 3));
    assert!(throttle.strike(address(7), "111111", 0, now).is_some());
    // A new window may make an old guess right.
    assert!(throttle.strike(HOME, "111111", 1, now).is_some_and(|struck| struck.failures == 4));
    assert!(throttle.strike(HOME, "111111", 1, now).is_none());
}

#[test]
fn wrong_pins_from_many_addresses_slow_every_new_one() {
    let (throttle, now) = (Throttle::default(), Instant::now());
    throttle.admit(HOME, Realm::Normal, true, now);
    let struck = (1..=12).map(|n| throttle.strike(address(n), "000000", 0, now).unwrap()).collect::<Vec<_>>();
    assert!(struck.iter().all(|strike| strike.failures == 1 && !strike.is_first_lock));
    assert_eq!(struck.iter().position(|strike| strike.is_first_pause), Some(10));
    let stranger = address(99);
    assert_eq!(throttle.wait(stranger, Realm::Nand, now), Some(PIN_FIRST_PAUSE * 2));
    assert!(throttle.wait(stranger, Realm::Normal, now).is_some());
    // A proof lets its holder past for what it proved.
    assert_eq!(
        (throttle.wait(HOME, Realm::Normal, now), throttle.book.locked().reach(HOME, now)),
        (None, Realm::Normal)
    );
    assert!(throttle.wait(HOME, Realm::Nand, now).is_some());
    throttle.strike(HOME, "000000", 0, now);
    assert!(throttle.wait(HOME, Realm::Normal, now).is_some());
}

#[test]
fn a_proof_is_forgotten_when_the_door_is_reset() {
    let (throttle, now) = (Throttle::default(), Instant::now());
    (1..=12).for_each(|n| _ = throttle.strike(address(n), "000000", 0, now));
    let laptop = address(50);
    throttle.admit(HOME, Realm::Normal, false, now);
    throttle.admit(laptop, Realm::Nand, true, now);
    throttle.forget_nand_proofs();
    assert!(throttle.wait(HOME, Realm::Normal, now).is_none() && throttle.wait(laptop, Realm::Normal, now).is_some());
    throttle.admit(laptop, Realm::Nand, true, now);
    assert!(throttle.wait(laptop, Realm::Nand, now).is_none());
    throttle.forget_proofs();
    assert!(throttle.wait(HOME, Realm::Normal, now).is_some() && throttle.wait(laptop, Realm::Normal, now).is_some());
}

#[test]
fn only_a_person_signing_in_takes_the_wrong_pins_out_of_the_count() {
    let (throttle, now) = (Throttle::default(), Instant::now());
    assert!(strikes(&throttle, HOME, FREE_FAILURES_OF_ALL, now).iter().all(|struck| !struck.is_first_pause));
    // A program's right PIN, or a narrower realm's, keeps them.
    throttle.admit(HOME, Realm::Nand, false, now);
    throttle.admit(HOME, Realm::Normal, false, now);
    let of_all = |throttle: &Throttle| throttle.book.locked().all.as_ref().map(|all| all.failures(now));
    assert_eq!(of_all(&throttle), Some(FREE_FAILURES_OF_ALL));
    // A person's sign-in to the widest realm takes them out.
    throttle.admit(HOME, Realm::Normal, true, now);
    assert_eq!(of_all(&throttle), Some(0));
    assert!((0..FREE_FAILURES_OF_ALL).all(|n| !strikes(&throttle, address(n as usize), 1, now)[0].is_first_pause));
}

#[test]
fn addresses_are_remembered_up_to_a_limit() {
    let (throttle, now) = (Throttle::default(), Instant::now());
    (0..2).for_each(|n| assert_eq!(strikes(&throttle, address(n), 1, now)[0].failures, 1));
    let later = now + Duration::from_millis(1);
    // The first in the list is not the stalest now.
    throttle.strike(address(0), "999999", 0, later);
    (2..=MAX_ADDRESSES).for_each(|n| assert_eq!(strikes(&throttle, address(n), 1, later)[0].failures, 1));
    assert_eq!(throttle.book.locked().addresses.iter().count(), MAX_ADDRESSES);
    let is_known = |n| throttle.book.locked().addresses.find(address(n)).is_some();
    assert!(is_known(0) && !is_known(1) && is_known(MAX_ADDRESSES));
    (0..=MAX_ADDRESSES).for_each(|n| throttle.admit(address(n), Realm::Normal, false, later));
    assert_eq!(throttle.book.locked().proven.iter().count(), MAX_ADDRESSES);
}

#[test]
fn refusals_told_once_are_bounded_and_push_out_no_wrong_pin() {
    let (throttle, now) = (Throttle::default(), Instant::now());
    strikes(&throttle, HOME, 6, now);
    let later = now + Duration::from_millis(1);
    let told = |kind, window| (0..=MAX_ADDRESSES).map(|n| throttle.tell(kind, address(n), window)).collect::<Vec<_>>();
    let tells = |told: &[Tell], tell| told.iter().filter(|each| **each == tell).count();
    let first = told(Refused::Password, 1);
    assert_eq!((tells(&first, Tell::Line), tells(&first, Tell::Unwritten)), (TOLD_PER_WINDOW, 1));
    // Every kind shares one budget; the cut is said once.
    assert!(told(Refused::Password, 1).iter().chain(&told(Refused::Link, 1)).all(|tell| *tell == Tell::Nothing));
    assert_eq!(tells(&told(Refused::Password, 2), Tell::Line), TOLD_PER_WINDOW);
    (0..=MAX_ADDRESSES).for_each(|n| assert!(throttle.is_new_expired(address(n), "482913", later)));
    assert!(!throttle.is_new_expired(address(MAX_ADDRESSES), "482913", later));
    assert_eq!(throttle.told.locked().expired.iter().count(), MAX_ADDRESSES);
    assert!(throttle.wait(HOME, Realm::Nand, later).is_some(), "its lock kept");
}

#[test]
fn a_count_of_all_faded_out_forgets_who_was_behind_it() {
    let (throttle, now) = (Throttle::default(), Instant::now());
    (0..2).for_each(|n| _ = strikes(&throttle, address(n), 6, now));
    assert!(throttle.wait(NEW, Realm::Normal, now).is_some(), "two guessers hold a new phone");
    let later = now + PIN_FAILURE_FADE * 13;
    strikes(&throttle, HOME, FREE_FAILURES_OF_ALL + 1, later);
    assert_eq!(throttle.wait(NEW, Realm::Normal, later), None, "one guesser holds only itself");
}

#[test]
fn a_wrong_pin_is_forgiven_one_per_fade_and_not_all_at_once() {
    let (throttle, now) = (Throttle::default(), Instant::now());
    strikes(&throttle, HOME, 8, now);
    let failures = |at: Instant| throttle.book.locked().addresses.find(HOME).unwrap().failures(at);
    assert_eq!(failures(now + PIN_FAILURE_FADE * 3), 5);
    assert_eq!(failures(now + PIN_FAILURE_FADE * 7 + Duration::from_secs(299)), 1);
    // Half an hour of rest no longer wipes the slate.
    let rested = now + Duration::from_mins(30);
    assert_eq!(throttle.strike(HOME, "999999", 0, rested).map(|struck| struck.failures), Some(3));
}

/// One guess per longest wait, all day long.
const STEADY_DAY: u32 = 288;
/// The free tries and the climb to the longest pause.
const FIRST_BURST: u32 = 20;

/// A stranger on a made-up clock, guessing new PINs.
struct Guesser {
    throttle: Throttle,
    start: Instant,
    now: Instant,
    /// Counted wrong PINs.
    counted: u32,
    tried: u32,
}

impl Guesser {
    fn new() -> Guesser {
        let start = Instant::now();
        Guesser { throttle: Throttle::default(), start, now: start, counted: 0, tried: 0 }
    }

    /// Waits while `ip` is held, then guesses once before `end`.
    fn guess(&mut self, ip: IpAddr, end: Instant) {
        if let Some(left) = self.throttle.wait(ip, Realm::Normal, self.now) {
            self.now += left;
        }
        if self.now >= end {
            return;
        }
        self.tried += 1;
        let window = self.now.duration_since(self.start).as_secs() / PIN_TURN.as_secs();
        let guess = format!("{:06}", self.tried);
        self.counted += u32::from(self.throttle.strike(ip, &guess, window, self.now).is_some());
    }

    /// Counted in `days`: `burst` from `addresses` in turn, then `rest`.
    fn play(mut self, addresses: usize, burst: u32, rest: Duration, days: u32) -> u32 {
        let end = self.start + DAY * days;
        while self.now < end {
            (0..burst).for_each(|_| self.guess(address(1 + self.tried as usize % addresses), end));
            self.now += rest;
        }
        self.counted
    }

    /// Counted in `days`: whichever waits least; proofs kept for pauses.
    fn greedy(mut self, addresses: usize, proven: usize, days: u32) -> u32 {
        let end = self.start + DAY * days;
        let proofs: Vec<IpAddr> = (0..proven).map(|n| address(5000 + n)).collect();
        proofs.iter().for_each(|ip| self.throttle.admit(*ip, Realm::Normal, false, self.start));
        while self.now < end {
            let wait = |ip: IpAddr| self.throttle.wait(ip, Realm::Normal, self.now).unwrap_or_default();
            let plain = (1..=addresses).map(address).min_by_key(|ip| wait(*ip)).unwrap_or(HOME);
            let is_proven = |ip: &IpAddr| self.throttle.book.locked().proven.find(*ip).is_some();
            let spare = proofs.iter().copied().find(is_proven).filter(|_| !wait(plain).is_zero());
            self.guess(spare.unwrap_or(plain), end);
        }
        self.counted
    }

    /// Counted in `days`: one address, a new one whenever spared.
    fn sneak(mut self, days: u32) -> u32 {
        let (end, mut fresh) = (self.start + DAY * days, 1000);
        while self.now < end {
            let wait = |ip| self.throttle.wait(ip, Realm::Nand, self.now).unwrap_or_default();
            let is_fresh = wait(address(fresh)) < wait(address(1));
            self.guess(address(if is_fresh { fresh } else { 1 }), end);
            fresh += usize::from(is_fresh);
        }
        self.counted
    }
}

/// NAND PINs judged in `days` from `addresses`, typed for `needed`.
fn informed(addresses: usize, needed: Realm, days: u32) -> u32 {
    let (throttle, start) = (Throttle::default(), Instant::now());
    let (mut now, mut tried, mut judged) = (start, 0, 0);
    let wait = |ip: IpAddr, now| throttle.wait(ip, Realm::Nand, now).unwrap_or_default();
    loop {
        // The next address in turn, unless another waits less.
        let turn = (0..addresses).map(|n| address(1 + (tried as usize + n) % addresses));
        let Some(ip) = turn.min_by_key(|ip| wait(*ip, now)) else { return judged };
        now += wait(ip, now);
        if now >= start + DAY * days {
            return judged;
        }
        tried += 1;
        let window = now.duration_since(start).as_secs() / PIN_TURN.as_secs();
        let read = throttle.read(ip, needed, &format!("{tried:06}"), window, now, |reach| (reach, true));
        judged += u32::from(matches!(read, Some((Realm::Nand, Some(_)))));
        // Its page PIN is right each time, and quickly sent.
        throttle.admit(ip, Realm::Normal, false, now);
        now += Duration::from_secs(1);
    }
}

#[test]
fn a_right_page_pin_after_every_guess_buys_no_guess_at_the_nand_pin() {
    for addresses in [1, 64, 66, 250] {
        for needed in Realm::ALL {
            let (one, seven) = (informed(addresses, needed, 1), informed(addresses, needed, 7));
            assert!(
                one <= STEADY_DAY + FIRST_BURST && seven <= STEADY_DAY * 7 + FIRST_BURST,
                "{addresses}, {needed:?}: {one}, {seven}"
            );
        }
    }
}

/// The most `addresses` get in `days`, over bursts and rests.
fn most(addresses: usize, days: u32) -> u32 {
    let rests = [0, 1, 5, 10, 15, 20, 30, 45, 60, 90, 120, 180, 240].map(Duration::from_mins);
    let plays = (1..=40).flat_map(|burst| rests.map(|rest| (burst, rest)));
    plays.map(|(burst, rest)| Guesser::new().play(addresses, burst, rest, days)).max().unwrap_or_default()
}

#[test]
fn resting_between_bursts_gets_no_more_than_steady_guessing() {
    // A restart forgets nothing: a burst without a rest.
    for addresses in [1, 2, 3, 254] {
        let (one, seven) = (most(addresses, 1), most(addresses, 7));
        assert!(
            one <= STEADY_DAY + FIRST_BURST && seven <= STEADY_DAY * 7 + FIRST_BURST,
            "{addresses}: {one}, {seven}"
        );
    }
    // New addresses spared beside one guessing gain nothing either.
    let (one, seven) = (Guesser::new().sneak(1), Guesser::new().sneak(7));
    assert!(one <= STEADY_DAY + FIRST_BURST && seven <= STEADY_DAY * 7 + FIRST_BURST, "{one}, {seven}");
}

#[test]
fn each_proof_held_is_worth_one_guess_at_most() {
    let proofs = u32::try_from(MAX_ADDRESSES).unwrap_or_default();
    for addresses in [1, 2, 254] {
        let plain = (Guesser::new().greedy(addresses, 0, 1), Guesser::new().greedy(addresses, 0, 7));
        assert!(plain.0 <= STEADY_DAY + FIRST_BURST && plain.1 <= STEADY_DAY * 7 + FIRST_BURST, "{plain:?}");
        let held =
            (Guesser::new().greedy(addresses, MAX_ADDRESSES, 1), Guesser::new().greedy(addresses, MAX_ADDRESSES, 7));
        assert!(held.0 <= plain.0 + proofs && held.1 <= plain.1 + proofs, "{addresses}: {plain:?}, {held:?}");
    }
}

/// Counted in a day beside a program sending every `every`.
fn beside_a_program(every: Duration, burst: u32) -> u32 {
    let (throttle, start) = (Throttle::default(), Instant::now());
    let (mut sent, mut counted, mut tried) = (start, 0, 0);
    while sent < start + DAY {
        let window = sent.duration_since(start).as_secs() / PIN_TURN.as_secs();
        // Its right PIN proves, and forgives nothing.
        if throttle.read(HOME, Realm::Nand, "135791", window, sent, |_| ((), false)).is_some() {
            throttle.admit(HOME, Realm::Nand, false, sent);
        }
        // The guesser's `burst` between two of the program's requests.
        let (mut now, next) = (sent, sent + every);
        for _ in 0..burst {
            now += throttle.wait(HOME, Realm::Normal, now).unwrap_or_default();
            if now >= next {
                break;
            }
            tried += 1;
            let read = throttle.read(HOME, Realm::Normal, &format!("{tried:06}"), window, now, |_| ((), true));
            counted += u32::from(matches!(read, Some(((), Some(_)))));
        }
        sent = next;
    }
    counted
}

#[test]
fn a_program_sharing_an_address_gains_its_guesser_nothing() {
    let alone = Guesser::new().greedy(1, 0, 1);
    for every in [2, 10, 60, 300].map(Duration::from_secs) {
        let most = (1..=12).map(|burst| beside_a_program(every, burst)).max().unwrap_or_default();
        assert_eq!((most, alone), (301, 301), "{every:?}");
    }
}

/// Judged in `days`, from `mounts` PCs and `others`, pausing `rest`.
fn beside_mounts(mounts: usize, others: usize, every: Duration, rest: Duration, days: u32) -> u32 {
    let (throttle, start) = (Throttle::default(), Instant::now());
    let pcs: Vec<IpAddr> = (0..mounts).map(|n| address(9000 + n)).collect();
    // Each signed in once; then its PIN turned.
    pcs.iter().for_each(|pc| throttle.admit(*pc, Realm::Nand, false, start));
    let from: Vec<IpAddr> = (0..others).map(|n| address(1 + n)).chain(pcs.iter().copied()).collect();
    let wait = |ip: IpAddr, now| throttle.wait(ip, Realm::Nand, now).unwrap_or_default();
    let (mut now, mut asked, mut tried, mut judged) = (start, start, 0, 0);
    while now < start + DAY * days {
        while asked <= now {
            let is_read =
                |pc: &&IpAddr| throttle.read(**pc, Realm::Nand, "135791", 0, asked, |_| ((), false)).is_some();
            pcs.iter().filter(is_read).for_each(|pc| throttle.keep_proof(*pc, asked));
            asked += every;
        }
        if let Some(ip) = from.iter().find(|ip| wait(**ip, now).is_zero()) {
            tried += 1;
            let window = now.duration_since(start).as_secs() / PIN_TURN.as_secs();
            let read = throttle.read(*ip, Realm::Nand, &format!("{tried:06}"), window, now, |reach| (reach, true));
            judged += u32::from(matches!(read, Some((Realm::Nand, Some(_)))));
        } else {
            // Every address held: past the first end, and a rest.
            now += from.iter().map(|ip| wait(*ip, now)).min().unwrap_or_default() + rest;
        }
    }
    judged
}

#[test]
fn a_mounted_pc_is_worth_one_guess_at_most() {
    for (mounts, others) in [(1, 0), (1, 1), (1, 60), (2, 0), (2, 3), (8, 3)] {
        for every in [1, 60].map(Duration::from_secs) {
            let most = |days| {
                let rests = [0, 1, 5, 60, 61].map(Duration::from_secs);
                rests.map(|rest| beside_mounts(mounts, others, every, rest, days)).into_iter().max().unwrap_or_default()
            };
            let (one, seven, held) = (most(1), most(7), u32::try_from(mounts).unwrap_or_default());
            assert!(
                one <= STEADY_DAY + FIRST_BURST + held && seven <= STEADY_DAY * 7 + FIRST_BURST + held,
                "{mounts} mounts, {others} others, {every:?}: {one}, {seven}"
            );
        }
    }
}

/// How long a new address waits while `senders` repeat themselves.
fn stale(throttle: &Throttle, senders: usize, minutes: u32) -> Vec<Option<Duration>> {
    let start = Instant::now();
    let windows = u64::from(minutes) * 60 / PIN_TURN.as_secs();
    let window = |window: u64| {
        let now = start + PIN_TURN * u32::try_from(window).unwrap_or_default();
        // A held sender's PIN is refused unread, so not counted.
        let free = (1..=senders).filter(|&n| throttle.wait(address(n), Realm::Nand, now).is_none());
        free.for_each(|n| _ = throttle.strike(address(n), "000000", window, now));
        throttle.wait(NEW, Realm::Nand, now)
    };
    (0..windows).map(window).collect()
}

/// An address that never sent a PIN.
const NEW: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 40));

#[test]
fn one_address_repeating_a_wrong_pin_locks_only_itself() {
    let throttle = Throttle::default();
    assert!(stale(&throttle, 1, 120).iter().all(Option::is_none));
    let now = Instant::now() + Duration::from_hours(2);
    let locked = throttle.book.locked().addresses.find(address(1)).unwrap().locked_until.saturating_duration_since(now);
    assert!(locked > PIN_LONGEST_LOCK / 2, "{locked:?}");
    // A phone mistypes once, then proves the PIN: none waits.
    throttle.strike(HOME, "123456", 0, now);
    assert!(throttle.wait(NEW, Realm::Nand, now).is_some_and(|wait| wait < PIN_LONGEST_PAUSE / 4));
    throttle.admit(HOME, Realm::Normal, true, now);
    assert_eq!(throttle.wait(NEW, Realm::Nand, now), None);
}

#[test]
fn several_addresses_repeating_wrong_pins_hold_every_new_one() {
    for senders in [2, 3, 254] {
        let waits = stale(&Throttle::default(), senders, 60);
        let first = waits.iter().position(Option::is_some).unwrap_or(waits.len());
        let held = waits.iter().skip(first).filter(|wait| wait.is_some()).count();
        assert!(first <= 5 && held * 10 >= (waits.len() - first) * 9, "{senders}: {first}, {held}");
        assert!(waits.contains(&Some(PIN_LONGEST_PAUSE)), "{senders}");
    }
}

#[test]
fn refused_sign_ins_name_the_latest_address_and_fade() {
    let (throttle, now) = (Throttle::default(), Instant::now());
    assert_eq!(throttle.refused(now), None);
    strikes(&throttle, HOME, 2, now);
    let later = now + Duration::from_secs(1);
    strikes(&throttle, address(9), 1, later);
    assert_eq!(throttle.refused(later), Some((3, address(9))));
    // A right PIN forgives its own address alone.
    throttle.admit(address(9), Realm::Nand, true, later);
    assert_eq!(throttle.refused(later), Some((2, HOME)));
    assert_eq!(throttle.refused(now + PIN_FAILURE_FADE), Some((1, HOME)));
    assert_eq!(throttle.refused(now + PIN_FAILURE_FADE * 2), None);
}
