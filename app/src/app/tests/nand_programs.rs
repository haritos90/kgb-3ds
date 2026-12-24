//! Programs signed in to NAND, over two starts.

use std::io::{Read, Write};
use std::net::TcpStream;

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

#[test]
fn a_programs_nand_pin_is_saved_and_known_as_expired_in_the_next_start() {
    let sd = card("nand-program");
    let mut bench =
        Bench::on_card(sd.clone(), &Settings { is_debug: true, is_nand_on: true, ..answered() }, Fake::new());
    serve(&mut bench);
    bench.show_nand_pin("246810");
    assert!(program_gets(&bench).starts_with("HTTP/1.1 200"));
    bench.app.tick(true);
    wait_until(|| !bench.app.is_settling(), "never saved");
    let saved = || String::from_utf8(sd.read_all(SETTINGS_FILE).unwrap()).unwrap();
    assert!(saved().ends_with("\nretired_nand_pins=246810\n"), "{}", saved());
    // A setting changed since keeps the line.
    bench.app.update_settings(|settings| settings.has_status_marks = true);
    bench.app.shut_down();
    assert!(saved().contains("\nretired_nand_pins=246810\n"), "{}", saved());

    let mut next = Bench::on(sd.clone());
    serve(&mut next);
    next.fake.secret_offers.locked().extend([112_233, 246_810, 975_310]);
    let (top, _) = next.screens();
    let ui::model::Top::Home(home) = top.body else { panic!("not Home") };
    assert_eq!(home.nand_pin.as_deref(), Some("975310"), "never drawn again");
    let answers: Vec<String> = (0..10).map(|_| program_gets(&next)).collect();
    assert!(answers.iter().all(|answer| answer.starts_with("HTTP/1.1 401") && answer.contains("pin_expired")));
    assert!(lines(&next).iter().all(|line| !line.contains("wrong PIN")), "{:?}", lines(&next));
}
