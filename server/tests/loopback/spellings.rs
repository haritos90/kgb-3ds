//! Names a card may hold apart, and spellings of one.

use std::sync::Arc;

use server::card::{self, Wrap};
use server::config::{Settings, UndoSpace};
use server::host::HostSystem;
use server::paths;
use server::platform::Fs;

use crate::fixture::{Fixture, cia, interrupted, ranged, wait_until};

fn console() -> Fixture {
    let settings = Settings { undo_space: UndoSpace::OFF, is_pin_enabled: false, ..Settings::default() };
    Fixture::over(&settings, HostSystem::default(), None, |fs| Arc::new(fs.with_card_names()))
}

fn href(path: &str) -> String {
    paths::href(path, false).to_string()
}

fn address(name: &str) -> String {
    format!("/:api/install/{}", paths::percent_encode(name, b"-._~"))
}

fn read(fixture: &Fixture, path: &str) -> Vec<u8> {
    card::read_capped(fixture.storages.as_ref(), path, 1 << 20).unwrap()
}

fn listed(fixture: &Fixture, folder: &str) -> Vec<String> {
    let mut names = Vec::new();
    fixture
        .storages
        .list(folder, &mut |entry| {
            names.push(entry.name);
            true
        })
        .unwrap();
    names.sort();
    names
}

#[test]
fn two_long_names_a_card_may_hold_apart_upload_apart() {
    // Distinct spares stay apart; held uploads block folded spellings.
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    // Marked spares, then bounded ones.
    for tail in [248, 249] {
        let [dotless, dotted] = ["\u{131}", "i"].map(|head| paths::join("/d", &format!("{head}{}", "x".repeat(tail))));
        let (one, two) = (b"AAAAaaaaaaaa", b"BBBBbbbbbbbb");
        let other_part = Wrap::Upload.around(&dotted);
        let mut file = fixture.storages.create(&other_part, None).unwrap();
        file.write(b"BBBB").unwrap();
        file.finish().unwrap();
        assert_eq!(ranged(&fixture, &href(&dotless), one, 0, 4).status, 202);
        assert_eq!(ranged(&fixture, &href(&dotted), two, 0, 4).status, 409);
        assert_eq!(ranged(&fixture, &href(&dotless), one, 4, 12).status, 201);
        let landed = card::read_capped(fixture.storages.as_ref(), &dotless, 64).unwrap();
        assert_eq!(landed, one, "{} units", paths::units(paths::name(&dotless)));
        assert_eq!(read(&fixture, &other_part), b"BBBB", "other spare kept");
    }
}

#[test]
fn two_long_package_names_a_card_may_hold_apart_spool_apart() {
    let fixture = console();
    let first = cia(0x0004_0000_0007_7700, 100_000);
    let (sent, other) = (cia(0x0004_0000_000A_A000, 100_000), cia(0x0004_0000_000B_B000, 100_000));
    let [dotless, dotted] = ["\u{131}", "i"].map(|head| format!("{head}{}.cia", "x".repeat(240)));
    assert_eq!(ranged(&fixture, &address("first.cia"), &first, 0, 50_000).status, 202);
    assert_eq!(ranged(&fixture, &address(&dotless), &sent, 0, 30_000).status, 202);
    assert_eq!(ranged(&fixture, &address(&dotted), &other, 0, 30_000).status, 409);
    let queued = ranged(&fixture, &address(&dotless), &sent, 30_000, sent.len());
    assert!(queued.status == 202 && queued.text().contains("\"queued\":true"), "{}", queued.text());
    assert_eq!(ranged(&fixture, &address(&dotted), &other, 0, 30_000).status, 202);
    let queued_other = ranged(&fixture, &address(&dotted), &other, 30_000, other.len());
    assert!(queued_other.status == 202 && queued_other.text().contains("\"queued\":true"), "{}", queued_other.text());
    assert_eq!(ranged(&fixture, &address("first.cia"), &first, 50_000, first.len()).status, 201);
    wait_until(|| !fixture.state.is_installing());
    assert_eq!(fixture.state.installs_ok(), 3);
    assert!(*fixture.system.installed.lock().unwrap() == other, "both spooled packages installed in turn");
    let finished = fixture.state.finished_installs();
    for name in [&dotless, &dotted] {
        let entry = finished.iter().rfind(|install| install.name == *name).unwrap();
        assert!(entry.failure.is_none(), "{name}: {:?}", entry.failure);
    }
}

#[test]
fn two_spellings_of_one_name_never_upload_at_once() {
    let fixture = console();
    let all = cia(0x0004_0000_0007_7800, 100_000);
    let files = [("/Notes.txt", "/NOTES.TXT"), ("/Stra\u{df}e.txt", "/STRASSE.TXT")];
    let packages = [("Game.cia", "GAME.CIA"), ("Stra\u{df}e.cia", "STRASSE.CIA")];
    // Each pair: what the first holds, then both addresses.
    let files = files.map(|(held, other)| (held.to_string(), href(held), href(other)));
    let packages = packages.map(|(held, other)| (format!("install/{held}"), address(held), address(other)));
    for (held, first, second) in files.iter().chain(&packages) {
        let stalled = interrupted(&fixture, first, &all, 0, 1000, false);
        wait_until(|| fixture.state.is_uploading_within(held));
        let answer = fixture.call("PUT", second, &[], b"other");
        assert!(
            answer.status == 409 && answer.text().contains("Upload already in progress"),
            "{second}: {}",
            answer.text()
        );
        drop(stalled);
    }
}

#[test]
fn a_ranged_upload_is_never_cut_by_another_folding_the_same() {
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    let [first, second] = ["\u{131}", "i"].map(|head| paths::join("/d", &format!("{head}{}", "x".repeat(249))));
    let (one, two) = (vec![b'a'; 4000], vec![b'b'; 4000]);
    let mut stalled = interrupted(&fixture, &href(&first), &one, 0, 1000, false);
    wait_until(|| fixture.state.received_bytes() >= 1000);
    let plain = fixture.call("PUT", &href(&second), &[], &two);
    assert!(plain.status == 409 && plain.text().contains("Upload already in progress"), "{}", plain.text());
    let range = ranged(&fixture, &href(&second), &two, 0, two.len());
    assert!(range.status == 409 && range.text().contains("Upload already in progress"), "{}", range.text());
    let part = format!("/:api/part?path={}", href(&second));
    for method in ["GET", "POST", "DELETE"] {
        let answer = fixture.call(method, &part, &[], b"");
        assert!(answer.status == 409 && answer.text().contains("Upload still running"), "{method}: {}", answer.text());
    }
    stalled.send(&one[1000..]);
    assert_eq!(stalled.response(false).status, 201);
    assert_eq!(read(&fixture, &first), one);
    assert_eq!(listed(&fixture, "/d"), [paths::name(&first)]);
}

#[test]
fn a_plain_upload_is_never_cut_by_another_folding_the_same() {
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    let [first, second] = ["\u{131}", "i"].map(|head| paths::join("/d", &format!("{head}{}", "x".repeat(249))));
    let (one, two) = (vec![b'a'; 4000], vec![b'b'; 4000]);
    let mut client = fixture.connect();
    client.send(format!("PUT {} HTTP/1.1\r\nHost: x\r\nContent-Length: 4000\r\n\r\n", href(&first)).as_bytes());
    client.send(&one[..1000]);
    wait_until(|| fixture.state.received_bytes() >= 1000);
    let part = format!("/:api/part?path={}", href(&second));
    for method in ["GET", "POST", "DELETE"] {
        let answer = fixture.call(method, &part, &[], b"");
        assert!(answer.status == 409 && answer.text().contains("Upload still running"), "{method}: {}", answer.text());
    }
    let range = ranged(&fixture, &href(&second), &two, 0, two.len());
    assert!(range.status == 409 && range.text().contains("Upload already in progress"), "{}", range.text());
    client.send(&one[1000..]);
    assert_eq!(client.response(false).status, 201);
    assert_eq!(read(&fixture, &first), one);
    assert_eq!(listed(&fixture, "/d"), [paths::name(&first)]);
}

#[test]
fn two_spellings_taken_in_turn_never_meet_in_one_part() {
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    let long = "x".repeat(250);
    let pairs = [
        ("Notes.txt".to_string(), "NOTES.TXT".to_string()),
        ("Stra\u{df}e.txt".to_string(), "STRASSE.TXT".to_string()),
        (format!("N{long}"), format!("n{long}")),
    ];
    let (first, second) = (b"AAAAaaaaaaaa", b"BBBBbbbbbbbb");
    for (one, other) in pairs {
        let [first_path, other_path] = [one, other].map(|name| paths::join("/d", &name));
        assert_eq!(ranged(&fixture, &href(&first_path), first, 0, 4).status, 202);
        let clash = ranged(&fixture, &href(&other_path), second, 0, 4);
        assert!(
            clash.status == 409 && clash.text().contains("Upload already in progress"),
            "{other_path}: {}",
            clash.text()
        );
        let resume = ranged(&fixture, &href(&other_path), second, 4, 12);
        assert!(
            resume.status == 409 && resume.text().contains("Upload already in progress"),
            "{other_path}: {}",
            resume.text()
        );
        assert_eq!(ranged(&fixture, &href(&first_path), first, 4, 12).status, 201);
        assert_eq!(read(&fixture, &first_path), first, "{} units", paths::units(paths::name(&first_path)));
    }
}

#[test]
fn two_senders_on_one_spelling_in_turn_never_meet_in_one_part() {
    let fixture = console();
    fixture.storages.mkdir("/d").unwrap();
    let path = "/d/report.bin";
    let (first, second) = (b"AAAAaaaaaaaa", b"BBBBbbbbbbbb");
    assert_eq!(ranged(&fixture, &href(path), first, 0, 4).status, 202);
    let clash = ranged(&fixture, &href(path), second, 0, 4);
    assert!(clash.status == 409 && clash.text().contains("Upload already in progress"), "{}", clash.text());
    let plain = fixture.call("PUT", &href(path), &[], second);
    assert!(plain.status == 409 && plain.text().contains("Upload already in progress"), "{}", plain.text());
    assert_eq!(ranged(&fixture, &href(path), first, 4, 12).status, 201);
    assert_eq!(read(&fixture, path), first);
}
