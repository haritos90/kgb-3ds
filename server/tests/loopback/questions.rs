//! What a `GET` leaves as it was.

use std::fs;
use std::sync::atomic::Ordering;

use crate::fixture::{Fixture, cia, interrupted, ranged, wait_until};

#[test]
fn asking_for_held_bytes_never_cuts_a_live_upload() {
    let fixture = Fixture::new();
    let package = "/:api/install/live.cia";
    for (target, asked) in [("/live.bin", "/:api/part?path=/live.bin"), (package, package)] {
        let bytes = cia(0x0004_0000_0005_5D00, 100_000);
        let before = fixture.state.received_bytes();
        let mut client = interrupted(&fixture, target, &bytes, 0, 50_000, false);
        wait_until(|| fixture.state.received_bytes() >= before + 50_000);
        let answer = fixture.call("GET", asked, &[], b"");
        assert_eq!(answer.status, 409, "{target}: {}", answer.text());
        client.send(&bytes[50_000..]);
        assert_eq!(client.response(false).status, 201, "{target}");
    }
}

#[test]
fn asking_for_held_bytes_never_ends_a_paused_upload() {
    let fixture = Fixture::new();
    assert_eq!(ranged(&fixture, "/held.bin", b"AAAAaaaa", 0, 4).status, 202);
    fs::remove_file(fixture.root.join(".held.bin.kgb-part")).unwrap();
    let ask = |method| fixture.call(method, "/:api/part?path=/held.bin&size=8", &[], b"").text().to_string();
    assert_eq!(ask("GET"), "{\"received\":0}");
    assert!(fixture.state.holds("/held.bin"));
    assert_eq!(ask("POST"), "{\"received\":0}");
    assert!(!fixture.state.holds("/held.bin"));
}

#[test]
fn asking_about_a_game_file_makes_no_folder() {
    let fixture = Fixture::new();
    let answer = fixture.call("GET", "/:api/install/Game.nds", &[], b"");
    assert_eq!((answer.status, answer.text()), (200, "{\"received\":0}"));
    assert!(!fixture.root.join("roms").exists());
}

#[test]
fn only_a_post_reads_the_titles_again() {
    let fixture = Fixture::new();
    let forgotten = || fixture.system.forgotten.load(Ordering::Relaxed);
    // An older page asks so; it gets what is known.
    let known = fixture.call("GET", "/:api/titles?names=1&refresh=1", &[], b"");
    assert_eq!((known.status, known.text(), forgotten()), (200, "{\"reading\":0,\"titles\":[]}", 0));
    let again = fixture.call("POST", "/:api/titles?names=1", &[], b"");
    assert_eq!((again.status, again.text(), forgotten()), (200, known.text(), 1));
    let stranger = [("Origin", "http://other.example"), ("Host", "192.168.1.30")];
    assert_eq!((fixture.call("POST", "/:api/titles", &stranger, b"").status, forgotten()), (403, 1));
}
