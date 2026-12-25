//! Programs signed in to NAND, over two starts.

use std::io::{Read, Write};
use std::net::TcpStream;

use server::period::PIN_TURN;
use server::platform::Fs;

use super::*;
use crate::tests::wait_until;

/// The server's answer to `asked`, the head's end and body.
fn answer(bench: &Bench, line: &str, asked: &str) -> String {
    let port = bench.app.server.as_ref().unwrap().port();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(stream, "{line} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{asked}").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

/// What a program here gets, 246 810 its NAND PIN.
fn program_gets(bench: &Bench) -> String {
    answer(bench, "GET /:api/types", "Authorization: Basic eDoyNDY4MTA=\r\n\r\n")
}

/// The app on `sd`, serving with NAND access on.
fn with_nand(sd: &Arc<dyn Fs>) -> Bench {
    let start = Settings { is_debug: true, is_nand_on: true, ..answered() };
    let mut bench = Bench::on_card(sd.clone(), &start, Fake::new());
    serve(&mut bench);
    bench
}

/// The app on `sd`, a program signed in to NAND.
fn with_a_program(sd: &Arc<dyn Fs>) -> Bench {
    let bench = with_nand(sd);
    bench.show_nand_pin("246810");
    assert!(program_gets(&bench).starts_with("HTTP/1.1 200"));
    bench
}

fn saved(sd: &Arc<dyn Fs>) -> String {
    String::from_utf8(sd.read_all(SETTINGS_FILE).unwrap()).unwrap()
}

#[test]
fn a_programs_nand_pin_is_saved_and_known_as_expired_in_the_next_start() {
    let sd = card("nand-program");
    let mut bench = with_a_program(&sd);
    bench.app.tick(true);
    wait_until(|| !bench.app.is_settling(), "never saved");
    assert!(saved(&sd).ends_with("\nretired_nand_pins=246810:127.0.0.1\n"), "{}", saved(&sd));
    drop(bench);

    let mut next = Bench::on(sd);
    serve(&mut next);
    next.fake.secret_offers.locked().extend([112_233, 246_810, 975_310]);
    let ui::model::Top::Home(home) = next.screens().0.body else { panic!("not Home") };
    assert_eq!(home.nand_pin.as_deref(), Some("975310"), "never drawn again");
    let answers: Vec<String> = (0..10).map(|_| program_gets(&next)).collect();
    assert!(answers.iter().all(|answer| answer.starts_with("HTTP/1.1 401") && answer.contains("pin_expired")));
    assert!(lines(&next).iter().all(|line| !line.contains("wrong PIN")), "{:?}", lines(&next));
}

#[test]
fn a_nand_pin_sent_just_before_the_app_quits_is_saved() {
    let sd = card("nand-program-quit");
    let mut bench = with_a_program(&sd);
    assert!(!saved(&sd).contains("246810"));
    bench.app.shut_down();
    assert!(saved(&sd).ends_with("\nretired_nand_pins=246810:127.0.0.1\n"), "{}", saved(&sd));
}

/// The NAND PIN Home shows now.
fn shown(bench: &mut Bench) -> Option<String> {
    let ui::model::Top::Home(home) = bench.screens().0.body else { panic!("not Home") };
    home.nand_pin
}

#[test]
fn a_nand_pin_used_by_a_page_is_replaced_by_the_very_next_frame() {
    let mut bench = with_nand(&card("nand-pin-used"));
    // So much traffic that one request more shows nowhere.
    let here = std::net::IpAddr::from([127, 0, 0, 1]);
    bench.app.state.seen(here);
    bench.app.state.received(Some(here), 1 << 40);
    bench.app.state.sent(Some(here), 1 << 40);
    for pin in ["246810", "975310", "135791", "864209"] {
        bench.show_nand_pin(pin);
        assert_eq!(shown(&mut bench).as_deref(), Some(pin));
        let (second, before) = (bench.app.state.uptime().as_secs(), bench.nav.pace(&bench.app, &bench.view));
        let form = "Content-Type: application/x-www-form-urlencoded\r\nContent-Length: 15";
        let signed_in = answer(&bench, "POST /", &format!("{form}\r\n\r\nnand_pin={pin}"));
        assert!(signed_in.starts_with("HTTP/1.1 303"), "{signed_in}");
        let after = bench.nav.pace(&bench.app, &bench.view);
        // Each second draws Home anew: only within one it tells.
        if bench.app.state.uptime().as_secs() == second {
            assert_ne!(before, after, "nothing asks for a frame");
            assert_ne!(shown(&mut bench).as_deref(), Some(pin));
            return;
        }
    }
    panic!("no sign-in within one second");
}

#[test]
fn after_a_sleep_one_clock_missed_no_pin_shown_before_it_is_shown_again() {
    let wakes: [fn(&mut Bench, Instant); 2] =
        [|bench, now| bench.nav.woke(&bench.app, now), |bench, now| bench.app.returned(HOME_PEEK, Behind::Home, now)];
    for (n, wake) in wakes.into_iter().enumerate() {
        let mut bench = with_nand(&card(&format!("nand-pin-slept-{n}")));
        bench.show_nand_pin("246810");
        wake(&mut bench, Instant::now());
        assert_eq!(shown(&mut bench).as_deref(), Some("246810"), "{n}: awake");
        wake(&mut bench, Instant::now() + PIN_TURN * 20);
        let next = shown(&mut bench);
        assert!(next.is_some() && next.as_deref() != Some("246810"), "{n}: {next:?}");
        assert!(program_gets(&bench).contains("pin_expired"), "{n}");
    }
}
