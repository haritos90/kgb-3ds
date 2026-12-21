//! The running app replaced over the network: signed releases only.

use ed25519_compact::{KeyPair, Seed};
use lang::Language;
use server::bytes::hex;
use server::config::Settings;
use server::failure::{Failure, Fault};
use server::host::HostSystem;
use server::platform::{Media, Titles};
use server::signature::Key;
use sha2::{Digest, Sha256};

use crate::fixture::{Fixture, Response, base64, cia, ranged, ticket, wait_until};

const OWN: u64 = 0x0004000000ABC000;
const OTHER: u64 = 0x0004000000ABC100;
const SELF_PATH: &str = "/:api/install/self.cia";
/// Where a package's title version sits.
const VERSION_AT: usize = 0x221C;

fn quiet() -> Settings {
    Settings { is_pin_enabled: false, ..Settings::default() }
}

/// Stands in for the release key, which stays private.
fn stand_in() -> KeyPair {
    KeyPair::from_seed(Seed::new([7; Seed::BYTES]))
}

/// A console running `OWN`, which may replace itself.
fn replacing(settings: &Settings, key: Key) -> Fixture {
    let mut system = HostSystem::default();
    system.own = Some((OWN, Media::Sd));
    system.replaces = true;
    Fixture::trusting(settings, system, key)
}

/// The headers a deploy sends with `package`, signed by `key`.
fn release(key: &KeyPair, package: &[u8]) -> Vec<(&'static str, String)> {
    let line = format!("0.30.0\t{}", hex(&Sha256::digest(package)));
    let signature = key.sk.sign(format!("{line}\n").as_bytes(), None);
    vec![("X-Kgb-Release", line), ("X-Kgb-Signature", base64(signature.as_ref()))]
}

fn borrowed<'a>(headers: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    headers.iter().map(|(name, value)| (*name, value.as_str())).collect()
}

/// A range of `all`, sent with `headers`.
fn ranged_with(fixture: &Fixture, all: &[u8], start: usize, end: usize, headers: &[(&str, &str)]) -> Response {
    let range = format!("bytes {start}-{}/{}", end - 1, all.len());
    let sent: Vec<(&str, &str)> =
        [("Content-Range", range.as_str())].into_iter().chain(headers.iter().copied()).collect();
    fixture.call("PUT", SELF_PATH, &sent, &all[start..end])
}

/// Why the last install of `self.cia` failed, if it did.
fn self_ended(fixture: &Fixture) -> Option<Failure> {
    let installs = fixture.state.finished_installs();
    let last = installs.iter().rev().find(|install| install.name == "self.cia").unwrap();
    last.failure.as_ref().map(|fault| fault.failure)
}

#[test]
fn the_running_app_updates_itself_only_from_a_signed_release() {
    let fixture = replacing(&quiet(), Key(*stand_in().pk));
    let package = cia(OWN, 64);
    let unsigned = fixture.call("PUT", SELF_PATH, &[], &package);
    assert!(unsigned.status == 403 && unsigned.text().contains("not signed"), "{}", unsigned.text());
    let signed = release(&stand_in(), &package);
    let updated = fixture.call("PUT", SELF_PATH, &borrowed(&signed), &package);
    assert_eq!(updated.status, 201, "{}", updated.text());
    assert!(updated.text().contains("\"restarting\":true"));
    assert!(*fixture.system.installed.lock().unwrap() == package);
    // The version now running is refused before its body.
    let again = fixture.call("PUT", SELF_PATH, &borrowed(&signed), &package);
    assert!(again.status == 409 && again.text().contains("already installed"), "{}", again.text());
    // Another package under the signed line fails at its end.
    let mut swapped = package.clone();
    swapped[VERSION_AT..VERSION_AT + 2].copy_from_slice(&1u16.to_be_bytes());
    let refused = fixture.call("PUT", SELF_PATH, &borrowed(&signed), &swapped);
    assert!(refused.status == 409 && refused.text().contains("not the signed release"), "{}", refused.text());
    assert!(!fixture.system.titles(false).unwrap().iter().any(|title| title.id == OWN));
    // Another key, or half the proof, fails before the body.
    let foreign = KeyPair::from_seed(Seed::new([9; Seed::BYTES]));
    assert_eq!(fixture.call("PUT", SELF_PATH, &borrowed(&release(&foreign, &package)), &package).status, 403);
    assert_eq!(fixture.call("PUT", SELF_PATH, &borrowed(&signed[..1]), &package).status, 403);
    // Other packages need no signature.
    let other = fixture.call("PUT", "/:api/install/other.cia", &[], &cia(OTHER, 64));
    assert!(other.status == 201 && !other.text().contains("restarting"), "{}", other.text());
    assert_eq!(fixture.call("PUT", "/:api/install/self.tik", &[], &ticket(OWN)).status, 409);
    assert_eq!(fixture.call("DELETE", "/:api/titles/0004000000ABC000?media=sd", &[], b"").status, 409);
}

#[test]
fn debug_mode_still_requires_a_signed_release() {
    let debug = replacing(&Settings { is_debug: true, ..quiet() }, Key(*stand_in().pk));
    let package = cia(OWN, 64);
    let unsigned = debug.call("PUT", SELF_PATH, &[], &package);
    assert_eq!(unsigned.status, 403, "{}", unsigned.text());
    assert!(unsigned.text().contains("\"code\":\"unsigned_release\""), "{}", unsigned.text());
    assert_eq!(self_ended(&debug), Some(Failure::UnsignedRelease));
    // Ranged unsigned PUT is also refused with debug on.
    let big = cia(OWN, 200_000);
    let ranged_unsigned = ranged(&debug, SELF_PATH, &big, 0, 50_000);
    assert_eq!(ranged_unsigned.status, 403, "{}", ranged_unsigned.text());
    assert!(ranged_unsigned.text().contains("\"code\":\"unsigned_release\""), "{}", ranged_unsigned.text());
    // Spooled ranged upload without final signature fails in queue.
    let signed_big = release(&stand_in(), &big);
    assert_eq!(ranged(&debug, "/:api/install/hold.cia", &cia(OTHER, 200_000), 0, 50_000).status, 202);
    assert_eq!(ranged_with(&debug, &big, 0, 50_000, &borrowed(&signed_big)).status, 202);
    assert!(ranged(&debug, SELF_PATH, &big, 50_000, big.len()).text().contains("\"queued\":true"));
    assert_eq!(debug.call("DELETE", "/:api/install/hold.cia", &[], b"").status, 204);
    wait_until(|| !debug.state.is_installing());
    assert_eq!(self_ended(&debug), Some(Failure::UnsignedRelease));
    // Card install over HTTP refuses unsigned and wrong signatures.
    assert_eq!(debug.call("PUT", "/self.cia", &[], &package).status, 201);
    let from_card = "/:api/install?path=/self.cia";
    let card_unsigned = debug.call("POST", from_card, &[], b"");
    assert_eq!(card_unsigned.status, 403, "{}", card_unsigned.text());
    assert!(card_unsigned.text().contains("\"code\":\"unsigned_release\""), "{}", card_unsigned.text());
    let foreign = KeyPair::from_seed(Seed::new([9; Seed::BYTES]));
    let bad_put = debug.call("PUT", SELF_PATH, &borrowed(&release(&foreign, &package)), &package);
    assert_eq!(bad_put.status, 403, "{}", bad_put.text());
    assert!(bad_put.text().contains("\"code\":\"release_signature_wrong\""), "{}", bad_put.text());
    let signed = release(&stand_in(), &package);
    let half_put = debug.call("PUT", SELF_PATH, &borrowed(&signed[..1]), &package);
    assert_eq!(half_put.status, 403, "{}", half_put.text());
    assert!(half_put.text().contains("\"code\":\"release_signature_wrong\""), "{}", half_put.text());
    let bad_card = debug.call("POST", from_card, &borrowed(&release(&foreign, &package)), b"");
    assert_eq!(bad_card.status, 403, "{}", bad_card.text());
    assert!(bad_card.text().contains("\"code\":\"release_signature_wrong\""), "{}", bad_card.text());
    // A properly signed release still installs with debug on.
    let updated = debug.call("PUT", SELF_PATH, &borrowed(&signed), &package);
    assert_eq!(updated.status, 201, "{}", updated.text());
    assert!(updated.text().contains("\"restarting\":true"), "{}", updated.text());
    assert_eq!(*debug.system.installed.lock().unwrap(), package);
}

#[test]
fn a_release_is_checked_across_ranges_and_in_the_queue() {
    let fixture = replacing(&quiet(), Key(*stand_in().pk));
    let package = cia(OWN, 200_000);
    let n = package.len();
    let signed = release(&stand_in(), &package);
    let mut swapped = package.clone();
    swapped[n - 1] ^= 1;
    // Straight in: the first range vouches, the end is checked.
    assert_eq!(ranged_with(&fixture, &swapped, 0, 50_000, &borrowed(&signed)).status, 202);
    let last = ranged(&fixture, SELF_PATH, &swapped, 50_000, n);
    assert!(last.status == 409 && last.text().contains("not the signed release"), "{}", last.text());
    // Spooled behind another: the queue vouches again and checks.
    let hold = |fixture: &Fixture| {
        assert_eq!(ranged(fixture, "/:api/install/hold.cia", &cia(OTHER, 200_000), 0, 50_000).status, 202);
    };
    let free = |fixture: &Fixture| {
        assert_eq!(fixture.call("DELETE", "/:api/install/hold.cia", &[], b"").status, 204);
    };
    hold(&fixture);
    assert_eq!(ranged_with(&fixture, &package, 0, 50_000, &borrowed(&signed)).status, 202);
    assert!(ranged(&fixture, SELF_PATH, &package, 50_000, n).text().contains("\"queued\":true"));
    free(&fixture);
    wait_until(|| !fixture.state.is_installing());
    assert_eq!(self_ended(&fixture), Some(Failure::UnsignedRelease));
    let line = Fault::from(Failure::UnsignedRelease).record(Language::DEFAULT);
    let logged = fixture.state.with_log_since(0, |mut fresh| {
        fresh.lines.any(|logged_line| logged_line.text(Language::DEFAULT.locale()).ends_with(&line))
    });
    assert!(logged, "{line}");
    let recent = fixture.call("GET", "/:api/recent", &[], b"").text().to_string();
    let code =
        format!("\"ok\":false,\"message\":\"{} package not signed\",\"code\":\"unsigned_release\",", server::NAME);
    assert!(recent.contains(&code), "{recent}");
    hold(&fixture);
    assert_eq!(ranged_with(&fixture, &swapped, 0, 50_000, &borrowed(&signed)).status, 202);
    assert!(ranged_with(&fixture, &swapped, 50_000, n, &borrowed(&signed)).text().contains("\"queued\":true"));
    free(&fixture);
    wait_until(|| !fixture.state.is_installing());
    assert_eq!(self_ended(&fixture), Some(Failure::ReleaseMismatch));
    hold(&fixture);
    assert_eq!(ranged_with(&fixture, &package, 0, 50_000, &borrowed(&signed)).status, 202);
    assert!(ranged_with(&fixture, &package, 50_000, n, &borrowed(&signed)).text().contains("\"queued\":true"));
    free(&fixture);
    wait_until(|| !fixture.state.is_installing());
    assert_eq!(self_ended(&fixture), None);
    assert!(fixture.system.titles(false).unwrap().iter().any(|title| title.id == OWN));
}

#[test]
fn a_package_on_the_card_needs_a_signed_release_too() {
    let fixture = replacing(&quiet(), Key(*stand_in().pk));
    let package = cia(OWN, 64);
    assert_eq!(fixture.call("PUT", "/self.cia", &[], &package).status, 201);
    let from_card = "/:api/install?path=/self.cia";
    let unsigned = fixture.call("POST", from_card, &[], b"");
    assert!(unsigned.status == 403 && unsigned.text().contains("not signed"), "{}", unsigned.text());
    // The list keeps the last install of each name.
    let ended =
        |is_ok: bool| fixture.state.finished_installs().iter().any(|i| i.name == "self.cia" && i.is_ok() == is_ok);
    // A line signed for another package fails at its end.
    let other = release(&stand_in(), &cia(OWN, 65));
    assert_eq!(fixture.call("POST", from_card, &borrowed(&other), b"").status, 202);
    wait_until(|| ended(false));
    assert_eq!(self_ended(&fixture), Some(Failure::ReleaseMismatch));
    assert!(!fixture.system.titles(false).unwrap().iter().any(|title| title.id == OWN));
    let signed = release(&stand_in(), &package);
    assert_eq!(fixture.call("POST", from_card, &borrowed(&signed), b"").status, 202);
    wait_until(|| ended(true));
    assert_eq!(self_ended(&fixture), None);
    assert!(*fixture.system.installed.lock().unwrap() == package);
}

#[test]
fn swapping_a_queued_card_package_to_own_is_refused() {
    for is_debug in [false, true] {
        let fixture = replacing(&Settings { is_debug, ..quiet() }, Key(*stand_in().pk));
        // Hold the install slot while queueing a benign card package.
        assert_eq!(ranged(&fixture, "/:api/install/hold.cia", &cia(OTHER, 200_000), 0, 50_000).status, 202);
        assert_eq!(fixture.call("PUT", "/self.cia", &[], &cia(OTHER, 64)).status, 201);
        assert_eq!(fixture.call("POST", "/:api/install?path=/self.cia", &[], b"").status, 202);
        // Replace the queued file with an unsigned own package.
        let swapped = fixture.call("PUT", "/self.cia", &[], &cia(OWN, 64));
        assert!(matches!(swapped.status, 201 | 204), "{}", swapped.text());
        assert_eq!(fixture.call("DELETE", "/:api/install/hold.cia", &[], b"").status, 204);
        wait_until(|| !fixture.state.is_installing());
        assert_eq!(self_ended(&fixture), Some(Failure::UnsignedRelease), "is_debug={is_debug}");
        assert!(fixture.system.installed.lock().unwrap().is_empty(), "is_debug={is_debug}");
        assert!(!fixture.system.titles(false).unwrap().iter().any(|title| title.id == OWN));
    }
}
