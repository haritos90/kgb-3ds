//! The queue's thread is told, whoever else waits.

use std::sync::mpsc;
use std::thread;

use super::super::park::Parked;
use super::super::slot::Reservation;
use super::worker::Calls;
use super::*;
use crate::state::Unfinished;
use crate::tests::waiting::{PATIENCE, is_silent, wait_some};

const LINK: &str = "http://files.example.com/app.cia";

/// Tells the queue's thread; given the slot and an upload.
type Tells = fn(&Installer, Reservation<'_>, Parked) -> Result<()>;

/// Every way to tell it, beside another waiter.
const WAYS: [(&str, Tells); 6] = [
    ("a package comes", |installer, slot, parked| {
        slot.park(parked);
        let (path, name) = ("/missing.cia".to_string(), "missing.cia".to_string());
        let (origin, crowd) = (Origin::Card { deletes_source: false, chosen: None }, Crowd::silent());
        let warnings = Warnings::default();
        installer.enqueue(Queued { path, name, size: 1, origin, release: None, crowd, warnings }).map(drop)
    }),
    ("an errand comes", |installer, slot, parked| {
        slot.park(parked);
        installer.queue_errand("errand", Versions::default(), None, Box::new(Calls(|| {}))).map(drop)
    }),
    ("a link comes", |installer, slot, parked| {
        slot.park(parked);
        installer.install_links(LINK).map(drop)
    }),
    ("a kept download goes on", |installer, slot, parked| {
        slot.park(parked);
        let (id, link, name) = ("0badf00d".to_string(), LINK.to_string(), "app.cia".to_string());
        let full = Some(link.clone());
        installer.state.list_unfinished(Unfinished { id: id.clone(), link, name, held: 1, total: 2, size: 1, full });
        installer.resume_download(&id)
    }),
    ("an upload pauses", |installer, slot, Parked { live, sink, lease, .. }| {
        installer.park(slot, live, sink, lease);
        Ok(())
    }),
    ("a paused upload is cancelled", |installer, slot, parked| {
        slot.park(parked);
        installer.expire_cancelled();
        Ok(())
    }),
];

#[test]
#[expect(clippy::disallowed_methods, reason = "host test runs an install that waits")]
fn a_cancelled_paused_upload_ends_while_a_converted_install_waits() {
    for (what, tells) in WAYS {
        let (installer, state, fs) = installer_in("told").unwrap();
        let slot = installer.reserve().unwrap();
        let (ends, ended) = mpsc::channel();
        let converted = installer.clone();
        let waits = thread::spawn(move || {
            converted.install_from(&mut b"no package".as_slice(), "converted.cia", 10);
            ends.send(()).unwrap();
        });
        wait_some(|| state.transfers().pop(), "the converted install never waited");
        installer.wake_worker().unwrap();
        // Time for both to fall asleep, the queue's thread last.
        assert!(is_silent(&ended), "it ended without the slot");
        let live = paused(&state, "paused.cia");
        live.active.transfer.cancel();
        let sink = Sink::File(fs.create("/paused.part", None).unwrap());
        tells(&installer, slot, Parked { live, sink, until: Instant::now() + PATIENCE, lease: None }).unwrap();
        wait_until(|| installer.is_idle(), &format!("{what}, and the queue's thread sleeps on"));
        waits.join().unwrap();
        installer.stop();
    }
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test runs the page that resumes")]
fn a_closing_called_off_is_told_to_who_is_about_to_wait() {
    let (installer, state, _) = installer_in("resumed").unwrap();
    state.begin_closing();
    // The queue's thread never started; the test takes its place.
    let queue = installer.queue.locked();
    assert!(installer.is_closing());
    let (page, reopened) = (installer.clone(), state.clone());
    let (tells, told) = mpsc::channel();
    let resumes = thread::spawn(move || {
        reopened.reopen();
        page.resume();
        tells.send(()).unwrap();
    });
    wait_until(|| !state.is_closing(), "the closing was never called off");
    assert!(is_silent(&told), "it was told before it waits, and sleeps on");
    let (queue, waited) = installer.wake.wait_timeout(queue, PATIENCE).unwrap();
    drop(queue);
    assert!(!waited.timed_out(), "nobody told it");
    resumes.join().unwrap();
}
