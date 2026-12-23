use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::config::{AppUpdates, Settings};
use server::homebrew::latest::PACKAGE_URL;
use server::homebrew::update::{PACKAGE_FILE, UPDATE_DIR, declined};
use server::platform::Power;
use server::signature::{Key as SigningKey, signature_path};
use server::state::JobEnd;
use ui::model::{Bottom, Key, Prompt, Tab, Top, Touch};

use crate::app::App;
use crate::buttons::Buttons;
use crate::language;
use crate::nav::confirm::Ask;
use crate::nav::tests::{answer, confirm};
use crate::nav::{Keys, Nav};
use crate::remote::Source;
use crate::tests::{Bench, Fake, NEWER, OWN, SpyFs, answered, launched, package, restarted, site, stand_in, trusted};
use crate::view::View;
use crate::whole::FsExt;

const NEWEST: &str = "99.1.0";
const TITLE: &str = "Install update?";

/// A launch that downloaded the release, nothing answered.
fn downloaded(name: &str) -> Bench {
    let bench = launched(name, AppUpdates::Download, Fake::installed(OWN, site(NEWER, &package(), &stand_in())));
    bench.tick();
    bench
}

/// The update's question, if it is open.
fn question(bench: &mut Bench) -> Option<Prompt> {
    let (_, bottom) = bench.screens();
    bottom.prompt.as_deref().filter(|prompt| prompt.title == TITLE).cloned()
}

/// What the open question names.
fn named(bench: &mut Bench) -> Option<String> {
    question(bench).map(|prompt| prompt.name)
}

/// System's menu, Updates first.
fn system(bench: &mut Bench) {
    bench.tap(Touch::Tab(Tab::System));
    bench.screens();
}

/// The first row of the open menu, as shown.
fn first_row(bench: &mut Bench) -> (String, String) {
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("not the menu") };
    (menu.rows.rows[0].name.clone(), menu.rows.rows[0].value.clone())
}

/// The question open from Updates' Install update row.
fn from_row(bench: &mut Bench) -> Prompt {
    system(bench);
    bench.press(Key::A);
    bench.press(Key::A);
    question(bench).expect("the row asks")
}

#[test]
fn the_question_opens_once_after_the_download() {
    let mut bench =
        launched("ask-once", AppUpdates::Download, Fake::installed(OWN, site(NEWER, &package(), &stand_in())));
    assert!(question(&mut bench).is_none(), "nothing is downloaded yet");
    bench.tick();
    let prompt = question(&mut bench).expect("asked after the download");
    assert_eq!(prompt.name, format!("KGB {NEWER}"));
    assert_eq!(prompt.lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>(), ["KGB restarts to finish."]);
    let facts: Vec<_> = prompt.facts.iter().map(|fact| (fact.label.as_str(), fact.value.clone())).collect();
    let size = language::size(package().len() as u64);
    assert_eq!(facts, [("Size", size), ("Installed", server::VERSION.to_string())]);
    assert_eq!((prompt.cancel.key, prompt.cancel.label.as_str()), (Key::B, "Not now"));
    assert_eq!(prompt.confirm.as_ref().map(|own| (own.key, own.label.as_str())), Some((Key::Y, "Install")));
    assert!(prompt.alternative.is_none());
    assert_eq!(prompt.hint, "Not now keeps it in System.");
    assert!(question(&mut bench).is_some(), "it stays until answered");
    answer(&mut bench, Key::B);
    // Even unkept, an answer settles this launch.
    bench.app.sd.remove_file(declined::DECLINED_FILE).unwrap();
    for _ in 0..3 {
        bench.tick();
        assert!(question(&mut bench).is_none(), "answered, it is not asked again");
    }
}

#[test]
fn not_now_waits_for_the_guard_but_back_does_not() {
    let mut bench = downloaded("ask-guard");
    assert!(question(&mut bench).is_some());
    bench.press(Key::B);
    assert!(question(&mut bench).is_some() && !bench.app.homebrew.is_declined(NEWER), "a stray B declined it");
    answer(&mut bench, Key::B);
    assert!(question(&mut bench).is_none() && bench.app.homebrew.is_declined(NEWER));
    from_row(&mut bench);
    bench.press(Key::B);
    assert!(question(&mut bench).is_none(), "Back declines nothing");
}

#[test]
fn not_now_is_kept_across_a_restart() {
    let mut bench = downloaded("ask-declined");
    assert!(question(&mut bench).is_some());
    answer(&mut bench, Key::B);
    assert_eq!(declined::read(bench.app.sd.as_ref()).as_deref(), Some(NEWER));
    let mut next = restarted(&bench, site(NEWER, &package(), &stand_in()));
    next.tick();
    assert!(question(&mut next).is_none(), "not asked again for the same release");
    assert!(!next.asked().iter().any(|url| url == PACKAGE_URL), "and not downloaded again");
    system(&mut next);
    assert_eq!(first_row(&mut next), ("Updates".into(), format!("{NEWER} ready")));
    next.press(Key::A);
    assert_eq!(first_row(&mut next), ("Install update".into(), NEWER.into()));
}

#[test]
fn a_newer_release_is_asked_again() {
    let mut bench = downloaded("ask-newer");
    assert!(question(&mut bench).is_some());
    answer(&mut bench, Key::B);
    let mut next = restarted(&bench, site(NEWEST, &package(), &stand_in()));
    next.tick();
    assert_eq!(named(&mut next), Some(format!("KGB {NEWEST}")));
    // An answer left behind for an older release.
    declined::keep(next.app.sd.as_ref(), NEWER).unwrap();
    let mut last = restarted(&next, site(NEWEST, &package(), &stand_in()));
    last.tick();
    assert_eq!(named(&mut last), Some(format!("KGB {NEWEST}")));
}

#[test]
fn the_question_waits_behind_an_open_prompt() {
    let mut bench =
        launched("ask-waits", AppUpdates::Download, Fake::installed(OWN, site(NEWER, &package(), &stand_in())));
    bench.nav.open(Ask::Power(Power::Reboot));
    bench.tick();
    let (_, bottom) = bench.screens();
    assert_eq!(bottom.prompt.map(|prompt| prompt.title.clone()), Some("Reboot?".into()));
    answer(&mut bench, Key::B);
    assert!(question(&mut bench).is_some(), "it opens once the other closes");
}

#[test]
fn the_question_is_asked_at_the_next_start_when_the_file_was_there() {
    let bench = downloaded("ask-next-start");
    let mut next = restarted(&bench, site(NEWER, &package(), &stand_in()));
    assert_eq!(named(&mut next), Some(format!("KGB {NEWER}")), "asked as the app starts");
    next.tick();
    assert!(!next.asked().iter().any(|url| url == PACKAGE_URL), "the check finds it whole");
    assert_eq!(named(&mut next), Some(format!("KGB {NEWER}")));
}

#[test]
fn the_question_is_for_the_download_choice_only() {
    for updates in [AppUpdates::Off, AppUpdates::Install] {
        let first = downloaded(&format!("ask-choice-{updates:?}"));
        first.app.update_settings(|settings| settings.app_check = updates);
        let mut next = restarted(&first, site(NEWER, &package(), &stand_in()));
        next.tick();
        assert!(question(&mut next).is_none(), "{updates:?}");
    }
}

#[test]
fn the_row_asks_first() {
    let mut bench = downloaded("ask-row");
    assert!(question(&mut bench).is_some());
    answer(&mut bench, Key::B);
    let prompt = from_row(&mut bench);
    assert!(!bench.app.state.is_installing() && bench.app.state.finished_installs().is_empty(), "nothing installs yet");
    assert_eq!(prompt.name, format!("KGB {NEWER}"));
    assert_eq!((prompt.cancel.key, prompt.cancel.label.as_str()), (Key::B, "Back"));
    assert_eq!(prompt.alternative.as_ref().map(|own| (own.key, own.label.as_str())), Some((Key::X, "Delete")));
    assert_eq!(prompt.confirm.as_ref().map(|own| (own.key, own.label.as_str())), Some((Key::Y, "Install")));
    assert!(prompt.hint.is_empty());
    let labels: Vec<_> = prompt.facts.iter().map(|fact| fact.label.as_str()).collect();
    assert_eq!(labels, ["Size", "Installed", "Downloaded"]);
    let at = bench.app.sd.mtime(PACKAGE_FILE).unwrap();
    assert_eq!(prompt.facts[2].value, language::date(at, bench.app.state.settings().date));
    answer(&mut bench, Key::B);
    assert!(question(&mut bench).is_none() && !bench.app.state.is_installing(), "Back leaves it be");
    assert_eq!(first_row(&mut bench), ("Install update".into(), NEWER.into()));
    bench.press(Key::A);
    assert!(question(&mut bench).is_some());
    confirm(&mut bench);
    assert!(bench.installed());
    assert!(*bench.fake.host.installed.lock().unwrap() == package());
    assert!(bench.app.sd.stat(PACKAGE_FILE).is_err(), "removed once installed");
}

#[test]
fn delete_removes_the_release_and_what_was_said_about_it() {
    let mut bench = downloaded("ask-delete");
    assert!(question(&mut bench).is_some());
    answer(&mut bench, Key::B);
    assert!(declined::read(bench.app.sd.as_ref()).is_some());
    from_row(&mut bench);
    answer(&mut bench, Key::X);
    assert!(question(&mut bench).is_none());
    assert!(bench.app.sd.stat(PACKAGE_FILE).is_err(), "the file is gone");
    assert!(declined::read(bench.app.sd.as_ref()).is_none(), "Not now is forgotten");
    assert!(bench.app.sd.stat(UPDATE_DIR).is_err(), "and the folder");
    assert!(bench.app.homebrew.ready().is_none());
    assert_eq!(first_row(&mut bench).0, "Check for updates", "the row is gone");
    answer(&mut bench, Key::B);
    assert_eq!(first_row(&mut bench), ("Updates".into(), String::new()));
    // The next start's check downloads it again and asks.
    let mut next = restarted(&bench, site(NEWER, &package(), &stand_in()));
    next.tick();
    assert!(next.asked().iter().any(|url| url == PACKAGE_URL), "downloaded again");
    assert_eq!(named(&mut next), Some(format!("KGB {NEWER}")));
}

#[test]
fn a_file_that_fails_its_check_is_never_offered() {
    // The package is not the signed one.
    let mut served = site(NEWER, &package(), &stand_in());
    served.iter_mut().filter(|(url, _)| url == PACKAGE_URL).for_each(|(_, body)| body[100] ^= 1);
    let mut bench = launched("ask-bad-file", AppUpdates::Download, Fake::installed(OWN, served));
    bench.tick();
    assert!(matches!(bench.download_end(), Some(JobEnd::Failed(_))));
    assert!(question(&mut bench).is_none() && bench.app.homebrew.ready().is_none());
    assert!(bench.app.sd.stat(PACKAGE_FILE).is_err());
    // A kept release whose signature no longer holds.
    let mut kept = downloaded("ask-bad-signature");
    assert!(question(&mut kept).is_some());
    let line = format!("{UPDATE_DIR}/version.txt");
    kept.app.sd.write_all(&signature_path(&line), &[0; 64]).unwrap();
    let mut next = restarted(&kept, site(NEWER, &package(), &stand_in()));
    assert!(question(&mut next).is_none() && next.app.homebrew.ready().is_none());
    system(&mut next);
    assert_eq!(first_row(&mut next), ("Updates".into(), String::new()));
    next.press(Key::A);
    assert_eq!(first_row(&mut next).0, "Check for updates");
}

#[test]
fn an_open_question_ends_with_the_release_it_names() {
    let mut bench = downloaded("ask-gone");
    assert!(question(&mut bench).is_some());
    bench.app.delete_update();
    assert!(question(&mut bench).is_none());
}

#[test]
fn installing_from_the_question_refuses_as_the_row_did() {
    let other = |bytes: &mut Vec<u8>| bytes[0x21CC..0x21D4].copy_from_slice(&(OWN + 1).to_be_bytes());
    let mut bytes = package();
    other(&mut bytes);
    let make =
        |name: &str| launched(name, AppUpdates::Download, Fake::installed(OWN, site(NEWER, &bytes, &stand_in())));
    let (mut asked, row) = (make("ask-refused"), make("ask-refused-row"));
    asked.tick();
    row.tick();
    assert!(question(&mut asked).is_some());
    confirm(&mut asked);
    row.app.install_update();
    let refusal = row.logged();
    assert!(refusal.contains("INSTALL"), "{refusal}");
    assert_eq!(asked.logged(), refusal);
    assert!(asked.app.homebrew.ready().is_some(), "the release stays");
}

#[test]
fn the_question_waits_behind_update_release_notes() {
    let first = downloaded("ask-behind-notes");
    let mut next = restarted(&first, site(NEWER, &package(), &stand_in()));
    next.nav.updated("0.34.9", &next.app.state.settings());
    let (top, bottom) = next.screens();
    assert!(matches!(top.body, Top::Reader(_)) && bottom.prompt.is_none(), "notes show first");
    // Even if prepared while open, the question still waits.
    Nav::raise_release(&mut next.nav, &next.app);
    assert!(next.nav.ask.is_none());
    next.press(Key::A);
    assert!(next.nav.notes.is_none());
    assert_eq!(named(&mut next), Some(format!("KGB {NEWER}")), "asked once notes close");
}

#[test]
fn a_watching_page_cannot_install_or_delete_from_the_release_question() {
    let page_press = |key: Key| {
        let bit = Buttons::from(key);
        Keys::new(bit, bit, bit, (Buttons::empty(), 0), None).by(Source::Page)
    };
    let mut bench = downloaded("ask-page-kept");
    assert!(question(&mut bench).is_some());
    bench.nav.ask_since -= crate::period::CONFIRM_GUARD;
    bench.keys(&page_press(Key::Y));
    assert!(question(&mut bench).is_some(), "page cannot confirm");
    assert!(!bench.app.state.is_installing() && bench.app.state.finished_installs().is_empty());
    bench.keys(&page_press(Key::B));
    assert!(question(&mut bench).is_some() && !bench.app.homebrew.is_declined(NEWER), "page cannot decline");
    answer(&mut bench, Key::B);
    assert!(bench.app.homebrew.is_declined(NEWER), "the console may");
    from_row(&mut bench);
    bench.keys(&page_press(Key::B));
    assert!(question(&mut bench).is_none(), "here B only closes it");
    from_row(&mut bench);
    bench.keys(&page_press(Key::X));
    assert!(question(&mut bench).is_some(), "page cannot delete");
    assert!(bench.app.sd.stat(PACKAGE_FILE).is_ok());
}

fn wait_until(mut ready: impl FnMut() -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn raise_release_reads_no_sd_and_not_now_and_delete_run_off_thread() {
    let main = std::thread::current().id();
    let first = downloaded("ask-off-thread");
    let spy = SpyFs::new(first.app.sd.clone());
    let fake = Arc::new(Fake::installed(OWN, site(NEWER, &package(), &stand_in())));
    let app = App::trusting(fake.clone(), spy.clone(), trusted());
    app.update_settings(|settings| *settings = Settings { app_check: AppUpdates::Download, ..answered() });
    app.state.show_screens(true);
    let mut bench = Bench { view: View::new(app.plat.as_ref()), nav: Nav::starting(&app), app, fake };
    spy.clear();
    // Raising the release question reads cached state, never SD.
    assert!(question(&mut bench).is_some());
    assert!(spy.calls().is_empty(), "raise_release touched SD: {:?}", spy.calls());
    // Pressing B updates cache immediately and writes off-thread.
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    answer(&mut bench, Key::B);
    assert!(bench.app.homebrew.is_declined(NEWER));
    assert!(spy.calls().is_empty(), "Not now blocked on SD write");
    drop(held);
    wait_until(|| declined::read(first.app.sd.as_ref()).as_deref() == Some(NEWER), "declined never wrote");
    let keep_calls = spy.calls();
    assert!(!keep_calls.is_empty() && keep_calls.iter().all(|call| call.thread != main));
    spy.clear();
    // Pressing X deletes the release off-thread.
    from_row(&mut bench);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    answer(&mut bench, Key::X);
    assert!(bench.app.homebrew.ready().is_none());
    assert!(spy.calls().is_empty(), "Delete blocked on SD discard");
    drop(held);
    wait_until(|| first.app.sd.stat(PACKAGE_FILE).is_err(), "package never discarded");
    let delete_calls = spy.calls();
    assert!(!delete_calls.is_empty() && delete_calls.iter().all(|call| call.thread != main));
}

fn has_log(bench: &Bench, text: &str) -> bool {
    bench
        .app
        .state
        .with_log_since(0, |mut fresh| fresh.lines.any(|line| line.text(ui::Language::DEFAULT.locale()).contains(text)))
}

#[test]
fn stale_not_now_worker_does_not_recreate_declined_after_delete() {
    let mut bench = downloaded("ask-stale-keep");
    assert!(question(&mut bench).is_some());
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    answer(&mut bench, Key::B);
    assert!(bench.app.is_settling(), "settling waits for Keep write");
    std::thread::sleep(Duration::from_millis(10));
    // Run Delete synchronously before the paused Not now worker wakes.
    bench.fake.workers_apart.store(false, Ordering::Relaxed);
    from_row(&mut bench);
    answer(&mut bench, Key::X);
    assert!(bench.app.sd.stat(UPDATE_DIR).is_err(), "delete completed first");
    drop(held);
    wait_until(|| !bench.app.homebrew.is_writing(), "stale keep worker never ended");
    assert!(!bench.app.is_settling());
    assert!(declined::read(bench.app.sd.as_ref()).is_none(), "stale keep resurrected declined");
    assert!(bench.app.sd.stat(UPDATE_DIR).is_err());
    assert!(!has_log(&bench, "declined"), "stale keep tried to write declined");
}

#[test]
fn delete_mid_download_does_not_wipe_newly_downloaded_release() {
    let first = downloaded("ask-delete-mid-bring");
    let spy = SpyFs::new(first.app.sd.clone());
    let (hit, gate) = spy.pause_on("create", &server::card::part_path(PACKAGE_FILE));
    let held = gate.lock().unwrap();
    let fake = Arc::new(Fake::installed(OWN, site(NEWEST, &package(), &stand_in())));
    fake.workers_apart.store(true, Ordering::Relaxed);
    let app = App::trusting(fake.clone(), spy.clone(), trusted());
    app.update_settings(|settings| *settings = Settings { app_check: AppUpdates::Download, ..answered() });
    app.state.show_screens(true);
    let mut bench = Bench { view: View::new(app.plat.as_ref()), nav: Nav::starting(&app), app, fake };
    bench.app.tick_homebrew(true, Instant::now() + Duration::from_secs(60));
    wait_until(|| hit.load(Ordering::Acquire), "download never reached part create");
    assert_eq!(bench.app.homebrew.ready().map(|ready| ready.version), Some(NEWER.into()));
    bench.app.delete_update();
    assert!(bench.app.is_settling(), "settling waits for queued delete");
    std::thread::sleep(Duration::from_millis(15));
    drop(held);
    wait_until(|| !bench.app.homebrew.is_running() && !bench.app.homebrew.is_writing(), "bring or delete stalled");
    assert!(!bench.app.is_settling());
    assert_eq!(bench.app.homebrew.ready().map(|ready| ready.version), Some(NEWEST.into()));
    let on_disk = server::homebrew::update::kept(bench.app.sd.as_ref(), &SigningKey(*stand_in().pk), server::VERSION);
    assert_eq!(on_disk.map(|ready| ready.version), Some(NEWEST.into()), "delete wiped newly downloaded release");
}

#[test]
fn queued_not_now_and_delete_stay_consistent_with_bring() {
    let first = downloaded("ask-queued-bring");
    let mut bench = restarted(&first, site(NEWER, &package(), &stand_in()));
    assert!(question(&mut bench).is_some());
    // Not now queued before same-version bring stays declined.
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    answer(&mut bench, Key::B);
    assert!(bench.app.is_settling());
    bench.fake.workers_apart.store(false, Ordering::Relaxed);
    bench.tick();
    assert!(bench.app.homebrew.is_declined(NEWER));
    assert_eq!(declined::read(bench.app.sd.as_ref()).as_deref(), Some(NEWER));
    drop(held);
    wait_until(|| !bench.app.homebrew.is_writing(), "queued decline never ended");
    assert!(bench.app.homebrew.is_declined(NEWER));
    assert_eq!(declined::read(bench.app.sd.as_ref()).as_deref(), Some(NEWER));
    assert!(!has_log(&bench, "declined"));
    // Delete queued before bring discards old files and downloads fresh.
    let mut next = restarted(&bench, site(NEWER, &package(), &stand_in()));
    next.fake.workers_apart.store(true, Ordering::Relaxed);
    let pause = next.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    next.app.delete_update();
    assert!(next.app.is_settling());
    next.fake.workers_apart.store(false, Ordering::Relaxed);
    next.tick();
    drop(held);
    wait_until(|| !next.app.homebrew.is_writing(), "queued delete never ended");
    assert!(next.asked().iter().any(|url| url == PACKAGE_URL), "bring reused deleted files");
    assert_eq!(next.app.homebrew.ready().map(|ready| ready.version), Some(NEWER.into()));
    assert!(!next.app.homebrew.is_declined(NEWER) && declined::read(next.app.sd.as_ref()).is_none());
    assert!(next.app.sd.stat(PACKAGE_FILE).is_ok(), "delayed delete wiped fresh download");
}
