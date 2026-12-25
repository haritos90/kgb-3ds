//! A kept part joins only its own link and place.

use super::resume::{BIG, FIRST_CUT, TAG, asked_from, downloads, kept, large_cia, link, quick, restarted, served};
use super::*;
use crate::host::Served;
use crate::install::link::fetch::MOST_IDLE_TRIES;
use crate::install::link::part::{self, SAFE_BLOCK_BYTES};
use crate::tests::waiting::wait_until;

/// First drop offset, cut back to a safe block.
const SAFE: u64 = FIRST_CUT as u64 / SAFE_BLOCK_BYTES * SAFE_BLOCK_BYTES;

/// Two files of one script, same size, same Last-Modified second.
fn dated() -> [String; 2] {
    let stamp = |at: u64| crate::time::http_date(at).to_string();
    [format!("Last-Modified: {}", stamp(1_764_583_200)), format!("Date: {}", stamp(1_764_586_800))]
}

/// Cuts that drop `cut` bytes in, then gain nothing.
fn dropping(cut: usize) -> Vec<usize> {
    [vec![cut], vec![0; MOST_IDLE_TRIES as usize]].concat()
}

fn installed(rig: &Rig) -> Vec<u8> {
    rig.system.installed.lock().unwrap().clone()
}

#[test]
fn two_queries_of_one_script_never_join() {
    let rig = quick("joins-query", None);
    let (first, second) = (format!("{SITE}/get.php?id=1"), format!("{SITE}/get.php?id=2"));
    let (old, new) = (large_cia(BIG, 0), large_cia(BIG, 0x77));
    let [modified, date] = dated();
    kept(&rig, &first, &old, &[&modified, &date]);
    rig.serve(&second, served(&new, &[&modified, &date], &[]));
    rig.send(&second);
    assert_eq!(asked_from(&rig), [None], "the second link asks from the start");
    assert_eq!(installed(&rig), new);
}

#[test]
fn another_query_of_one_script_leaves_the_first_part() {
    let rig = quick("joins-loss", None);
    let (first, second) = (format!("{SITE}/get.php?id=1"), format!("{SITE}/get.php?id=2"));
    kept(&rig, &first, &large_cia(BIG, 0), &[TAG]);
    let new = large_cia(BIG, 0x77);
    rig.serve(&second, served(&new, &["ETag: \"v2\""], &[]));
    rig.send(&second);
    assert_eq!(installed(&rig), new);
    let id = part::id_of(&first);
    assert_eq!(downloads(&rig), [format!("{id}.data"), format!("{id}.info")], "the first part stays");
}

#[test]
fn a_page_in_place_of_the_file_leaves_the_kept_part() {
    let rig = quick("joins-page", None);
    kept(&rig, &link("app.cia"), &large_cia(BIG, 0), &[TAG]);
    let before = downloads(&rig);
    let page = b"<!DOCTYPE html><title>Sign in to the Wi-Fi</title>".to_vec();
    rig.serve(&link("app.cia"), Site::File(Served { bytes: page, ..Served::default() }));
    rig.send(&link("app.cia"));
    assert_eq!(rig.failure("app.cia"), Some(Failure::UnsupportedPackage));
    assert_eq!(downloads(&rig), before);
    assert_eq!(rig.state.unfinished().len(), 1, "listed again");
}

#[test]
fn a_redirect_to_another_path_starts_again_with_nothing_joined() {
    let rig = quick("joins-moved", None);
    let (sent, one, two) = (link("app.cia"), format!("{SITE}/one/app.cia"), format!("{SITE}/two/app.cia"));
    let (old, new) = (large_cia(BIG, 0), large_cia(BIG, 0x77));
    rig.serve(&sent, Site::Moved(one.clone()));
    rig.serve(&one, served(&old, &[TAG], &dropping(FIRST_CUT)));
    rig.send(&sent);
    assert_eq!(downloads(&rig).len(), 2);
    asked_from(&rig);
    // The same validator, another place: it proves nothing.
    rig.serve(&sent, Site::Moved(two.clone()));
    rig.serve(&two, served(&new, &[TAG], &[]));
    rig.send(&sent);
    assert_eq!(asked_from(&rig), [Some(SAFE), Some(SAFE), None, None], "asked on, refused, then afresh");
    assert_eq!(installed(&rig), new);
    assert_eq!(downloads(&rig), Vec::<String>::new());
}

#[test]
fn a_redirect_to_the_same_path_with_another_query_goes_on() {
    let rig = quick("joins-signed", None);
    let sent = link("app.cia");
    let (first, again) = (format!("{SITE}/files/app.cia?sig=1"), format!("{SITE}/files/app.cia?sig=2"));
    let file = large_cia(BIG, 0);
    rig.serve(&sent, Site::Moved(first.clone()));
    rig.serve(&first, served(&file, &[TAG], &dropping(FIRST_CUT)));
    rig.send(&sent);
    asked_from(&rig);
    rig.serve(&sent, Site::Moved(again.clone()));
    rig.serve(&again, served(&file, &[TAG], &[]));
    rig.send(&sent);
    assert_eq!(asked_from(&rig), [Some(SAFE), Some(SAFE)]);
    assert_eq!(installed(&rig), file);
}

#[test]
fn a_link_without_a_query_resumes_by_itself_after_a_restart() {
    let rig = quick("joins-plain", None);
    kept(&rig, &link("app.cia"), &large_cia(BIG, 0), &[TAG]);
    rig.installer.stop();
    let (installer, state, _fs) = restarted(&rig);
    assert_eq!(state.unfinished()[0].full, Some(link("app.cia")), "no Resend link");
    installer.stop();
}

#[test]
fn a_part_past_the_end_of_the_file_starts_again() {
    let rig = quick("joins-past", None);
    kept(&rig, &link("app.cia"), &large_cia(BIG, 0), &[TAG]);
    let small = large_cia(1000, 0x33);
    let site = Served {
        bytes: small.clone(),
        head: vec![TAG.into()],
        ranges: true,
        ignores_if_range: true,
        ..Served::default()
    };
    rig.serve(&link("app.cia"), Site::File(site));
    rig.send(&link("app.cia"));
    assert_eq!(installed(&rig), small);
}

#[test]
fn a_fresh_download_without_a_validator_leaves_no_stale_record() {
    let rig = quick("joins-stale", None);
    kept(&rig, &link("app.cia"), &large_cia(BIG, 0), &[TAG]);
    let id = part::id_of(&link("app.cia"));
    std::fs::remove_file(rig.root.join(part::data_path(&id).trim_start_matches('/'))).unwrap();
    rig.serve(&link("app.cia"), served(&large_cia(BIG, 0), &["ETag: W/\"weak\""], &[FIRST_CUT]));
    rig.send(&link("app.cia"));
    assert_eq!(downloads(&rig), Vec::<String>::new());
}

#[test]
fn an_unjoined_retry_followed_by_a_page_keeps_the_part() {
    let rig = quick("unjoined-page", None);
    let url = link("app.cia");
    kept(&rig, &url, &large_cia(BIG, 0), &[TAG]);
    let before = downloads(&rig);
    let page = b"<!DOCTYPE html><title>Sign in</title>".to_vec();
    let site =
        Served { bytes: page, head: vec![TAG.into()], ranges: true, ignores_if_range: true, ..Served::default() };
    rig.serve(&url, Site::File(site));
    rig.send(&url);
    assert_eq!(asked_from(&rig), [Some(SAFE), None]);
    assert_eq!(rig.failure("app.cia"), Some(Failure::UnsupportedPackage));
    assert_eq!(downloads(&rig), before);
    assert_eq!(rig.state.unfinished().len(), 1);
}

#[test]
fn an_unjoined_retry_on_the_last_idle_try_keeps_the_part() {
    let rig = quick("unjoined-last", None);
    let url = link("app.cia");
    kept(&rig, &url, &large_cia(BIG, 0), &[TAG]);
    let before = downloads(&rig);
    let site = Served {
        bytes: b"short".to_vec(),
        head: vec![TAG.into()],
        ranges: true,
        ignores_if_range: true,
        busy: (MOST_IDLE_TRIES - 1) as usize,
        ..Served::default()
    };
    rig.serve(&url, Site::File(site));
    rig.send(&url);
    assert_eq!(asked_from(&rig), vec![Some(SAFE); MOST_IDLE_TRIES as usize]);
    assert_eq!(downloads(&rig), before);
    assert_eq!(rig.state.unfinished().len(), 1);
}

#[test]
fn cancel_all_during_the_pause_after_an_unjoined_retry_keeps_the_part() {
    let rig = quick("unjoined-cancel", None);
    let url = link("app.cia");
    kept(&rig, &url, &large_cia(BIG, 0), &[TAG]);
    let before = downloads(&rig);
    rig.installer.set_reconnect_pause(Duration::from_secs(30));
    let site = Served {
        bytes: b"short".to_vec(),
        head: vec![TAG.into()],
        ranges: true,
        ignores_if_range: true,
        ..Served::default()
    };
    rig.serve(&url, Site::File(site));
    rig.installer.resume_download(&part::id_of(&url)).unwrap();
    let is_paused = |row: &Arc<Transfer>| row.job().kind == Kind::Install && row.is_reconnecting();
    wait_until(|| rig.state.transfers().iter().any(is_paused), "never entered reconnect pause");
    assert_eq!(rig.state.cancel_all(), 1);
    rig.settle();
    assert_eq!(rig.failure("app.cia"), Some(Failure::Cancelled));
    assert_eq!(asked_from(&rig), [Some(SAFE)]);
    assert_eq!(downloads(&rig), before);
    assert_eq!(rig.state.unfinished().len(), 1);
}

#[test]
fn a_plain_link_resumes_after_last_links_change_and_restart() {
    let rig = quick("joins-whole-flag", None);
    let url = link("app.cia");
    let file = large_cia(BIG, 0);
    kept(&rig, &url, &file, &[TAG]);
    rig.body(&link("other.cia"), b"nope", None);
    rig.send(&link("other.cia"));
    asked_from(&rig);
    rig.installer.stop();
    let (installer, state, _fs) = restarted(&rig);
    assert_eq!(state.unfinished()[0].full, Some(url.clone()));
    rig.serve(&url, served(&file, &[TAG], &[]));
    installer.resume_download(&part::id_of(&url)).unwrap();
    resume::settle(&state);
    assert_eq!(installed(&rig), file);
    assert_eq!(asked_from(&rig), [Some(SAFE)]);
    installer.stop();
}

#[test]
fn a_link_shown_only_in_part_still_resumes_by_itself() {
    let rig = quick("joins-hidden", None);
    let (url, file) = ("http://files.example.com:8080/dl/app@1.2.cia", large_cia(BIG, 0));
    kept(&rig, url, &file, &[TAG]);
    rig.body(&link("other.cia"), b"nope", None);
    rig.send(&link("other.cia"));
    asked_from(&rig);
    rig.installer.stop();
    let (installer, state, _fs) = restarted(&rig);
    let listed = state.unfinished();
    assert_eq!((listed[0].name.as_str(), listed[0].full.as_deref()), ("files.example.com", Some(url)));
    rig.serve(url, served(&file, &[TAG], &[]));
    installer.resume_download(&listed[0].id).unwrap();
    resume::settle(&state);
    assert_eq!(installed(&rig), file);
    assert_eq!(asked_from(&rig), [Some(SAFE)], "the bytes held stay in use");
    assert_eq!(rig.system.sites.asked().last().map(String::as_str), Some(url), "the site is asked as sent");
    assert!(log_lines(&state).iter().any(|line| line == "QUEUE http://***@1.2.cia"), "{:?}", log_lines(&state));
    installer.stop();
}

#[test]
fn replacing_an_intact_strong_part_with_a_weak_tag_leaves_no_record() {
    let rig = quick("joins-intact-weak", None);
    let url = link("app.cia");
    kept(&rig, &url, &large_cia(BIG, 0), &[TAG]);
    rig.serve(&url, served(&large_cia(BIG, 0x22), &["ETag: W/\"weak\""], &[FIRST_CUT]));
    rig.send(&url);
    assert_eq!(rig.failure("app.cia"), Some(Failure::ConnectionClosed));
    assert_eq!(downloads(&rig), Vec::<String>::new());
    assert_eq!(rig.state.unfinished(), []);
}

#[test]
fn a_small_replacement_streaming_directly_removes_the_old_part() {
    let rig = quick("joins-small-stream", None);
    let url = link("app.cia");
    kept(&rig, &url, &large_cia(BIG, 0), &[TAG]);
    let small = large_cia(1000, 0x33);
    rig.serve(&url, served(&small, &["ETag: \"v2\""], &[]));
    rig.send(&url);
    assert_eq!(rig.failure("app.cia"), None);
    assert_eq!(installed(&rig), small);
    assert_eq!(downloads(&rig), Vec::<String>::new());
    assert_eq!(rig.state.unfinished(), []);
}

#[test]
fn unsynced_bytes_are_flushed_before_a_captive_portal_answer() {
    let rig = quick("joins-sync-portal", None);
    let url = link("app.cia");
    let file = large_cia(BIG, 0);
    let first = served(&file, &[TAG], &[FIRST_CUT]);
    let portal = Site::Body { bytes: b"<!DOCTYPE html>".to_vec(), length: Some(15) };
    rig.serve(&url, Site::Steps(vec![first, portal]));
    rig.send(&url);
    assert_eq!(rig.failure("app.cia"), Some(Failure::UnsupportedPackage));
    assert_eq!(asked_from(&rig), [None, Some(FIRST_CUT as u64)]);
    assert_eq!(downloads(&rig).len(), 2);
    assert_eq!(rig.state.unfinished().len(), 1);
    assert_eq!(rig.state.unfinished()[0].held, SAFE);
}

#[test]
fn a_drop_below_one_safe_block_is_removed_on_relist() {
    let rig = quick("joins-zero-usable", None);
    let url = link("app.cia");
    rig.serve(&url, served(&large_cia(BIG, 0), &[TAG], &dropping(10_000)));
    rig.send(&url);
    assert_eq!(rig.failure("app.cia"), Some(Failure::ConnectionClosed));
    assert_eq!(downloads(&rig), Vec::<String>::new());
    assert_eq!(rig.state.unfinished(), []);
}
