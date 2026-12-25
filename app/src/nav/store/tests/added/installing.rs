//! Installs, updates and removals of an added store's apps.

use server::store::note::Origin;
use server::store::sources::identity::StoreId;

use super::placing::deeds::MOVED;
use super::placing::{LANTERN, publish, question};
use super::*;

/// Publishes `apps` anew under `revision` and checks the store.
fn renew(bench: &mut Bench, revision: i64, apps: &[Sold]) {
    serve(bench, LINK, shelf(SHELF, revision, apps));
    option(bench, "Check now");
    settle(bench);
}

fn newer(app: &Sold) -> Sold {
    Sold { version: "1.1.0", ..app.clone() }
}

/// Every noted app, its version, and whether Homebrew placed it.
fn noted(bench: &Bench) -> Vec<(String, String, bool)> {
    let noted = bench.app.store_opener().noted().unwrap();
    let mut all: Vec<_> =
        noted.all().map(|run| (run.app.clone(), run.version.clone(), run.origin.is_signed())).collect();
    all.sort();
    all
}

#[test]
fn an_app_installs_updates_and_goes_as_one_of_homebrew_does() {
    let radio = sold("Moth Radio");
    let mut bench = shop("added-installs", std::slice::from_ref(&radio));
    option(&mut bench, "Install");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("Install?", "Moth Radio 1.0.0"));
    let said = ["Updates come from Harbor Shelf", "Writes moth-radio.3dsx", "Downloads from files.example.com"];
    assert_eq!(lines(&sheet), said);
    let facts = page(&mut bench);
    assert_eq!(facts[0], (String::new(), SHELF.into()), "the store heads the page");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(on_card(&bench, &place_of("Moth Radio")).as_deref(), Some(&b"Moth Radio"[..]));
    assert_eq!(stands(&mut bench), [("Moth Radio".into(), Standing::Installed)]);
    assert_eq!(added(&mut bench).list.counts, [1, 1, 0]);

    renew(&mut bench, 2, &[newer(&radio)]);
    assert_eq!(stands(&mut bench), [("Moth Radio".into(), Standing::Update)]);
    option(&mut bench, "Update");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("Update?", "Moth Radio 1.0.0 → 1.1.0"));
    assert_eq!(lines(&sheet), ["Replaces moth-radio.3dsx", "Downloads from files.example.com"]);
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(stands(&mut bench), [("Moth Radio".into(), Standing::Installed)]);

    option(&mut bench, "Remove");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("Remove?", "Moth Radio"));
    assert_eq!(page(&mut bench)[0].1, SHELF);
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(on_card(&bench, &place_of("Moth Radio")), None);
    assert_eq!(stands(&mut bench), [("Moth Radio".into(), Standing::Absent)]);
}

#[test]
fn a_file_an_added_store_deletes_after_a_move_is_named_as_the_card_calls_it() {
    for (test, [from, to, gone], path) in MOVED {
        let steps = format!(
            r#"{{"type":"move","old":"{from}","new":"{to}"}},{{"type":"deleteFile","file":"{gone}"}},{{"type":"mkdir","directory":"/3ds/moth"}}"#
        );
        let radio = Sold { scripts: format!(r#""a":[{steps}]"#), ..sold("Moth Radio") };
        let mut bench = shop(&format!("added-moves-{test}"), &[radio]);
        bench.app.sd.mkdirs("/saves").unwrap();
        bench.app.sd.write_all(path, b"mine").unwrap();
        option(&mut bench, "Install");
        let sheet = prompt(&mut bench);
        let named = format!("Deletes {}", server::paths::name(path));
        assert_eq!((sheet.lines[0].text.as_str(), sheet.lines[0].tone), (named.as_str(), ui::model::Tone::Bad));
        assert_eq!(value(&page(&mut bench), "Deletes"), Some(path));
        answer(&mut bench, Key::Y);
        finish(&mut bench);
        assert_eq!((asked(&mut bench), on_card(&bench, path), on_card(&bench, gone)), (None, None, None), "{test}");
    }
}

#[test]
fn a_twin_is_asked_about_by_name_and_each_store_keeps_its_own() {
    let mut twin = sold("Lantern Sync");
    twin.scripts = fetching("lantern.3dsx", "lantern-sync.3dsx", "%3DSX%/shelf/lantern.3dsx");
    let mut bench = shop("added-twins", std::slice::from_ref(&twin));
    option(&mut bench, "Install");
    let sheet = prompt(&mut bench);
    assert_eq!(
        (sheet.lines[0].text.as_str(), sheet.lines[0].tone),
        ("Also in Homebrew: Lantern Sync", ui::model::Tone::Warn)
    );
    assert_eq!(sheet.lines[1].text, "Updates come from Harbor Shelf");
    assert_eq!(value(&page(&mut bench), "Also in Homebrew"), Some("Lantern Sync"));
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(stands(&mut bench)[0].1, Standing::Installed);
    bench.press(Key::Select);
    assert_eq!(names(&mut bench), named(&[absent("Lantern Sync")]), "Homebrew's own is not here");

    run(&mut bench, "Install");
    finish(&mut bench);
    assert_eq!(names(&mut bench)[0].1, Standing::Installed);
    publish(&mut bench);
    assert_eq!(names(&mut bench)[0].1, Standing::Update);
    bench.press(Key::Select);
    bench.press(Key::Select);
    assert_eq!(stands(&mut bench)[0].1, Standing::Installed, "an update of Homebrew's is none of the store's");
    renew(&mut bench, 2, &[newer(&twin)]);
    assert_eq!(stands(&mut bench)[0].1, Standing::Update);
    run(&mut bench, "Update");
    finish(&mut bench);
    let lantern = |version: &str, is_signed| ("Lantern Sync".to_string(), version.to_string(), is_signed);
    assert_eq!(noted(&bench), [lantern("1.1.0", false), lantern("1.2", true)]);
    bench.press(Key::Select);
    assert_eq!(names(&mut bench)[0].1, Standing::Update, "nor is the store's one of Homebrew's");
}

#[test]
fn update_all_takes_the_open_stores_apps_alone() {
    let apps = [sold("Lantern Sync"), sold("Glass Tides"), sold("Moth Radio")];
    let mut bench = shop("added-every", &apps);
    for app in &apps {
        go_to(&mut bench, &app.name);
        run(&mut bench, "Install");
        finish(&mut bench);
    }
    renew(&mut bench, 2, &apps.each_ref().map(newer));
    assert_eq!(added(&mut bench).list.counts, [3, 3, 3]);
    option(&mut bench, "Update all");
    let sheet = prompt(&mut bench);
    assert_eq!(
        (sheet.title.as_str(), sheet.name.as_str()),
        ("Update 3 apps?", "Lantern Sync, Glass Tides, Moth Radio")
    );
    assert_eq!(page(&mut bench)[0], (String::new(), SHELF.into()), "whose apps they are");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    let all = noted(&bench);
    assert!(all.len() == 3 && all.iter().all(|(_, version, is_signed)| version == "1.1.0" && !is_signed), "{all:?}");
    assert_eq!(added(&mut bench).list.counts, [3, 3, 0]);
}

#[test]
fn update_all_in_homebrew_leaves_the_stores_apps_alone() {
    let radio = [sold("Moth Radio"), sold("Glass Tides")];
    let mut bench = shop("added-every-homebrew", &radio);
    for app in &radio {
        go_to(&mut bench, &app.name);
        run(&mut bench, "Install");
        finish(&mut bench);
    }
    renew(&mut bench, 2, &radio.each_ref().map(newer));
    bench.press(Key::Select);
    assert_eq!(list(&mut bench).counts[2], 0);
    bench.press(Key::A);
    assert!(pairs(&menu(&mut bench)).iter().all(|(name, _)| *name != "Update all"));
}

#[test]
fn a_file_of_a_homebrew_app_is_named_before_it_is_replaced() {
    let skin = |version| Sold { version, scripts: fetching("skin.3dsx", "skin.3dsx", LANTERN), ..sold("Ember Skin") };
    let mut bench = shop("added-shares", &[skin("1.0.0")]);
    serve(&bench, &format!("{FILES}/skin.3dsx"), "skin");
    bench.press(Key::Select);
    run(&mut bench, "Install");
    finish(&mut bench);
    assert_eq!(on_card(&bench, LANTERN).as_deref(), Some(&b"homebrew's"[..]));
    bench.press(Key::Select);
    bench.press(Key::Select);
    settle(&mut bench);
    option(&mut bench, "Install");
    let sheet = prompt(&mut bench);
    assert_eq!(
        (sheet.lines[0].text.as_str(), sheet.lines[0].tone),
        ("Uses a file of Lantern Sync", ui::model::Tone::Warn)
    );
    assert_eq!(value(&page(&mut bench), "App"), Some("Ember Skin"));
    let shared = ("App".to_string(), format!("Lantern Sync · {LANTERN}"));
    assert!(page(&mut bench).contains(&shared), "{:?}", page(&mut bench));
    answer(&mut bench, Key::Y);
    let asked = question(&mut bench);
    assert_eq!((asked.title.as_str(), lines(&asked)[0]), ("Replace files?", "1 file belongs to another app"));
    answer(&mut bench, Key::B);
    finish(&mut bench);
    assert_eq!(on_card(&bench, LANTERN).as_deref(), Some(&b"homebrew's"[..]), "No keeps the file");
}

#[test]
fn update_all_leaves_out_what_would_replace_a_file_of_homebrews() {
    let apps = [sold("Ember Skin"), sold("Moth Radio")];
    let mut bench = shop("added-every-shares", &apps);
    bench.press(Key::Select);
    run(&mut bench, "Install");
    finish(&mut bench);
    bench.press(Key::Select);
    bench.press(Key::Select);
    settle(&mut bench);
    for app in &apps {
        go_to(&mut bench, &app.name);
        run(&mut bench, "Install");
        finish(&mut bench);
    }
    let skin = Sold { scripts: fetching("ember-skin.3dsx", "ember-skin.3dsx", LANTERN), ..newer(&apps[0]) };
    renew(&mut bench, 2, &[skin, newer(&apps[1])]);
    option(&mut bench, "Update all");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("Update 1 app?", "Moth Radio"));
    assert_eq!(sheet.lines[0].text, "Left out: Ember Skin");
    assert_eq!(value(&page(&mut bench), "Ember Skin"), Some("Uses a file of Lantern Sync"));
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(on_card(&bench, LANTERN).as_deref(), Some(&b"homebrew's"[..]));
    let versions: Vec<String> = noted(&bench).into_iter().map(|(_, version, _)| version).collect();
    assert_eq!(versions, ["1.0.0", "1.2", "1.1.0"]);
}

#[test]
fn an_app_without_a_download_is_shown_and_not_offered() {
    let bare = Sold { scripts: String::new(), ..sold("Paper Comet") };
    let mut bench = shop("added-bare", &[bare]);
    bench.press(Key::A);
    assert_eq!(pairs(&menu(&mut bench))[1], ("Install", "Not offered"));
}

#[test]
fn what_an_added_store_places_is_noted_as_its_own() {
    let mut bench = shop("added-noted", &[sold("Moth Radio")]);
    run(&mut bench, "Install");
    finish(&mut bench);
    let run = &bench.app.store_runs()[0];
    assert_eq!(run.origin, StoreId::of(LINK).origin());
    assert!(matches!(&run.origin, Origin::Added(id) if !id.contains("example")), "an address stays out of the note");
}
