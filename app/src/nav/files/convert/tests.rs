use std::sync::Arc;
use std::sync::atomic::Ordering;

use server::cci;
use server::install::Identity;
use server::paths;
use server::state::{Job, Kind, Reach, Subject};
use ui::model::{Key, Tab, Touch};

use super::{Converting, Work};
use crate::app::App;
use crate::buttons::Buttons;
use crate::nav::Keys;
use crate::nav::confirm::tests::drawn;
use crate::nav::files::Page;
use crate::nav::files::looks::{Found, Item, Look};
use crate::nav::files::queue::Queued;
use crate::nav::files::work::Converted;
use crate::nav::tests::{enter_text, finish_typing, on, typed_line};
use crate::remote::Source;
use crate::tests::{Bench, Fake, SpyFs, answered, card, root, wait_some, wait_until};
use crate::whole::FsExt;

const IMAGE: &str = "game.3ds";
/// What the image's CIA installs.
const PACKAGE: Identity = Identity { title: 0x0004_0000_0003_0600, version: Some(0x0410) };

/// The Convert page open for an image on the card.
fn convert_page(name: &str) -> Bench {
    let mut bench = on(name, Tab::Home);
    bench.app.sd.write_all(&format!("/{IMAGE}"), b"data").unwrap();
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    let files = &mut bench.nav.files;
    let entry = files.entries.iter().find(|entry| entry.name == IMAGE).unwrap().clone();
    let image = Item::new(&files.dir, &entry);
    files.converting =
        Some(Converting { image, folder: "/".into(), name: "game.cia".into(), bytes: 4, package: PACKAGE });
    files.page = Page::Convert { cursor: 0 };
    bench
}

/// The prompt's title, name and lines.
fn prompt(bench: &mut Bench) -> (String, String, Vec<String>) {
    let (_, bottom) = bench.screens();
    let prompt = bottom.prompt.expect("a prompt");
    (prompt.title.clone(), prompt.name.clone(), prompt.lines.iter().map(|line| line.text.clone()).collect())
}

#[test]
fn a_typed_name_the_card_refuses_says_so() {
    let mut bench = convert_page("convert-name");
    bench.tap(Touch::Row(1));
    enter_text(&mut bench, "a?b");
    assert_eq!(bench.toast().as_deref(), Some("Names cannot contain ?"));
    assert_eq!(bench.logged(), "CONVERT a?b.cia: invalid path");
    let long = "x".repeat(paths::MAX_NAME_UNITS);
    enter_text(&mut bench, &long);
    assert_eq!(bench.toast().as_deref(), Some("Name too long"), "with the extension added");
    assert_eq!(typed_line(&bench).map(|(_, text)| text), Some(long), "the keys stay");
    finish_typing(&mut bench, "quarry");
    assert!(typed_line(&bench).is_none() && bench.toast().is_none());
    assert_eq!(bench.nav.files.converting.as_ref().map(|own| own.name.as_str()), Some("quarry.cia"));
}

#[test]
fn a_typed_folder_that_is_not_there_says_so() {
    let mut bench = convert_page("convert-folder");
    bench.tap(Touch::Row(0));
    finish_typing(&mut bench, "/nowhere");
    assert_eq!(bench.toast().as_deref(), Some("No such folder: /nowhere"));
    assert_eq!(bench.logged(), "OPEN /nowhere: no such folder");
    assert!(bench.nav.files.converting.as_ref().is_some_and(|converting| converting.folder == "/"));
}

#[test]
fn a_conversion_without_certificates_opens_its_prompt() {
    let mut bench = convert_page("convert-certificates");
    bench.tap(Touch::Row(2));
    let (title, name, lines) = prompt(&mut bench);
    assert_eq!((title.as_str(), name.as_str()), ("Cannot convert", IMAGE));
    assert_eq!(lines, ["Console certificates not found", "Build the CIA in GodMode9"]);
    assert_eq!(bench.logged(), "CONVERT game.3ds: console certificates not found");
}

#[test]
fn a_target_that_does_not_read_is_no_free_name() {
    use std::os::unix::fs::PermissionsExt;
    let mut bench = convert_page("convert-unread");
    bench.app.sd.mkdirs("/locked").unwrap();
    bench.nav.files.converting.as_mut().unwrap().folder = "/locked".into();
    let locked = root("convert-unread").join("locked");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    bench.tap(Touch::Row(2));
    let (title, name, lines) = prompt(&mut bench);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!((title.as_str(), name.as_str()), ("Cannot convert", "game.cia"));
    assert_eq!(lines, ["Access denied", "Choose another place"]);
    assert!(bench.logged().starts_with("CONVERT game.cia: access denied"), "{}", bench.logged());
}

#[test]
fn a_conversion_already_running_says_so() {
    let mut bench = convert_page("convert-running");
    let running = bench.app.state.begin(cci::job(IMAGE), 0, Reach::Anywhere);
    bench.tap(Touch::Row(2));
    assert_eq!(bench.toast().as_deref(), Some("Not converted: already running"));
    assert_eq!(bench.logged(), "CONVERT game.3ds: already running");
    drop(running);
}

#[test]
fn existing_target_is_checked_off_thread_inside_convert_worker() {
    let main = std::thread::current().id();
    let inner = card("convert-exists-off-thread");
    inner.write_all(&format!("/{IMAGE}"), b"data").unwrap();
    inner.write_all("/game.cia", b"old").unwrap();
    let spy = SpyFs::new(inner);
    let fake = Arc::new(Fake::new());
    let app = App::new(fake.clone(), spy.clone());
    app.update_settings(|settings| *settings = answered());
    let mut bench = Bench::with(app, fake);
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    let files = &mut bench.nav.files;
    let entry = files.entries.iter().find(|entry| entry.name == IMAGE).unwrap().clone();
    let image = Item::new(&files.dir, &entry);
    files.converting =
        Some(Converting { image, folder: "/".into(), name: "game.cia".into(), bytes: 4, package: PACKAGE });
    files.page = Page::Convert { cursor: 0 };
    spy.clear();
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.tap(Touch::Row(2));
    assert!(spy.calls().iter().all(|call| call.path != "/game.cia"), "start_convert stated target on main thread");
    drop(held);
    let prompt = wait_some(|| bench.screens().1.prompt, "convert refusal never arrived");
    assert_eq!((prompt.title.as_str(), prompt.name.as_str()), ("Cannot convert", "game.cia"));
    let stats: Vec<_> = spy.calls().into_iter().filter(|call| call.op == "stat" && call.path == "/game.cia").collect();
    assert!(!stats.is_empty() && stats.iter().all(|call| call.thread != main), "{stats:?}");
}

#[test]
fn convert_folder_checks_path_off_thread_and_ignores_stale_result() {
    let mut bench = convert_page("convert-folder-async");
    bench.app.sd.mkdirs("/out").unwrap();
    bench.app.sd.mkdirs("/other").unwrap();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    bench.tap(Touch::Row(0));
    let held = bench.fake.lane_pause.hold();
    finish_typing(&mut bench, "/out");
    assert_eq!(bench.nav.files.converting.as_ref().map(|converting| converting.folder.as_str()), Some("/"));
    drop(held);
    wait_until(
        || {
            bench.screens();
            bench.nav.files.converting.as_ref().map(|converting| converting.folder.as_str()) == Some("/out")
        },
        "convert folder check never completed",
    );
    // Closing Convert discards a stale missing folder without toasting.
    bench.tap(Touch::Row(0));
    let held = bench.fake.lane_pause.hold();
    finish_typing(&mut bench, "/ghost-convert");
    bench.press(Key::B);
    assert!(bench.nav.files.converting.is_none());
    drop(held);
    bench.fake.workers.settle();
    bench.screens();
    assert!(bench.nav.files.converting.is_none());
    assert!(bench.toast().is_none(), "stale missing ConvertFolder toasted");
    let logged = bench.app.state.with_log_since(0, |mut fresh| {
        fresh.lines.any(|line| line.text(ui::Language::DEFAULT.locale()).contains("/ghost-convert"))
    });
    assert!(!logged, "stale missing ConvertFolder logged");
    // Reopening Convert discards an earlier in-flight folder check.
    let entry = bench.nav.files.entries.iter().find(|entry| entry.name == IMAGE).unwrap().clone();
    let image = Item::new(&bench.nav.files.dir, &entry);
    let facts = cci::Facts { name: None, bytes: 4, package: PACKAGE };
    bench.nav.files.looks.keep(image.clone(), Look { mtime: None, found: Found::Image(Ok(facts)) });
    assert!(bench.nav.files.convert_open(&image).is_none());
    bench.tap(Touch::Row(0));
    let held = bench.fake.lane_pause.hold();
    finish_typing(&mut bench, "/other");
    assert!(bench.nav.files.convert_open(&image).is_none());
    drop(held);
    bench.fake.workers.settle();
    bench.screens();
    assert_eq!(bench.nav.files.converting.as_ref().map(|converting| converting.folder.as_str()), Some("/"));
}

#[test]
fn only_the_console_vouches_for_an_image_it_installs() {
    for (source, vouched) in [(Source::Page, None), (Source::Console, Some(PACKAGE))] {
        let mut bench = convert_page("convert-chosen");
        // Behind a long job the order waits to be read.
        let long = bench.app.state.begin(Job::new(Kind::Delete, Subject::Name("films".into())), 0, Reach::Anywhere);
        long.transfer.set_long(true);
        let none = Buttons::empty();
        bench.keys(&Keys::new(none, none, none, (none, 0), Some(Touch::Row(3))).by(source));
        drop(long);
        let (_, held) = bench.nav.files.queue.next(&bench.app.state, |_| true).unwrap();
        let Queued::Work(Work::Convert { to: Converted::Install { chosen, .. }, .. }) = held.queued else {
            panic!("no install waits")
        };
        assert_eq!(chosen, vouched, "{source:?}");
    }
}

#[test]
fn the_page_names_a_long_image_and_its_cia_by_how_they_end() {
    let mut bench = convert_page("convert-long-name");
    let files = &mut bench.nav.files;
    let mut entry = files.entries[0].clone();
    entry.name = "Harbor Lights - The Keeper of the Northern Road (Europe) (Rev 12).3ds".into();
    let converting = files.converting.as_mut().unwrap();
    converting.name = entry.name.replace(".3ds", ".cia");
    converting.image = Item::new(&files.dir, &entry);
    let named = drawn(&mut bench, "Harbor");
    let [image, cia] = named.as_slice() else { panic!("{named:?}") };
    assert!(image.ends_with("12).3ds") && cia.ends_with("12).cia"), "{named:?}");
}
