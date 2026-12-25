use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::thread;

use super::*;

#[test]
fn nothing_opens_while_home_or_sleep_has_the_console() {
    let service = Lifecycle::here();
    assert_eq!(service.when_here(|| 1), Some(1));
    service.suspend(|| {});
    assert_eq!(service.when_here(|| 1), None);
    // Sleep behind HOME, and the app back from both.
    service.suspend(|| {});
    service.resume();
    assert_eq!(service.when_here(|| 1), Some(1));
    service.close();
    service.resume();
    assert_eq!(service.when_here(|| 1), None, "a closing app opens nothing");
}

#[test]
fn home_waits_for_a_service_that_opens_or_closes() {
    let service = Lifecycle::here();
    let is_locked = || service.stage.try_locked().is_none();
    assert!(!is_locked());
    assert_eq!(service.when_here(is_locked), Some(true));
    assert!(service.when_back(|_| is_locked()));
    assert!(service.suspend(is_locked), "nothing changes while it stops");
}

/// What a waiting change is told, once `back` ran.
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn heard_after(back: fn(&Lifecycle)) -> bool {
    let (service, is_back) = (Lifecycle::here(), AtomicBool::new(false));
    let (asks, asked) = channel();
    service.suspend(|| {});
    thread::scope(|scope| {
        let waiting = scope.spawn(|| {
            asks.send(()).unwrap();
            service.when_back(|is_closing| {
                assert!(is_back.load(Ordering::Acquire), "it ran while away");
                is_closing
            })
        });
        asked.recv().unwrap();
        is_back.store(true, Ordering::Release);
        back(&service);
        waiting.join().unwrap()
    })
}

#[test]
fn what_waits_goes_on_when_back_and_when_the_app_closes() {
    assert!(!heard_after(Lifecycle::resume));
    assert!(heard_after(Lifecycle::close));
}
