//! Programs signed in to NAND, over two starts.

use std::io::{Read, Write};
use std::net::TcpStream;

use server::platform::Fs;

use super::*;

/// What a program here gets, 246 810 its NAND PIN.
fn program_gets(bench: &Bench) -> String {
    let port = bench.app.server.as_ref().unwrap().port();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let basic = "Authorization: Basic eDoyNDY4MTA=\r\nConnection: close";
    write!(stream, "GET /:api/types HTTP/1.1\r\nHost: localhost\r\n{basic}\r\n\r\n").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

/// The app on `sd`, a program signed in to NAND.
fn with_a_program(sd: &Arc<dyn Fs>) -> Bench {
    let start = Settings { is_debug: true, is_nand_on: true, ..answered() };
    let mut bench = Bench::on_card(sd.clone(), &start, Fake::new());
    serve(&mut bench);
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
    assert!(saved(&sd).ends_with("\nretired_nand_pins=246810\n"), "{}", saved(&sd));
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
    assert!(saved(&sd).ends_with("\nretired_nand_pins=246810\n"), "{}", saved(&sd));
}
