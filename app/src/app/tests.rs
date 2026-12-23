use std::sync::Arc;

use server::card::dirs;
use server::config::{AppPassword, Pin, Settings};
use server::host::HostSystem;
use server::net::Server;
use server::state::{Job, Kind, Reach, Subject};
use server::storage::SETTINGS_FILE;
use ui::lang::Language;

use crate::note::Note;
use crate::period::{HOME_PEEK, TYPING};
use crate::platform::Behind;
use crate::tests::{Bench, ReadOnly, answered, card};
use crate::whole::FsExt;

const LETTERS: &str = "kmtprvxehwqabzcn";

/// Every log line, oldest first.
fn lines(bench: &Bench) -> Vec<String> {
    let locale = Language::DEFAULT.locale();
    bench.app.state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(locale)).collect())
}

/// Starts `bench`'s server on a free port.
fn serve(bench: &mut Bench) {
    let (app, system) = (&mut bench.app, Arc::new(HostSystem::default()));
    let installer = app.installer().unwrap();
    app.server = Some(Server::start(system, app.storages.clone(), app.state.clone(), installer, 0).unwrap());
    (app.should_serve, app.note) = (true, Note::Serving);
}

#[test]
fn a_long_stay_behind_the_home_menu_starts_the_server_anew() {
    let mut bench = Bench::new("home-stay", Some(&answered()));
    serve(&mut bench);
    bench.app.returned(HOME_PEEK, Behind::Home);
    bench.app.tick(true);
    assert!(bench.app.server.is_some() && bench.app.note == Note::Serving, "a look at HOME changes nothing");
    bench.app.returned(HOME_PEEK * 2, Behind::Home);
    bench.app.tick(true);
    assert!(bench.app.server.is_none() && bench.app.next_start.is_some(), "the old sockets may be deaf");
    assert_eq!(bench.app.note, Note::Restarting);
}

#[test]
fn a_stay_behind_the_keyboard_long_enough_for_a_sleep_starts_the_server_anew() {
    let mut bench = Bench::new("typing-stay", Some(&answered()));
    serve(&mut bench);
    bench.app.returned(HOME_PEEK * 2, Behind::Keyboard);
    bench.app.tick(true);
    assert!(bench.app.server.is_some(), "typing takes longer than a look at HOME");
    bench.app.returned(TYPING * 2, Behind::Keyboard);
    bench.app.tick(true);
    assert!(bench.app.server.is_none() && bench.app.next_start.is_some(), "it slept behind the keyboard");
}

#[test]
fn a_restart_after_the_home_menu_waits_for_transfers_and_comes_once() {
    use std::sync::atomic::Ordering;

    let mut bench = Bench::new("home-stay-busy", Some(&answered()));
    serve(&mut bench);
    let upload = bench.app.state.begin(Job::new(Kind::Upload, Subject::Name("a.cia".into())), 1, Reach::Anywhere);
    bench.app.returned(HOME_PEEK * 2, Behind::Home);
    bench.app.returned(HOME_PEEK, Behind::Home);
    bench.app.tick(true);
    assert!(bench.app.server.is_some(), "the upload goes on");
    drop(upload);
    bench.app.tick(true);
    assert!(bench.app.server.is_none());
    // Any start since then ends the doubt.
    bench.fake.is_full.store(true, Ordering::Relaxed);
    bench.app.next_start = None;
    bench.app.tick(true);
    serve(&mut bench);
    bench.app.tick(true);
    assert!(bench.app.server.is_some());
}

#[test]
fn each_start_tells_how_to_sign_in_and_never_the_secrets() {
    let apps = Settings { has_app_password: true, app_password: AppPassword::parse(LETTERS), ..answered() };
    for (settings, hints) in [(apps, 2), (answered(), 1), (Settings { is_pin_enabled: false, ..apps }, 0)] {
        let mut bench = Bench::new("start-hints", Some(&settings));
        bench.app.log_what_is_on();
        bench.app.log_what_is_on();
        let lines = lines(&bench);
        let told = |text: &str| lines.iter().filter(|line| line.contains(text)).count();
        let (pin, apps) = (told("Info: PIN enabled"), told("Info: app password enabled for other apps"));
        assert_eq!(pin + apps, hints * 2, "{lines:?}");
        assert_eq!(apps, if hints == 2 { 2 } else { 0 }, "{lines:?}");
        assert!(lines.iter().all(|line| !line.contains(LETTERS) && !line.contains("kmtp-")), "{lines:?}");
    }
}

#[test]
fn a_pin_set_by_hand_is_dropped_and_told_once_while_pin_is_on() {
    let told = "Info: other apps now need an app password from Settings";
    for (pin, is_told) in [("on", true), ("off", false)] {
        let sd = card("set-pin");
        sd.mkdirs(dirs::APP).unwrap();
        let file = format!("pin={pin}\npin_code=112233\n");
        sd.write_all(SETTINGS_FILE, file.as_bytes()).unwrap();
        let first = Bench::on(sd.clone());
        assert_eq!(lines(&first).iter().filter(|line| line.contains(told)).count(), usize::from(is_told), "{pin}");
        assert_eq!(first.app.state.settings().is_pin_enabled, pin == "on");
        let saved = String::from_utf8(sd.read_all(SETTINGS_FILE).unwrap()).unwrap();
        assert_eq!(saved.contains("pin_code"), !is_told, "{pin}: {saved}");
        let again = Bench::on(sd.clone());
        assert!(lines(&again).iter().all(|line| !line.contains(told)), "{pin}: told again");
        // Still answered as expired in every later start.
        let retired = again.app.state.settings().retired_pin;
        assert_eq!(retired, Pin::parse("112233").filter(|_| is_told), "{pin}: {saved}");
    }
}

#[test]
fn a_pin_set_by_hand_is_told_only_once_the_file_no_longer_holds_it() {
    let sd = card("set-pin-unsaved");
    sd.mkdirs(dirs::APP).unwrap();
    sd.write_all(SETTINGS_FILE, b"pin=on\npin_code=112233\n").unwrap();
    for _ in 0..2 {
        let lines = lines(&Bench::on(ReadOnly::card("set-pin-unsaved")));
        assert!(lines.iter().any(|line| line.starts_with("SAVE settings")), "{lines:?}");
        assert!(lines.iter().all(|line| !line.contains("other apps now need")), "{lines:?}");
    }
}

fn wait_until(mut done: impl FnMut() -> bool, what: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn tick_saves_network_settings_off_thread_and_coalesces_concurrent_edits() {
    use std::sync::atomic::Ordering;

    use server::config::WebTheme;
    use server::time::Formats;

    use crate::tests::{Fake, SlowFs};

    let raw = card("tick-async-save");
    raw.mkdirs(dirs::APP).unwrap();
    answered().save(raw.as_ref(), Formats::default()).unwrap();
    let slow = SlowFs::new(raw);
    let mut bench = Bench::on_fake(slow.clone(), Fake::new());
    bench.app.should_serve = false;
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    slow.write_gate.close();
    let before = slow.write_gate.calls();

    // First network edit starts an async save without blocking tick.
    let (first, second, third) = (WebTheme::ALL[1], WebTheme::ALL[2], WebTheme::Browser);
    bench.app.state.change_settings(|settings| settings.web_theme = first);
    bench.app.tick(false);
    wait_until(|| slow.write_gate.calls() == before + 1, "first settings save never started");

    // Concurrent edits while busy coalesce without spawning another worker.
    bench.app.state.change_settings(|settings| settings.web_theme = second);
    bench.app.tick(false);
    bench.app.state.change_settings(|settings| settings.web_theme = third);
    bench.app.tick(false);
    assert_eq!(slow.write_gate.calls(), before + 1);
    assert!(bench.app.saver.has_unsaved());

    // Once saved, one follow-up write stores the latest state.
    slow.write_gate.release();
    wait_until(|| bench.app.has_server_news(), "first save never finished");
    bench.app.tick(false);
    wait_until(|| !bench.app.is_settling(), "follow-up save never finished");
    assert_eq!(slow.write_gate.calls(), before + 2);
    let loaded = Settings::load(slow.as_ref(), Formats::default()).settings;
    assert_eq!(loaded.web_theme, third);
}

#[test]
fn shut_down_flushes_pending_network_settings_synchronously() {
    use std::sync::atomic::Ordering;

    use server::config::WebTheme;
    use server::time::Formats;

    use crate::tests::{Fake, SlowFs};

    let raw = card("shutdown-flush-save");
    raw.mkdirs(dirs::APP).unwrap();
    answered().save(raw.as_ref(), Formats::default()).unwrap();
    let slow = SlowFs::new(raw);
    let mut bench = Bench::on_fake(slow.clone(), Fake::new());
    bench.app.should_serve = false;
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);

    let chosen = WebTheme::ALL[1];
    bench.app.state.change_settings(|settings| settings.web_theme = chosen);
    bench.app.shut_down();
    let loaded = Settings::load(slow.as_ref(), Formats::default()).settings;
    assert_eq!(loaded.web_theme, chosen);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn shut_down_waits_for_active_save_and_flushes_newer_network_edit() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use server::config::WebTheme;
    use server::time::Formats;

    use crate::tests::{Fake, SlowFs};

    let raw = card("shutdown-race-save");
    raw.mkdirs(dirs::APP).unwrap();
    answered().save(raw.as_ref(), Formats::default()).unwrap();
    let slow = SlowFs::new(raw);
    let mut bench = Bench::on_fake(slow.clone(), Fake::new());
    bench.app.should_serve = false;
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    slow.write_gate.close();
    let before = slow.write_gate.calls();

    // Start an async save and hold it on write_gate.
    let (first, newer) = (WebTheme::ALL[1], WebTheme::ALL[2]);
    bench.app.state.change_settings(|settings| settings.web_theme = first);
    bench.app.tick(false);
    wait_until(|| slow.write_gate.calls() == before + 1, "active settings save never started");

    // Queue a newer edit while the first write blocks.
    bench.app.state.change_settings(|settings| settings.web_theme = newer);
    let released = Arc::new(AtomicBool::new(false));
    let (gate_slow, gate_flag) = (slow.clone(), released.clone());
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(60));
        gate_flag.store(true, Ordering::Release);
        gate_slow.write_gate.release();
    });

    bench.app.shut_down();
    assert!(released.load(Ordering::Acquire), "shut_down did not wait for active save");
    releaser.join().unwrap();
    wait_until(|| !bench.app.is_settling(), "active save worker never settled");
    assert_eq!(slow.write_gate.calls(), before + 2);
    let loaded = Settings::load(slow.as_ref(), Formats::default()).settings;
    assert_eq!(loaded.web_theme, newer);

    // Late network edit arriving during close is flushed too.
    let late = WebTheme::Browser;
    bench.app.state.change_settings(|settings| settings.web_theme = late);
    bench.app.flush_settings();
    let loaded = Settings::load(slow.as_ref(), Formats::default()).settings;
    assert_eq!(loaded.web_theme, late);
}

#[test]
fn tick_reaps_abandoned_upload_parts_off_thread_without_blocking() {
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::atomic::Ordering;

    use server::platform::Fs;
    use server::state::UploadTag;
    use server::time::Formats;

    use crate::tests::{Fake, SlowFs};

    let raw = card("tick-async-reap");
    raw.mkdirs(dirs::APP).unwrap();
    answered().save(raw.as_ref(), Formats::default()).unwrap();
    let part = "/upload.bin.part";
    raw.write_all(part, b"partial").unwrap();
    let slow = SlowFs::new(raw);
    let mut bench = Bench::on_fake(slow.clone(), Fake::new());
    bench.app.should_serve = false;
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);

    // Hold a part file, then cancel to queue it.
    let peer = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let claim = bench.app.state.claim("/upload.bin", None, false).unwrap();
    claim.hold_part(100, peer, UploadTag::Chosen("tok".into()), Some(part.into()));
    drop(claim);
    bench.app.state.cancel_all();

    slow.remove_gate.close();
    let before = slow.remove_gate.calls();
    bench.app.tick(false);
    wait_until(|| slow.remove_gate.calls() == before + 1, "background reap never started");
    // A second tick while blocked does not spawn another reaper.
    bench.app.tick(false);
    assert_eq!(slow.remove_gate.calls(), before + 1);
    assert!(slow.stat(part).is_ok());

    slow.remove_gate.release();
    wait_until(|| !bench.app.is_settling(), "background reap never finished");
    assert!(slow.stat(part).is_err());
}

/// An app on a card whose removals can wait.
fn slow_bench(name: &str) -> (Bench, Arc<crate::tests::SlowFs>) {
    use server::time::Formats;

    use crate::tests::{Fake, SlowFs};

    let raw = card(name);
    raw.mkdirs(dirs::APP).unwrap();
    answered().save(raw.as_ref(), Formats::default()).unwrap();
    let slow = SlowFs::new(raw);
    let mut bench = Bench::on_fake(slow.clone(), Fake::new());
    bench.app.should_serve = false;
    (bench, slow)
}

#[test]
fn closing_removes_a_paused_part() {
    use server::platform::Fs;
    use server::state::UploadTag;

    let (mut bench, slow) = slow_bench("close-paused-part");
    let peer = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
    let part = "/.paused.bin.part";
    slow.write_all(part, b"partial").unwrap();
    let claim = bench.app.state.claim("/paused.bin", None, false).unwrap();
    claim.hold_part(100, peer, UploadTag::Chosen("tok".into()), Some(part.into()));
    drop(claim);
    bench.app.shut_down();
    wait_until(|| !bench.app.is_settling(), "closing never settled");
    assert!(slow.stat(part).is_err());
}

#[test]
fn closing_removes_the_part_of_an_upload_that_ends_while_it_settles() {
    use server::platform::Fs;
    use server::state::UploadTag;

    let (mut bench, slow) = slow_bench("close-late-part");
    let peer = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
    let part = "/.late.bin.part";
    slow.write_all(part, b"partial").unwrap();
    // The request still ends as closing starts.
    let claim = bench.app.state.claim("/late.bin", None, false).unwrap();
    bench.app.shut_down();
    claim.hold_part(100, peer, UploadTag::Chosen("tok".into()), Some(part.into()));
    drop(claim);
    wait_until(|| !bench.app.is_settling(), "closing never settled");
    assert!(slow.stat(part).is_err(), "the part file outlives the app");
}

#[test]
fn update_settings_and_apply_save_off_thread_and_coalesce() {
    use std::sync::atomic::Ordering;

    use server::config::WebTheme;
    use server::time::Formats;

    use crate::tests::{Fake, SlowFs};

    let raw = card("update-async-save");
    raw.mkdirs(dirs::APP).unwrap();
    answered().save(raw.as_ref(), Formats::default()).unwrap();
    let slow = SlowFs::new(raw);
    let mut bench = Bench::on_fake(slow.clone(), Fake::new());
    bench.app.should_serve = false;
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    slow.write_gate.close();
    let before = slow.write_gate.calls();

    // First local edit returns immediately while Worker::Keep blocks on SD.
    let (first, second) = (WebTheme::ALL[1], WebTheme::Browser);
    bench.app.update_settings(|settings| settings.web_theme = first);
    wait_until(|| slow.write_gate.calls() == before + 1, "local settings save never started");

    // Second edit via apply coalesces without spawning a second worker.
    let edited = Settings { web_theme: second, ..bench.app.state.settings() };
    bench.app.apply(&edited);
    assert_eq!(slow.write_gate.calls(), before + 1);
    assert!(bench.app.saver.has_unsaved());

    slow.write_gate.release();
    wait_until(|| bench.app.has_server_news(), "first local save never finished");
    bench.app.tick(false);
    wait_until(|| !bench.app.is_settling(), "follow-up local save never finished");
    assert_eq!(slow.write_gate.calls(), before + 2);
    let loaded = Settings::load(slow.as_ref(), Formats::default()).settings;
    assert_eq!(loaded.web_theme, second);
}

#[test]
fn enabling_nand_opens_storages_off_thread_and_drops_stale_opens() {
    use std::sync::atomic::Ordering;

    use server::lock::LockExt;
    use server::storage::Storage;
    use server::time::Formats;

    use crate::tests::Fake;

    let raw = card("nand-async-open");
    raw.mkdirs(dirs::APP).unwrap();
    answered().save(raw.as_ref(), Formats::default()).unwrap();
    let nand = card("nand-async-open-ctr");
    let fake = Fake::new();
    *fake.nand_fs.locked() = Some(nand);
    let mut bench = Bench::on_fake(raw, fake);
    bench.app.should_serve = false;
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);

    let pause = bench.fake.lane_pause.clone();
    let held = pause.locked();
    let with_nand = Settings { is_debug: true, is_nand_on: true, ..bench.app.state.settings() };
    bench.app.apply(&with_nand);
    // Main thread returns immediately without swapping NAND yet.
    assert!(!bench.app.storages.has(Storage::CtrNand));

    // Release the worker and let tick swap the opened storages.
    drop(held);
    wait_until(|| bench.app.has_server_news(), "nand open never finished");
    bench.app.tick(false);
    assert!(bench.app.storages.has(Storage::CtrNand));

    // Toggle OFF, ON while paused, then OFF: stale open dropped.
    let without_nand = Settings { is_nand_on: false, ..bench.app.state.settings() };
    bench.app.apply(&without_nand);
    assert!(!bench.app.storages.has(Storage::CtrNand));
    let held = pause.locked();
    bench.app.apply(&with_nand);
    bench.app.apply(&without_nand);
    drop(held);
    wait_until(|| !bench.app.is_settling(), "stale nand open never settled");
    assert!(!bench.app.storages.has(Storage::CtrNand));
}

#[test]
fn nand_pin_is_logged_console_only_on_start_enable_and_renewal() {
    use server::message::{Level, Message};
    use ui::model::Top;

    let start = Settings { is_debug: true, is_nand_on: true, nand_pin: Pin::parse("246810"), ..answered() };
    let mut bench = Bench::new("nand-pin-start-log", Some(&start));
    bench.app.log_what_is_on();
    bench.app.log_what_is_on();
    let pins = |bench: &Bench| -> Vec<(String, bool, Level)> {
        let locale = Language::DEFAULT.locale();
        bench.app.state.with_log_since(0, |fresh| {
            fresh
                .lines
                .filter(|line| line.note.message == Message::NandPin)
                .map(|line| (line.text(locale), line.is_console_only, line.level()))
                .collect()
        })
    };
    assert_eq!(pins(&bench), vec![("Info: NAND PIN: 246 810".into(), true, Level::Key)]);

    // Home shows the NAND PIN and moves its stamp.
    let (top, _) = bench.screens();
    let Top::Home(home) = top.body else { panic!("not Home") };
    assert_eq!(home.nand_pin.as_deref(), Some("246810"));
    let first_stamp = bench.nav.pace(&bench.app, &bench.view);

    // Unrelated setting edit does not re-log the NAND PIN.
    let themed = Settings { has_tab_animation: false, ..bench.app.state.settings() };
    bench.app.apply(&themed);
    assert_eq!(pins(&bench).len(), 1);

    // Rotating the NAND PIN logs it and moves stamp.
    let rotated = Settings { nand_pin: Pin::parse("975310"), ..bench.app.state.settings() };
    bench.app.apply(&rotated);
    assert_eq!(
        pins(&bench),
        vec![
            ("Info: NAND PIN: 246 810".into(), true, Level::Key),
            ("Info: NAND PIN: 975 310".into(), true, Level::Key),
        ]
    );
    assert_ne!(bench.nav.pace(&bench.app, &bench.view), first_stamp);
    let (top, _) = bench.screens();
    let Top::Home(home) = top.body else { panic!("not Home") };
    assert_eq!(home.nand_pin.as_deref(), Some("975310"));

    // Disabling NAND hides it and logs no PIN.
    let off = Settings { is_nand_on: false, ..bench.app.state.settings() };
    bench.app.apply(&off);
    assert_eq!(pins(&bench).len(), 2);
    let (top, _) = bench.screens();
    let Top::Home(home) = top.body else { panic!("not Home") };
    assert_eq!(home.nand_pin, None);

    // Re-enabling NAND access logs the active NAND PIN again.
    let on = Settings { is_nand_on: true, ..bench.app.state.settings() };
    bench.app.apply(&on);
    assert_eq!(pins(&bench).len(), 3);
    assert_eq!(pins(&bench)[2], ("Info: NAND PIN: 975 310".into(), true, Level::Key));
}
