//! Runs and sheets, the card off the screen thread.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use server::card::dirs;
use server::platform::Fs;
use server::time::Formats;

use super::*;
use crate::app::App;
use crate::nav::Nav;
use crate::tests::{GuardedFs, card, trusted};
use crate::view::View;

/// Screens again until `is_ready`, as frames go by.
fn frames_until(bench: &mut Bench, what: &str, is_ready: impl Fn(&mut Bench) -> bool) {
    wait_until(
        || {
            bench.app.tick_homebrew(false, Instant::now());
            bench.nav.tick(&bench.app, true);
            is_ready(bench)
        },
        what,
    );
}

/// The open sheet once its facts were read.
fn read_sheet(bench: &mut Bench) {
    let is_read = |bench: &mut Bench| asked(bench).is_some_and(|sheet| sheet.confirm.is_some());
    frames_until(bench, "the sheet's facts", is_read);
}

/// The Store on `made` alone, armed, and its card.
fn armed(test: &str, made: Made, bodies: &[(&str, &[u8])]) -> (Bench, Arc<dyn Fs>) {
    let (table, site) = site_of(&[made]);
    let sd = card(test);
    sd.mkdirs(dirs::APP).unwrap();
    unchecked().save(sd.as_ref(), Formats::default()).unwrap();
    sd.write_all(RELEASES_FILE, table.as_bytes()).unwrap();
    let fake = Arc::new(Fake::installed(OWN, site));
    fake.all_workers_apart.store(true, Ordering::Relaxed);
    for (name, body) in bodies {
        let answer = Site::Body { bytes: body.to_vec(), length: Some(body.len() as u64) };
        fake.host.sites.serve(&format!("{WEB}/{name}"), answer);
    }
    let app = App::trusting(fake.clone(), GuardedFs::wrapping(sd.clone(), fake.guard.clone()), trusted());
    app.state.show_screens(true);
    let mut bench = Bench { view: View::new(app.plat.as_ref()), nav: Nav::starting(&app), app, fake };
    bench.read_titles(&[]);
    bench.tap(Touch::Tab(Tab::Store));
    bench.fake.guard.arm();
    let has_row = |bench: &mut Bench| matches!(bench.screens().0.body, Top::Store(list) if list.rows.total == 1);
    frames_until(&mut bench, "the table", has_row);
    (bench, sd)
}

fn disarmed(mut bench: Bench) {
    bench.fake.guard.disarm();
    wait_until(|| !bench.app.is_settling(), "the app's rest");
}

#[test]
fn an_install_and_a_removal_touch_no_card_on_the_screen_thread() {
    let (mut bench, sd) = armed("store-guarded-card", lantern(""), &[("lantern.3dsx", b"new")]);
    option(&mut bench, "Install");
    read_sheet(&mut bench);
    answer(&mut bench, Key::Y);
    let is_here = |bench: &mut Bench| {
        bench.press(Key::A);
        let has_remove = pairs(&menu(bench)).iter().any(|(name, _)| *name == "Remove");
        bench.press(Key::B);
        has_remove
    };
    frames_until(&mut bench, "the note", is_here);
    option(&mut bench, "Remove");
    read_sheet(&mut bench);
    answer(&mut bench, Key::Y);
    frames_until(&mut bench, "the removal", |_| sd.stat(LANTERN).is_err());
    disarmed(bench);
}

#[test]
fn a_runs_question_and_its_answer_touch_no_card_on_the_screen_thread() {
    let unpack = step("extractFile", &["file", "/lantern.zip", "input", "", "output", "/"]);
    let app = with_steps(&[download("lantern.zip", "/lantern.zip"), unpack]);
    let pack = zip("boot.3dsx", b"menu");
    let bodies: [(&str, &[u8]); 2] = [("lantern.3dsx", b"new"), ("lantern.zip", &pack)];
    let (mut bench, sd) = armed("store-guarded-question", app, &bodies);
    option(&mut bench, "Install");
    read_sheet(&mut bench);
    answer(&mut bench, Key::Y);
    let is_asked = |bench: &mut Bench| asked(bench).is_some_and(|sheet| sheet.title == "Change start-up files?");
    frames_until(&mut bench, "the question", is_asked);
    page(&mut bench);
    answer(&mut bench, Key::Y);
    frames_until(&mut bench, "the start-up file", |_| sd.stat("/boot.3dsx").is_ok());
    frames_until(&mut bench, "the run's end", |bench| !bench.app.state.finished_installs().is_empty());
    disarmed(bench);
}

#[test]
fn the_stores_own_question_touches_no_card_on_the_screen_thread() {
    let ask = step("promptMessage", &["message", "Add the theme too?", "count", "1"]);
    let app = with_steps(&[ask, download("theme.zip", "/theme.zip")]);
    let (mut bench, sd) = armed("store-guarded-asks", app, &[("lantern.3dsx", b"new"), ("theme.zip", b"theme")]);
    option(&mut bench, "Install");
    read_sheet(&mut bench);
    answer(&mut bench, Key::Y);
    let is_asked = |bench: &mut Bench| asked(bench).is_some_and(|sheet| sheet.title == "The store asks");
    frames_until(&mut bench, "the question", is_asked);
    page(&mut bench);
    answer(&mut bench, Key::Y);
    frames_until(&mut bench, "the theme", |_| sd.stat("/theme.zip").is_ok());
    frames_until(&mut bench, "the run's end", |bench| !bench.app.state.finished_installs().is_empty());
    disarmed(bench);
}
