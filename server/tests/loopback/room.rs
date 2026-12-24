//! Undo entries leave only for bytes that arrived.

use std::fs;
use std::sync::Arc;

use server::config::Settings;
use server::host::HostSystem;

use crate::fixture::{Client, Fixture, cia, wait_until};
use crate::small_card::SmallCard;
use crate::undo::card;

const MB: usize = 1 << 20;
/// Room on the card, in bytes.
const CARD: u64 = 4 << 20;

/// A card with `kept` entries of 1 MB in undo.
fn console(kept: usize) -> Fixture {
    let quiet = Settings { is_pin_enabled: false, ..Settings::default() };
    let fixture = Fixture::over(&quiet, HostSystem::default(), None, |fs| Arc::new(SmallCard::<CARD>(fs)));
    for at in 0..kept {
        fs::write(fixture.root.join(format!("old-{at}.bin")), vec![1; MB]).unwrap();
        assert_eq!(fixture.call("DELETE", &format!("/old-{at}.bin"), &[], b"").status, 204);
    }
    fixture
}

/// The undo entries, oldest first.
pub fn kept(fixture: &Fixture) -> Vec<u32> {
    server::undo::entries(&card(fixture), &fixture.state).unwrap().iter().map(|entry| entry.id).collect()
}

/// Starts a PUT of `total` bytes, sending `sent` of them.
pub fn begun(fixture: &Fixture, path: &str, total: usize, sent: usize) -> Client {
    let before = fixture.state.received_bytes();
    let mut client = fixture.connect();
    client.send(format!("PUT {path} HTTP/1.1\r\nHost: x\r\nContent-Length: {total}\r\n\r\n").as_bytes());
    client.send(&vec![7; sent]);
    wait_until(|| fixture.state.received_bytes() >= before + sent as u64);
    client
}

/// Starts installing `package`, sending `sent` bytes of it.
pub fn installing(fixture: &Fixture, package: &[u8], sent: usize) -> Client {
    let before = fixture.state.received_bytes();
    let mut client = fixture.connect();
    let head = format!("PUT /:api/install/a.cia HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n", package.len());
    client.send(head.as_bytes());
    client.send(&package[..sent]);
    wait_until(|| fixture.state.received_bytes() >= before + sent as u64);
    client
}

/// Waits until the last request and its job ended.
pub fn at_rest(fixture: &Fixture) {
    wait_until(|| fixture.state.transfers().is_empty());
}

fn has(fixture: &Fixture, path: &str) -> bool {
    fixture.root.join(path).exists()
}

/// Names in the card's root that a stopped upload left.
fn parts(fixture: &Fixture) -> usize {
    let is_part = |entry: &fs::DirEntry| entry.file_name().to_string_lossy().ends_with("part");
    fs::read_dir(&fixture.root).unwrap().filter_map(Result::ok).filter(is_part).count()
}

#[test]
fn an_upload_cancelled_after_one_percent_costs_no_entry() {
    let fixture = console(3);
    let mut client = begun(&fixture, "/big.bin", 3 * MB, 3 * MB / 100);
    let id = fixture.state.transfers()[0].id();
    assert_eq!(fixture.call("POST", &format!("/:api/cancel?id={id}"), &[], b"").status, 200);
    client.send(&vec![7; MB / 8]);
    at_rest(&fixture);
    assert_eq!((kept(&fixture).len(), parts(&fixture), has(&fixture, "big.bin")), (3, 0, false));
}

#[test]
fn a_head_without_a_body_costs_no_entry() {
    let fixture = console(3);
    for path in ["/big.bin", "/:api/install/big.cia"] {
        fixture.logged_at_rest();
        let client = begun(&fixture, path, 3 * MB, 0);
        wait_until(|| fixture.state.connections() > 0);
        drop(client);
    }
    fixture.logged_at_rest();
    assert_eq!((kept(&fixture).len(), parts(&fixture)), (3, 0));
}

#[test]
fn a_broken_upload_costs_the_entries_its_bytes_needed() {
    let fixture = console(3);
    let before = kept(&fixture);
    // About 1 MB is free; the second needs an entry.
    drop(begun(&fixture, "/big.bin", 3 * MB, 3 * MB / 2));
    fixture.logged_at_rest();
    assert_eq!(kept(&fixture), before[1..], "the oldest left");
    assert_eq!((parts(&fixture), has(&fixture, "big.bin")), (0, false));
}

#[test]
fn a_whole_upload_leaves_the_entries_it_did_not_need() {
    let fixture = console(3);
    let before = kept(&fixture);
    assert_eq!(fixture.call("PUT", "/big.bin", &[], &vec![2; 5 * MB / 2]).status, 201);
    assert_eq!(fs::read(fixture.root.join("big.bin")).unwrap(), vec![2; 5 * MB / 2]);
    assert_eq!(kept(&fixture), before[2..]);
    // Not even an empty undo space holds it.
    assert_eq!(fixture.call("PUT", "/huge.bin", &[], &vec![2; 3 * MB]).status, 507);
    assert_eq!(kept(&fixture), before[2..]);
}

#[test]
fn a_card_that_fills_in_the_middle_costs_no_more_entries() {
    let fixture = console(1);
    fs::write(fixture.root.join("big.bin"), b"old").unwrap();
    let mut client = begun(&fixture, "/big.bin", 7 * MB / 2, MB);
    // Another program fills what the plan counted on.
    fs::write(fixture.root.join("other.bin"), vec![3; 3 * MB / 2]).unwrap();
    client.send(&vec![7; 5 * MB / 2]);
    at_rest(&fixture);
    assert_eq!(client.response(false).status, 507);
    assert_eq!((kept(&fixture).len(), parts(&fixture)), (1, 0));
    assert_eq!(fs::read(fixture.root.join("big.bin")).unwrap(), b"old");
}

#[test]
fn two_uploads_at_once_never_count_the_same_room() {
    let fixture = console(0);
    let mut first = begun(&fixture, "/first.bin", 5 * MB / 2, MB);
    assert_eq!(fixture.call("PUT", "/second.bin", &[], &vec![2; 2 * MB]).status, 507);
    first.send(&vec![7; 3 * MB / 2]);
    assert_eq!(first.response(false).status, 201);
    // With entries to go, the second takes those instead.
    let fixture = console(2);
    let mut first = begun(&fixture, "/first.bin", 3 * MB / 2, MB);
    assert_eq!(fixture.call("PUT", "/second.bin", &[], &vec![2; MB]).status, 201);
    assert_eq!(kept(&fixture).len(), 1);
    first.send(&vec![7; MB / 2]);
    assert_eq!(first.response(false).status, 201);
    assert_eq!(kept(&fixture).len(), 1);
}

#[test]
fn an_upload_beside_a_waiting_package_leaves_its_room() {
    let fixture = console(0);
    let hold = fixture.installer.hold().unwrap();
    let package = cia(0x0004_0000_00AB_C100, 5 * MB / 2);
    let mut sending = installing(&fixture, &package, MB);
    assert_eq!(fixture.call("PUT", "/second.bin", &[], &vec![2; 2 * MB]).status, 507);
    sending.send(&package[MB..]);
    assert_eq!(sending.response(false).status, 202);
    drop(hold);
    wait_until(|| !fixture.state.is_installing());
}

#[test]
fn an_upload_beside_an_install_leaves_its_room() {
    let fixture = console(0);
    let package = cia(0x0004_0000_00AB_C300, 5 * MB / 2);
    let mut client = installing(&fixture, &package, MB);
    assert_eq!(fixture.call("PUT", "/second.bin", &[], &vec![2; 5 * MB / 2]).status, 507);
    client.send(&package[MB..]);
    assert_eq!(client.response(false).status, 201);
    assert_eq!(fixture.call("PUT", "/second.bin", &[], &vec![2; 5 * MB / 2]).status, 201);
}

#[test]
fn a_waiting_card_package_that_is_cancelled_costs_no_entry() {
    let fixture = console(1);
    fs::write(fixture.root.join("a.cia"), cia(0x0004_0000_00AB_C400, 7 * MB / 4)).unwrap();
    let hold = fixture.installer.hold().unwrap();
    assert_eq!(fixture.call("POST", "/:api/install?path=/a.cia", &[], b"").status, 202);
    let id = fixture.state.transfers()[0].id();
    assert_eq!(fixture.call("POST", &format!("/:api/cancel?id={id}"), &[], b"").status, 200);
    drop(hold);
    at_rest(&fixture);
    assert_eq!((kept(&fixture).len(), has(&fixture, "a.cia")), (1, true));
}

#[test]
fn an_undo_while_an_upload_runs_brings_the_file_back_whole() {
    let fixture = console(3);
    let before = kept(&fixture);
    let mut client = begun(&fixture, "/big.bin", 7 * MB / 2, MB / 2);
    let restored = fixture.call("POST", &format!("/:api/undo/restore?id={}", before[2]), &[], b"");
    assert!(restored.status < 300, "{}", restored.text());
    wait_until(|| has(&fixture, "old-2.bin"));
    client.send(&vec![7; 3 * MB]);
    assert_eq!(client.response(false).status, 507);
    assert_eq!(fs::read(fixture.root.join("old-2.bin")).unwrap(), vec![1; MB]);
    assert_eq!(kept(&fixture), before[..2], "nothing left for an upload that could not end");
}

#[test]
fn an_upload_begun_again_finds_the_room_its_stalled_self_held() {
    let fixture = console(1);
    let all = vec![5; 5 * MB / 2];
    let range = format!("bytes 0-{}/{}", all.len() - 1, all.len());
    let mut stalled = fixture.connect();
    let head = format!("PUT /big.bin HTTP/1.1\r\nHost: x\r\nX-KGB-Upload: abc\r\nContent-Range: {range}\r\n");
    stalled.send(format!("{head}Content-Length: {}\r\n\r\n", all.len()).as_bytes());
    stalled.send(&all[..MB]);
    wait_until(|| fixture.state.received_bytes() >= MB as u64);
    let headers = [("X-KGB-Upload", "abc"), ("Content-Range", range.as_str())];
    let again = fixture.call("PUT", "/big.bin", &headers, &all);
    assert_eq!(again.status, 201, "{}", again.text());
    drop(stalled);
    assert_eq!((kept(&fixture).len(), parts(&fixture)), (1, 0));
}
