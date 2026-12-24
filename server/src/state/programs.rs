//! Programs in NAND: each address goes on with its PIN.

use std::net::IpAddr;
use std::sync::atomic::Ordering;
use std::time::Instant;

use super::{Era, Realm, State};
use crate::config::{Pin, Retired, RetiredPins};
use crate::lock::LockExt;

/// Sign-ins kept; the least used goes first.
const MAX_PROGRAMS: usize = 8;
/// One PC may open both NAND folders minutes apart.
const MAX_AT_ADDRESS: usize = 2;

/// A NAND PIN, and the address it still opens for.
struct Program {
    ip: IpAddr,
    pin: Pin,
    era: Era,
    used: Instant,
}

/// Programs signed in, and PINs they may still send.
#[derive(Default)]
pub(super) struct Programs {
    signed_in: Vec<Program>,
    /// Those in use first, then the last heard.
    retired: RetiredPins,
}

impl Programs {
    /// Makes room for one more at `ip`.
    fn make_room(&mut self, ip: IpAddr) {
        let programs = &mut self.signed_in;
        let is_own_full = programs.iter().filter(|program| program.ip == ip).count() >= MAX_AT_ADDRESS;
        if !is_own_full && programs.len() < MAX_PROGRAMS {
            return;
        }
        let going = programs.iter().enumerate().filter(|(_, program)| !is_own_full || program.ip == ip);
        if let Some(least) = going.min_by_key(|(_, program)| program.used).map(|(at, _)| at) {
            programs.remove(least);
        }
    }

    /// Puts `dead` first of the retired, behind those in use.
    fn retire(&mut self, dead: Retired, current: Era) {
        let live = self.signed_in.iter().rev().filter(|program| program.is_live(current));
        let live = live.map(|program| Retired { pin: program.pin, ip: Some(program.ip) });
        self.retired = RetiredPins::first_of(live.chain([dead]).chain(self.retired.iter()));
    }
}

impl Program {
    /// Whether no move ended its sign-in.
    fn is_live(&self, current: Era) -> bool {
        self.era.stands(Realm::Nand, current)
    }
}

impl State {
    /// Whether a program at `ip` signed in with `typed`.
    pub(crate) fn is_program(&self, ip: IpAddr, typed: &str) -> bool {
        let mut programs = self.programs.locked();
        let current = self.era();
        let is_it = |program: &&mut Program| program.ip == ip && program.is_live(current) && program.pin.matches(typed);
        programs.signed_in.iter_mut().find(is_it).map(|program| program.used = Instant::now()).is_some()
    }

    /// Whether `typed` still opens NAND for any program.
    pub(crate) fn is_in_use(&self, typed: &str) -> bool {
        let programs = self.programs.locked();
        let current = self.era();
        programs.signed_in.iter().any(|program| program.is_live(current) && program.pin.matches(typed))
    }

    /// Lets `pin` go on opening for `ip`; whether newly so.
    pub(crate) fn keep_program(&self, ip: IpAddr, pin: Pin, judged: Era) -> bool {
        let mut programs = self.programs.locked();
        let current = self.era();
        programs.signed_in.retain(|program| program.is_live(current));
        if programs.signed_in.iter().any(|program| program.ip == ip && program.pin == pin) {
            return false;
        }
        let is_live = judged.stands(Realm::Nand, current);
        if is_live {
            programs.make_room(ip);
            programs.signed_in.push(Program { ip, pin, era: judged, used: Instant::now() });
        }
        // Signed in or not, the program goes on sending it.
        programs.retire(Retired { pin, ip: Some(ip) }, current);
        self.unsaved.store(true, Ordering::Release);
        is_live
    }

    /// A dead `pin` came again: those stay known longest.
    pub(crate) fn hear_expired(&self, pin: Pin) {
        let mut programs = self.programs.locked();
        let known = programs.retired.iter().find(|retired| retired.pin == pin);
        if let Some(retired) = known {
            programs.retire(retired, self.era());
        }
    }

    /// How many programs are signed in.
    pub(super) fn count_programs(&self) -> usize {
        let programs = self.programs.locked();
        let current = self.era();
        programs.signed_in.iter().filter(|program| program.is_live(current)).count()
    }

    /// NAND PINs programs may still send, for the settings file.
    pub fn retired_nand_pins(&self) -> RetiredPins {
        self.programs.locked().retired
    }

    /// Takes what the settings file held of an earlier run.
    pub fn recall_nand_pins(&self, retired: RetiredPins) {
        self.programs.locked().retired = retired;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use crate::config::{Settings, registry};

    const PC: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 168, 1, 33));

    fn with_nand() -> Settings {
        Settings { is_debug: true, is_nand_on: true, ..Settings::default() }
    }

    fn other(n: u8) -> IpAddr {
        IpAddr::from([192, 168, 1, n])
    }

    fn digits(number: u32) -> String {
        format!("{number:06}")
    }

    /// A program at `ip` signs in with NAND PIN `number`.
    fn sign_in(state: &State, ip: IpAddr, number: u32) {
        state.keep_program(ip, Pin::parse(&digits(number)).unwrap(), state.era());
    }

    fn opens(state: &State, ip: IpAddr, number: u32) -> bool {
        state.is_program(ip, &digits(number))
    }

    fn retired(state: &State) -> Vec<String> {
        state.retired_nand_pins().pins().map(|pin| pin.to_string()).collect()
    }

    #[test]
    fn a_program_goes_on_with_its_own_pin_from_its_own_address() {
        let state = State::new(with_nand());
        assert!(!opens(&state, PC, 1));
        sign_in(&state, PC, 1);
        assert!(opens(&state, PC, 1) && !opens(&state, other(34), 1) && !opens(&state, PC, 2));
        assert_eq!((state.signed_in(), retired(&state)), (1, vec![digits(1)]));
        assert!(state.take_unsaved(), "a later start answers it as expired");
        // The same program again adds and saves nothing.
        sign_in(&state, PC, 1);
        assert!(state.signed_in() == 1 && !state.take_unsaved());
    }

    /// What ends every program's sign-in.
    fn ends() -> [fn(&Arc<State>); 4] {
        [
            |state| _ = state.sign_out_all(),
            |state| _ = state.edit_settings(|settings| settings.is_nand_on = false),
            |state| _ = state.edit_settings(|settings| settings.is_debug = false),
            |state| _ = state.edit_settings(|settings| settings.is_pin_enabled = false),
        ]
    }

    #[test]
    fn a_program_ends_with_every_nand_sign_in_and_its_pin_stays_retired() {
        for (n, end) in ends().into_iter().enumerate() {
            let state = State::new(with_nand());
            sign_in(&state, PC, 1);
            end(&state);
            state.edit_settings(|settings| {
                (settings.is_debug, settings.is_nand_on, settings.is_pin_enabled) = (true, true, true);
            });
            assert!(!opens(&state, PC, 1) && state.signed_in() == 0, "end {n}");
            assert_eq!(retired(&state), [digits(1)], "end {n}");
        }
    }

    #[test]
    fn a_pin_judged_before_an_end_opens_nothing_after_it() {
        for (n, end) in ends().into_iter().enumerate() {
            let state = State::new(with_nand());
            let judged = state.era();
            end(&state);
            state.keep_program(PC, Pin::parse("000001").unwrap(), judged);
            assert!(!opens(&state, PC, 1) && state.signed_in() == 0, "end {n}");
            // Told it was in, the program goes on sending it.
            assert_eq!(retired(&state), [digits(1)], "end {n}");
            // It takes no place from those signed in since.
            [2, 3].iter().for_each(|number| sign_in(&state, PC, *number));
            state.keep_program(PC, Pin::parse("000001").unwrap(), judged);
            assert!(opens(&state, PC, 2) && opens(&state, PC, 3), "end {n}");
        }
    }

    #[test]
    fn the_least_used_program_makes_room_at_its_address_and_in_all() {
        let state = State::new(with_nand());
        (1..=2).for_each(|number| sign_in(&state, PC, number));
        assert!(opens(&state, PC, 1));
        sign_in(&state, PC, 3);
        assert_eq!([1, 2, 3].map(|number| opens(&state, PC, number)), [true, false, true]);
        // Six more make eight, and the ninth ends the oldest.
        (40..46).for_each(|n| sign_in(&state, other(n), u32::from(n)));
        assert!([1, 3].iter().all(|number| opens(&state, PC, *number)) && state.signed_in() == MAX_PROGRAMS);
        sign_in(&state, other(46), 46);
        assert!(!opens(&state, other(40), 40) && opens(&state, other(46), 46) && opens(&state, PC, 1));
        assert_eq!(state.signed_in(), MAX_PROGRAMS);
    }

    #[test]
    fn a_pin_in_use_or_still_sent_is_never_pushed_out_of_the_retired() {
        let old = RetiredPins::first_of(["000007", "000008"].map(|pin| Pin::parse(pin).unwrap()));
        let state = State::new(with_nand());
        state.recall_nand_pins(old);
        sign_in(&state, PC, 1);
        for number in 100..140 {
            sign_in(&state, other(50 + number as u8 % 5), number);
            assert!(opens(&state, PC, 1), "in use");
            // One dead PIN comes again; an unknown one too.
            [8, 9].iter().for_each(|dead| state.hear_expired(Pin::parse(&digits(*dead)).unwrap()));
        }
        let kept = retired(&state);
        assert_eq!((kept.len(), &kept[MAX_PROGRAMS]), (12, &digits(8)), "after those in use: {kept:?}");
        assert_eq!([1, 7, 9].map(|number| kept.contains(&digits(number))), [true, false, false], "{kept:?}");
    }

    #[test]
    fn one_address_signing_in_forever_pushes_out_no_other_ones_dead_pin() {
        let state = State::new(with_nand());
        for n in 1..=3 {
            sign_in(&state, other(n), u32::from(n));
        }
        state.sign_out_all();
        for number in 100..140 {
            sign_in(&state, PC, number);
            // Heard again, a dead PIN stays its address's.
            state.hear_expired(Pin::parse(&digits(number - 2)).unwrap());
        }
        assert_eq!(retired(&state), [139, 138, 137, 3, 2, 1].map(digits));
        // The settings file keeps each one's address.
        let line = registry::retired_line(state.retired_nand_pins());
        let next = State::new(with_nand());
        next.recall_nand_pins(registry::retired_nand_pins(&line));
        (200..240).for_each(|number| sign_in(&next, PC, number));
        assert_eq!(retired(&next), [239, 238, 237, 3, 2, 1].map(digits));
    }
}
