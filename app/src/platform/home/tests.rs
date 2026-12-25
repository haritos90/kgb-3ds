use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use super::*;
use crate::tests::WAIT;

/// Why an install that does not wait may not begin.
fn refusal(home: &HomeDoor) -> Option<Failure> {
    home.hold(Duration::ZERO).err()
}

/// What the main thread tells the console, for `is_busy`.
fn allows_home(home: &HomeDoor, is_busy: bool) -> bool {
    let mut allowed = None;
    home.settle(is_busy, |is_on| allowed = Some(is_on));
    allowed.unwrap()
}

#[test]
fn an_install_begins_only_once_the_main_thread_took_home_away() {
    let home = HomeDoor::open();
    assert_eq!(refusal(&home), Some(Failure::AppInBackground));
    assert!(allows_home(&home, false), "nothing asks any more");
    assert_eq!(refusal(&home), Some(Failure::AppInBackground));
    assert!(!allows_home(&home, true));
    let install = home.hold(Duration::ZERO).ok().unwrap();
    assert!(!allows_home(&home, false), "the install keeps it away");
    assert!(!home.leave(|| panic!("left during an install")));
    drop(install);
    assert!(allows_home(&home, false));
    assert!(home.leave(|| {}));
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_waiting_install_has_home_taken_away_for_it() {
    let (home, is_allowed) = (HomeDoor::open(), AtomicBool::new(true));
    thread::scope(|scope| {
        let install = scope.spawn(|| {
            let held = home.hold(WAIT);
            held.is_ok() && !is_allowed.load(Ordering::Acquire)
        });
        while !install.is_finished() {
            home.settle(false, |is_on| is_allowed.store(is_on, Ordering::Release));
            thread::yield_now();
        }
        assert!(install.join().unwrap());
    });
}

#[test]
fn no_install_begins_behind_the_home_menu() {
    let home = HomeDoor::open();
    // The button test had HOME, and POWER leaves it.
    assert!(!allows_home(&home, true));
    let mut behind = None;
    assert!(home.leave(|| behind = refusal(&home)));
    assert_eq!(behind, Some(Failure::AppInBackground));
    assert!(!allows_home(&home, true));
    assert_eq!(refusal(&home), None, "back on the screens");
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_closing_app_refuses_installs_at_once() {
    let home = HomeDoor::open();
    thread::scope(|scope| {
        let waiting = scope.spawn(|| home.hold(WAIT).err());
        home.close();
        assert!(!home.state.locked().keeps_waiting());
        assert_eq!(waiting.join().unwrap(), Some(Failure::Closing));
    });
    assert!(!allows_home(&home, true));
    assert_eq!(refusal(&home), Some(Failure::Closing));
}
