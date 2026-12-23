//! A closed lid while the server is away: one grace.

use std::sync::Arc;
use std::time::Duration;

use server::config::Settings;
use server::host::HostSystem;
use server::net::Server;

use super::{Bench, MOMENT, NO_INPUT, Presence, SERVING_UNDER_LID, Work};
use crate::note::Note;
use crate::period::SERVING_GRACE;
use crate::tests::{Bench as AppBench, answered};

const SECOND: Duration = Duration::from_secs(1);

/// Serving under a closed lid, one frame in.
fn serving() -> Bench {
    let mut bench = Bench::new(&Settings::default());
    bench.work = SERVING_UNDER_LID;
    bench.console.lid_open = false;
    bench.frame(NO_INPUT, None);
    assert!(!bench.console.allowed.sleep && bench.lights.is_under_lid());
    bench
}

impl Bench {
    /// A frame `by` later with `server` so; true sleeps.
    fn sleeps(&mut self, by: Duration, server: Presence) -> bool {
        self.later(by);
        self.work = Work { server, ..Work::default() };
        self.frame(NO_INPUT, None);
        self.console.allowed.sleep
    }
}

#[test]
fn a_second_without_the_server_keeps_a_closed_lid_awake() {
    let mut bench = serving();
    assert!(!bench.sleeps(SECOND, Presence::Away), "one lost second of Wi-Fi");
    assert!(!bench.sleeps(SECOND, Presence::Coming), "the server starts again");
    assert!(!bench.sleeps(SECOND, Presence::Here));
    assert!(bench.lights.is_under_lid() && bench.console.asked() == [false], "the screens stayed dark");
    assert_eq!(bench.console.slept_unserved, 0);
}

#[test]
fn an_outage_past_the_grace_sleeps_and_says_so_once() {
    let mut bench = serving();
    assert!(!bench.sleeps(SECOND, Presence::Away));
    assert!(!bench.sleeps(SERVING_GRACE.saturating_sub(MOMENT), Presence::Away));
    assert_eq!(bench.console.slept_unserved, 0);
    assert!(bench.sleeps(MOMENT, Presence::Away));
    // A start that fails is awaited, without a new grace.
    assert!(!bench.sleeps(SECOND, Presence::Coming));
    assert!(bench.sleeps(SECOND, Presence::Away));
    assert_eq!(bench.console.slept_unserved, 1);
    // A server that ran again ends the outage.
    assert!(!bench.sleeps(SECOND, Presence::Here));
    assert!(!bench.sleeps(SECOND, Presence::Away));
    assert!(bench.sleeps(SERVING_GRACE, Presence::Away));
    assert_eq!(bench.console.slept_unserved, 2);
}

#[test]
fn an_outage_with_the_lid_open_tells_of_no_sleep_until_it_shuts() {
    let mut bench = Bench::new(&Settings::default());
    assert!(!bench.sleeps(SECOND, Presence::Away));
    assert!(bench.sleeps(SERVING_GRACE, Presence::Away), "it may sleep");
    assert_eq!(bench.console.slept_unserved, 0, "but the lid is open");
    bench.console.lid_open = false;
    assert!(bench.sleeps(SECOND, Presence::Away) && bench.sleeps(SECOND, Presence::Away));
    assert_eq!(bench.console.slept_unserved, 1);
}

#[test]
fn a_server_switched_off_lets_a_closed_lid_sleep_at_once() {
    let mut bench = serving();
    assert!(bench.sleeps(MOMENT, Presence::Unwanted));
    let mut away = serving();
    assert!(!away.sleeps(SECOND, Presence::Away));
    assert!(away.sleeps(SECOND, Presence::Unwanted), "switched off while Wi-Fi is gone");
    assert_eq!((bench.console.slept_unserved, away.console.slept_unserved), (0, 0));
}

#[test]
fn the_wish_to_serve_outlives_the_server() {
    let mut app = AppBench::new("presence", Some(&answered())).app;
    app.should_serve = true;
    assert_eq!(app.presence(), Presence::Away);
    let installer = app.installer().unwrap();
    let server = Server::start(Arc::new(HostSystem::default()), app.storages.clone(), app.state.clone(), installer, 0);
    app.server = Some(server.unwrap());
    assert_eq!(app.presence(), Presence::Here);
    let mut bench = serving();
    app.restart(Note::SocketSizeChanged, bench.console.now);
    assert!(app.server.is_none() && app.presence() == Presence::Coming, "the old server lets go");
    assert!(!bench.sleeps(MOMENT, app.presence()));
    app.tick(false);
    assert_eq!((app.presence(), &app.note), (Presence::Away, &Note::WaitingForWifi));
    assert!(!bench.sleeps(MOMENT, app.presence()));
    app.toggle();
    assert!(bench.sleeps(MOMENT, app.presence()), "the user stopped it");
}
