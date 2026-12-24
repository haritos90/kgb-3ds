//! The app that runs now: its own updater replaces it.

use std::sync::atomic::Ordering;

use super::*;

/// This app's own program.
fn program() -> &'static str {
    format!("/3ds/{}.3dsx", server::ID).leak()
}

/// A newer version of what `ids` and `files` name.
fn newer(name: &'static str, ids: &'static str, files: &'static str) -> Made {
    Made { ids, ..outdated(name, files, script("app.3dsx", &[download("app", "/3ds/app.3dsx")])) }
}

/// The names of the Options rows.
fn rows(bench: &mut Bench) -> Vec<String> {
    bench.press(Key::A);
    let menu = menu(bench);
    bench.press(Key::B);
    pairs(&menu).iter().map(|(name, _)| name.to_string()).collect()
}

/// Whether Options or Details offers a run or a removal.
fn is_offered(bench: &mut Bench) -> bool {
    let is_run = |name: &str| ["Install", "Update", "Install again", "Remove"].contains(&name);
    let in_options = rows(bench).iter().any(|name| is_run(name));
    option(bench, "Details");
    let Bottom::Pager(pager) = bench.screens().1.body else { panic!("not Details") };
    bench.press(Key::A);
    let is_open = asked(bench).is_some();
    bench.press(Key::B);
    let in_details = pager.header.is_some_and(|own| own.key == Key::A);
    assert_eq!((in_options, in_options), (in_details, is_open), "Options and Details agree");
    in_options
}

#[test]
fn the_running_title_is_not_offered() {
    let mut bench = placed("store-own-title", &[newer("Own App", "99D", "")], &[]);
    assert!(!is_offered(&mut bench));
}

#[test]
fn the_running_program_is_not_offered_and_a_mere_copy_is() {
    for (runs, test) in [(true, "store-own-program"), (false, "store-own-copy")] {
        let mut bench = placed(test, &[newer("Own App", "", program())], &[]);
        bench.fake.runs_as_homebrew.store(runs, Ordering::Relaxed);
        assert_eq!(is_offered(&mut bench), !runs);
    }
}

#[test]
fn update_all_leaves_the_running_app_out_and_says_why() {
    let (one, two) = ("/3ds/one.3dsx", "/3ds/two.3dsx");
    let apps = [
        outdated("Amber One", one, script("one.3dsx", &[download("one", one)])),
        outdated("Birch Two", two, script("two.3dsx", &[download("two", two)])),
        newer("Own App", "", program()),
    ];
    let mut bench = placed("store-own-every", &apps, &[("one", b"1"), ("two", b"2"), ("app", b"3")]);
    bench.fake.runs_as_homebrew.store(true, Ordering::Relaxed);
    every::install(&mut bench, &["Amber One", "Birch Two"]);
    bench.app.sd.write_all(program(), b"old").unwrap();
    bench.nav.titles.reload_homebrew();
    settle(&mut bench);
    assert_eq!(list(&mut bench).counts[2], 3);
    option(&mut bench, "Update all");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.title.as_str(), lines(&sheet)), ("Update 2 apps?", vec!["Left out: Own App"]));
    assert_eq!(value(&page(&mut bench), "Own App"), Some("Cannot replace the running app"));
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(on_card(&bench, program()).as_deref(), Some(&b"old"[..]));
}
