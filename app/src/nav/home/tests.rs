use std::net::{IpAddr, Ipv4Addr};

use server::config::Settings;
use server::state::{Job, Kind as JobKind, Reach, Subject};
use ui::model::{HomeControls, Key, Tab};

use super::*;
use crate::nav::Flow;
use crate::nav::tests::{answer, on, prompt, words};
use crate::tests::{Bench, answered};

fn server(bench: &mut Bench) -> Home {
    let Top::Home(home) = bench.screens().0.body else { panic!("not the first tab") };
    *home
}

fn controls(bench: &mut Bench) -> HomeControls {
    let Bottom::Home(controls) = bench.screens().1.body else { panic!("not the first tab") };
    controls
}

/// The row of values under the tiles: label, value, warning.
fn plaques(bench: &mut Bench) -> Vec<(String, String, bool)> {
    let values = server(bench).values.into_iter();
    values.map(|plaque| (plaque.fact.label, plaque.fact.value, plaque.is_warning)).collect()
}

/// The value of the plaque `label`, and whether it warns.
fn plaque(bench: &mut Bench, label: &str) -> Option<(String, bool)> {
    plaques(bench).into_iter().find(|(own, ..)| own == label).map(|(_, value, warns)| (value, warns))
}

#[test]
fn only_the_wait_for_wifi_is_a_warning_on_the_server_card() {
    let mut bench = on("server-wifi-wait", Tab::Home);
    let mut state = |note: Note| {
        bench.view.status.note = note;
        server(&mut bench).serve
    };
    assert_eq!(state(Note::WaitingForWifi), Serve::Waiting);
    assert_eq!(state(Note::Stopped), Serve::Off);
    assert_eq!(state(Note::NoRandom), Serve::Off);
}

#[test]
fn b_asks_before_it_stops_the_server_and_starts_it_at_once() {
    let mut bench = on("server-stop", Tab::Home);
    bench.app.should_serve = true;
    assert!(controls(&mut bench).stops_server);
    answer(&mut bench, Key::B);
    assert!(matches!(bench.nav.ask, Some(Ask::StopServer { transfers: 0 })) && bench.app.should_serve);
    answer(&mut bench, Key::B);
    assert!(bench.nav.ask.is_none() && bench.app.should_serve, "B again keeps it");
    answer(&mut bench, Key::B);
    answer(&mut bench, Key::Y);
    assert!(!bench.app.should_serve);
    assert!(!controls(&mut bench).stops_server);
    answer(&mut bench, Key::B);
    assert!(bench.app.should_serve && bench.nav.ask.is_none(), "a start asks nothing");
}

#[test]
fn the_stop_question_counts_the_open_connections_until_it_is_answered() {
    let mut bench = on("server-stop-count", Tab::Home);
    bench.app.should_serve = true;
    let copy = bench.app.state.begin(Job::new(JobKind::Copy, Subject::Name("b".into())), 9, Reach::Anywhere);
    answer(&mut bench, Key::B);
    let lines = |bench: &mut Bench| {
        bench.nav.tick(&bench.app, true);
        words(&prompt(bench)).2
    };
    assert!(lines(&mut bench).is_empty(), "no connection carries the copy");
    let peer = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));
    let upload = bench.app.state.begin_from(peer, Job::new(JobKind::Upload, Subject::Name("a.cia".into())), 9, 0);
    assert_eq!(lines(&mut bench), [language::counted(Label::PromptTransfersRunning, 1)]);
    bench.press(Key::Y);
    assert!(bench.app.should_serve, "Y as the line appears stops nothing");
    drop(upload);
    assert!(lines(&mut bench).is_empty(), "the upload is over");
    drop(copy);
}

#[test]
fn select_turns_the_lcds_off_unless_the_options_are_open() {
    let mut bench = on("server-lcd-off", Tab::Home);
    assert!(matches!(bench.press(Key::Select), Flow::Dark));
    let job = bench.app.state.begin(Job::new(JobKind::Copy, Subject::Name("b".into())), 9, Reach::Anywhere);
    bench.press(Key::A);
    assert!(bench.nav.home.has_options());
    assert!(matches!(bench.press(Key::Select), Flow::Stay));
    drop(job);
}

#[test]
fn the_options_take_the_servers_keys() {
    let mut bench = on("server-under-options", Tab::Home);
    bench.app.should_serve = true;
    let job = bench.app.state.begin(Job::new(JobKind::Copy, Subject::Name("b".into())), 9, Reach::Anywhere);
    for key in [Key::X, Key::Y, Key::B] {
        bench.press(Key::A);
        assert!(bench.nav.home.has_options());
        bench.press(key);
        assert!(bench.nav.ask.is_none() && bench.nav.qr.is_none(), "{key:?} reached the server's row");
        bench.nav.home.enter();
    }
    drop(job);
}

#[test]
fn a_qr_code_without_a_server_says_why_there_is_none() {
    let mut bench = on("server-no-code", Tab::Home);
    bench.view.status.note = Note::Stopped;
    assert!(!controls(&mut bench).is_serving);
    bench.press(Key::X);
    assert!(bench.nav.qr.is_none());
    let said = Note::Stopped.text();
    assert_eq!(bench.toast(), Some(format!("Not opened: {said}")));
}

#[test]
fn devices_in_use_come_first_and_a_nameless_one_shows_its_address() {
    let mut bench = on("server-devices", Tab::Home);
    let ip = |last: u8| Ipv4Addr::new(192, 168, 1, last);
    [31, 20].into_iter().for_each(|last| bench.app.state.seen(IpAddr::V4(ip(last))));
    assert!(bench.app.state.names_due(Instant::now(), Duration::ZERO, 1).contains(&ip(31)));
    assert!(bench.app.state.name_device(ip(31), "Desk-Laptop".into()));
    let shown = server(&mut bench).devices;
    let names: Vec<(&str, bool)> = shown.iter().map(|device| (device.name.as_str(), device.is_active)).collect();
    assert_eq!(names, [("192.168.1.20", true), ("Desk-Laptop", true)], "in an order that stays");
    bench.app.state.seen(IpAddr::V4(ip(31)));
    let again: Vec<String> = server(&mut bench).devices.into_iter().map(|device| device.name).collect();
    assert_eq!(again, ["192.168.1.20", "Desk-Laptop"], "a request moves no row");
}

#[test]
fn the_lcd_time_counts_down_rounded_up_and_reads_never_without_one() {
    let mut bench = on("server-dark-in", Tab::Home);
    bench.view.dark_in = Some(Duration::from_millis(61_200));
    assert_eq!(plaque(&mut bench, "LCD off in"), Some(("1:02".into(), false)));
    bench.view.dark_in = None;
    assert_eq!(
        (plaque(&mut bench, "LCD off in"), plaque(&mut bench, "LCD off")),
        (None, Some(("Never".into(), false)))
    );
}

#[test]
fn the_network_is_named_and_a_lost_one_warns() {
    let mut bench = on("server-network", Tab::Home);
    bench.view.status.has_wifi = true;
    bench.view.status.name_network(Some("Attic"));
    assert_eq!(plaque(&mut bench, "Wi-Fi"), Some(("Attic".into(), false)));
    bench.view.status.name_network(None);
    assert_eq!(plaque(&mut bench, "Wi-Fi"), Some((language::UNKNOWN.into(), false)));
    bench.view.status.has_wifi = false;
    assert_eq!(plaque(&mut bench, "Wi-Fi"), Some(("Not connected".into(), true)));
}

#[test]
fn a_page_or_bonjour_turned_off_shows_in_the_values() {
    let mut bench = on("server-all-on", Tab::Home);
    let port = bench.app.state.settings().port;
    assert_eq!(plaque(&mut bench, "Port"), Some((format!("{port} · Bonjour"), false)));
    assert_eq!(plaque(&mut bench, "Web page"), None);
    let mut off = Bench::new("server-page-off", Some(&Settings { has_web_page: false, has_mdns: false, ..answered() }));
    assert_eq!(plaque(&mut off, "Port"), Some((port.to_string(), false)));
    assert_eq!(plaque(&mut off, "Web page"), Some(("Off".into(), false)));
}
