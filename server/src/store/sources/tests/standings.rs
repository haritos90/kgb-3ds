//! What is installed, and what the signed table claims.

use super::clashes::{delete, fill, shift};
use super::standing::{Claimed, Clash, Console, Here, Owned, claimed, owned};
use super::*;
use crate::config::Order as Sorting;
use crate::homebrew::Release;
use crate::homebrew::standing::Standing;
use crate::platform::{Media, Title};
use crate::store::note::{Noted, Placed};
use crate::store::noted::NotedApps;
use crate::store::tests::card::place_release;
use crate::store::tests::{answer, look, order, question};
use crate::store::unistore::tests::{download, honest};
use crate::titles::found::{self, Proof};
use crate::titles::homebrew::HomebrewFile;
use crate::titles::known_families as families;
use crate::titles::rows::{Row, rows};

/// 2026-12-20, after every release here.
const LATE: u64 = 1_797_724_800;
const PADDLE: u64 = 0x0004_0000_0FA0_0100;

pub(super) fn release(name: &str, ids: &[u64], files: &[&str]) -> Release {
    Release {
        name: name.into(),
        version: "v1.0".into(),
        released: "2026-05-01".into(),
        ids: ids.to_vec(),
        files: files.iter().map(ToString::to_string).collect(),
        ..Release::default()
    }
}

/// `releases` in the store's file, with scripts of `steps`.
fn kept(shop: &Shop, releases: Vec<Release>, steps: impl Fn(&Release) -> Vec<String>) -> Catalogue {
    unistore::tests::kept(shop.rig.fs.as_ref(), &StoreId::of(LINK).file(), releases, steps)
}

fn installed(titles: &[(u64, u16)], files: &[&str], signed: &[Release]) -> Vec<Row> {
    let title = |(id, version): &(u64, u16)| Title {
        id: *id,
        media: Some(Media::Sd),
        size: 1,
        name: "Title".into(),
        version: *version,
        ..Title::default()
    };
    let file =
        |path: &&str| HomebrewFile { path: (*path).into(), size: 1, written: Some(LATE), ..HomebrewFile::default() };
    let titles = families(titles.iter().map(title).collect());
    rows(titles, files.iter().map(file).collect(), &[], &[], signed, Sorting::default())
}

pub(super) fn run(origin: Origin, app: &str, version: &str, released: &str, placed: Placed) -> Installed {
    let [app, script, version, released] = [app, "a", version, released].map(String::from);
    Installed { origin, app, script, version, released, when: 1, placed, ..Installed::default() }
}

/// An app of the store as `owned` tells it.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    row: usize,
    standing: Standing,
    version: Option<String>,
    is_noted: bool,
    is_ahead: bool,
}

/// `owned` over a shop's card; scripts place every file.
fn seen(shop: &Shop, apps: Vec<Release>, rows: &[Row], notes: &[Installed], signed: &[Release]) -> Vec<Seen> {
    seen_in(shop, &kept(shop, apps, honest), rows, notes, signed)
}

fn seen_in(shop: &Shop, apps: &Catalogue, rows: &[Row], notes: &[Installed], signed: &[Release]) -> Vec<Seen> {
    let (unfinished, installed) = notes.iter().cloned().partition(|run| run.is_unfinished);
    let notes = Noted { installed, unfinished };
    let fs = shop.rig.fs.as_ref();
    let here = Here::of(rows, &NotedApps::of(fs, notes.clone(), &[]));
    let console = Console { fs, here: &here, notes: &notes, signed };
    let job = shop.rig.state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
    let found = owned(&shop.sources, StoreId::of(LINK), apps, &console, &job.transfer).into_iter();
    let told = |Owned { found, is_noted, is_ahead }| {
        assert!(!found.proofs.is_empty(), "{found:?}");
        Seen { row: found.release, standing: found.standing, version: found.version, is_noted, is_ahead }
    };
    found.map(told).collect()
}

fn scanned(row: usize, standing: Standing, version: Option<&str>) -> Seen {
    Seen { row, standing, version: version.map(Into::into), is_noted: false, is_ahead: false }
}

#[test]
fn an_app_is_found_by_its_title_and_its_files() {
    let shop = shop("found");
    shop.rig.put("skins/leaf.png", "x");
    let apps = vec![
        release("None", &[0xF_B001], &["/skins/none.png"]),
        release("Paddle", &[0xF_A001], &[]),
        release("Relay", &[], &["%3DSX%/Relay.3dsx"]),
        release("Leaf", &[], &["/skins/leaf.png"]),
    ];
    let rows = installed(&[(PADDLE, 1 << 10)], &["/3ds/Relay.3dsx"], &[]);
    let wanted = [
        scanned(1, Standing::Current, Some("1.0.0")),
        scanned(2, Standing::Current, None),
        scanned(3, Standing::Current, None),
    ];
    assert_eq!(seen(&shop, apps.clone(), &rows, &[], &[]), wanted);
    let older = installed(&[(PADDLE, 0x3FF)], &[], &[]);
    assert_eq!(seen(&shop, apps, &older, &[], &[])[0].standing, Standing::Outdated);
}

#[test]
fn a_title_that_several_apps_list_shows_only_the_noted_one() {
    let shop = shop("title-of-two");
    let apps = ["Lamp", "Kite"].map(|name| release(name, &[0xF_A001], &[]));
    let rows = installed(&[(PADDLE, 0x3FF)], &[], &[]);
    assert_eq!(seen(&shop, apps[..1].to_vec(), &rows, &[], &[]).len(), 1);
    assert_eq!(seen(&shop, apps.to_vec(), &rows, &[], &[]), []);
    let mut placed = Placed::default();
    placed.add_title(PADDLE);
    let note = run(StoreId::of(LINK).origin(), "Kite", "v1.0", "2026-05-01", placed);
    let found = seen(&shop, apps.to_vec(), &rows, &[note], &[]);
    assert_eq!(found.iter().map(|own| (own.row, own.is_noted)).collect::<Vec<_>>(), [(1, true)]);
}

#[test]
fn a_row_of_the_signed_table_proves_nothing_by_its_place() {
    let shop = shop("places");
    let signed = [release("Relay", &[], &["%3DSX%/Relay.3dsx"])];
    let rows = installed(&[], &["/3ds/Relay.3dsx"], &signed);
    // The store's first app is not the signed table's first.
    assert_eq!(seen(&shop, vec![release("Paper", &[], &[])], &rows, &[], &signed), []);
}

#[test]
fn the_note_speaks_before_any_scan() {
    let shop = shop("noted");
    shop.rig.put("skins/leaf.png", "x");
    let origin = || StoreId::of(LINK).origin();
    let app = vec![release("Leaf", &[], &["/skins/leaf.png"])];
    let placed = |path: &str| {
        let mut placed = Placed::default();
        placed.add_file(path, false, look(shop.rig.fs.as_ref(), path));
        placed
    };
    let noted = |version: &str, released: &str| {
        let note = run(origin(), "Leaf", version, released, placed("/skins/leaf.png"));
        let found = seen(&shop, app.clone(), &[], &[note], &[]);
        assert!(
            found[0].is_noted && found[0].version.as_deref() == Some(version).filter(|version| !version.is_empty())
        );
        found[0].standing
    };
    assert_eq!(noted("v1.0", "2026-05-01"), Standing::Current);
    assert_eq!(noted("v0.9", "2026-04-30"), Standing::Outdated);
    assert_eq!(noted("v1.0", "2026-04-30"), Standing::Outdated, "a new build of one version");
    assert_eq!(noted("v0.9", "2026-05-01"), Standing::Outdated, "two versions of a day");
    assert_eq!(noted("v1.1", "2026-05-02"), Standing::Current, "the store went back");
    assert_eq!(noted("v1.0", ""), Standing::Current);
    let is_ahead = |version: &str, released: &str| {
        let note = run(origin(), "Leaf", version, released, placed("/skins/leaf.png"));
        seen(&shop, app.clone(), &[], &[note], &[])[0].is_ahead
    };
    assert!(is_ahead("v1.1", "2026-05-02") && !is_ahead("v1.0", "2026-05-01") && !is_ahead("v0.9", "2026-04-30"));
    // The older of two downloads speaks, while it is there.
    let two = |newer: &str| {
        let older = run(origin(), "Leaf", "v0.9", "2026-04-30", placed("/skins/leaf.png"));
        let notes = [run(origin(), "Leaf", "v1.0", "2026-05-01", placed(newer)), older];
        seen(&shop, app.clone(), &[], &notes, &[])[0].standing
    };
    assert_eq!([two("/skins/leaf.png"), two("/skins/gone.png")], [Standing::Outdated; 2]);
    // Once its files are gone, a note leaves the word.
    let gone = run(origin(), "Leaf", "v1.0", "2026-05-01", placed("/skins/gone.png"));
    assert_eq!(seen(&shop, app, &[], &[gone], &[]), [scanned(0, Standing::Current, None)]);
}

#[test]
fn what_another_store_installed_is_not_this_ones() {
    let shop = shop("another-stores");
    shop.rig.put("skins/leaf.png", "x");
    shop.rig.put("skins/reed.png", "x");
    let mut placed = Placed::default();
    placed.add_title(PADDLE);
    shop.rig.put("3ds/Relay.3dsx", "x");
    for path in ["/skins/leaf.png", "/3ds/Relay.3dsx"] {
        placed.add_file(path, false, look(shop.rig.fs.as_ref(), path));
    }
    let apps = || {
        vec![
            release("Paddle", &[0xF_A001], &[]),
            release("Leaf", &[], &["/Skins/LEAF.png"]),
            release("Relay", &[], &["%3DSX%/Relay.3dsx"]),
            release("Reed", &[], &["/skins/reed.png", "/skins/leaf.png"]),
        ]
    };
    let rows = installed(&[(PADDLE, 1 << 10)], &["/3ds/Relay.3dsx"], &[]);
    let found =
        |notes: &[Installed]| seen(&shop, apps(), &rows, notes, &[]).iter().map(|app| app.row).collect::<Vec<_>>();
    assert_eq!(found(&[]), [0, 2, 3]);
    for origin in [Origin::Table, StoreId::of("https://store.example.org/b").origin()] {
        // Another app of its name does not speak for it.
        for (app, is_unfinished) in [("Lamp", false), ("Lamp", true), ("Leaf", false)] {
            let note = Installed { is_unfinished, ..run(origin.clone(), app, "v9", "2026-09-01", placed.clone()) };
            // The file no note holds still speaks for its app.
            assert_eq!(seen(&shop, apps(), &rows, &[note], &[]), [scanned(3, Standing::Current, None)]);
        }
    }
    // A note under an older name is still its own.
    let renamed = run(StoreId::of(LINK).origin(), "Lamp", "v9", "2026-09-01", placed);
    assert_eq!(found(&[renamed]), [0, 2, 3]);
}

#[test]
fn a_folder_proves_no_app_of_an_added_store() {
    let shop = shop("folder-proof");
    shop.rig.put("3ds/some.3dsx", "x");
    shop.rig.put("skins/leaf.png", "x");
    let apps = [&["/3ds"][..], &["%3DSX%/"], &["/"], &["/skins"], &["/skins", "/skins/leaf.png"]];
    let mut apps: Vec<Release> = apps.iter().map(|files| release("App", &[], files)).collect();
    apps.iter_mut().for_each(|app| app.released = "2099-01-01".into());
    assert_eq!(seen(&shop, apps, &[], &[], &[]), [scanned(4, Standing::Outdated, None)]);
}

#[test]
fn a_file_proves_an_app_only_where_its_own_script_puts_it() {
    let shop = shop("script-proof");
    for path in ["skins/leaf.png", "luma/config.ini", "luma/plugins/a.3gx", "3ds/Relay.3dsx"] {
        shop.rig.put(path, "x");
    }
    let rows = installed(&[], &["/3ds/Relay.3dsx"], &[]);
    let (leaf, relay) = ("/skins/leaf.png", "%3DSX%/Relay.3dsx");
    let cases = [
        (leaf, download("/Skins/LEAF.png"), true),
        (leaf, shift("/a", leaf), true),
        (leaf, fill(leaf), true),
        (leaf, download("/skins/other.png"), false),
        (leaf, shift(leaf, "/a"), false),
        // What an archive holds is not known.
        (leaf, fill("/skins/"), false),
        (leaf, fill("/"), false),
        (leaf, [download(leaf), delete(leaf)].join(","), false),
        (leaf, [download(leaf), download("/boot.firm")].join(","), false),
        ("/luma/config.ini", download("/3ds/leaf.3dsx"), false),
        ("/luma/config.ini", download("/luma/config.ini"), false),
        ("/luma/plugins/a.3gx", download("/luma/plugins/a.3gx"), false),
        (relay, download("/3ds/Relay.3dsx"), true),
        (relay, download("/3ds/relay/Relay.3dsx"), false),
    ];
    for (file, steps, is_found) in cases {
        let apps = kept(&shop, vec![release("App", &[], &[file])], |_| vec![download("/x"), steps.clone()]);
        let wanted = is_found.then(|| scanned(0, Standing::Current, None));
        assert_eq!(seen_in(&shop, &apps, &rows, &[], &[]).pop(), wanted, "{file}: {steps}");
    }
    // A file that changed since is not the one listed.
    let apps = kept(&shop, vec![release("App", &[], &[leaf])], honest);
    assert_eq!(seen_in(&shop, &apps, &[], &[], &[]).len(), 1);
    shop.rig.put(&StoreId::of(LINK).file()[1..], "{}");
    assert_eq!(seen_in(&shop, &apps, &[], &[], &[]), []);
}

#[test]
fn a_release_day_far_ahead_alone_makes_nothing_installed() {
    let shop = shop("day-ahead");
    ["luma/config.ini", "3ds/tools.bin", "3ds/Relay.3dsx"].iter().for_each(|path| shop.rig.put(path, "x"));
    let rows = installed(&[(PADDLE, 0)], &["/3ds/Relay.3dsx"], &[]);
    let files = ["/luma/config.ini", "/3ds/tools.bin", "%3DSX%/Relay.3dsx", "/3ds/none.3dsx"];
    let mut apps: Vec<Release> =
        (0..).zip(files).map(|(at, file)| release(&format!("App {at}"), &[], &[file])).collect();
    apps.push(release("App", &[], &[]));
    apps.iter_mut().for_each(|app| app.released = "2099-01-01".into());
    let apps = kept(&shop, apps, |app| vec![download(&format!("/3ds/{}.3dsx", app.name))]);
    assert_eq!(seen_in(&shop, &apps, &rows, &[], &[]), []);
}

#[test]
fn a_file_that_several_apps_name_proves_the_noted_or_the_only_one_that_places_it() {
    let shop = shop("several");
    let path = "/skins/leaf.png";
    shop.rig.put(&path[1..], "x");
    let found = |placers: &[&str], notes: &[Installed]| {
        let apps = ["Leaf", "Reed", "Fern"].map(|name| release(name, &[], &[path])).to_vec();
        let steps = |app: &Release| vec![download(if placers.contains(&app.name.as_str()) { path } else { "/x" })];
        let found = seen_in(&shop, &kept(&shop, apps, steps), &[], notes, &[]);
        found.into_iter().map(|app| (app.row, app.is_noted)).collect::<Vec<_>>()
    };
    assert_eq!(found(&[], &[]), []);
    assert_eq!(found(&["Reed"], &[]), [(1, false)]);
    assert_eq!(found(&["Leaf", "Reed"], &[]), [], "either may have put it there");
    let mut placed = Placed::default();
    placed.add_file(path, false, look(shop.rig.fs.as_ref(), path));
    let note = [run(StoreId::of(LINK).origin(), "Leaf", "v1.0", "2026-05-01", placed)];
    for placers in [&[][..], &["Reed"], &["Leaf", "Reed"], &["Reed", "Fern"]] {
        assert_eq!(found(placers, &note), [(0, true)], "{placers:?}");
    }
}

#[test]
fn a_noted_title_counts_while_it_is_installed() {
    let shop = shop("noted-title");
    let mut placed = Placed::default();
    placed.add_title(PADDLE);
    let note = [run(StoreId::of(LINK).origin(), "Paddle", "v1.0", "2026-05-01", placed)];
    let app = || vec![release("Paddle", &[], &[])];
    assert!(seen(&shop, app(), &installed(&[(PADDLE, 0)], &[], &[]), &note, &[])[0].is_noted);
    assert_eq!(seen(&shop, app(), &[], &note, &[]), []);
}

#[test]
fn the_signed_table_claims_names_titles_and_files() {
    let signed = [
        release("Paddle", &[0xF_A001], &["%3DSX%/Paddle.3dsx"]),
        release("Relay", &[0x0003_0004_4B41_4441], &["/boot.firm"]),
        release("Wide", &[0x8B_B962], &[]),
    ];
    let apps = [
        release("paddle", &[], &[]),
        release("Pad\u{200d}dle ", &[], &[]),
        release("Paddle 2", &[0xF_A001], &[]),
        release("Whole", &[PADDLE], &[]),
        release("Copy", &[], &["/3DS/paddle.3dsx"]),
        release("Boot", &[], &["/boot.firm"]),
        release("Bits", &[0xB_B962], &[]),
        release("Other", &[0xF_A002], &["/3ds/Other.3dsx"]),
    ];
    let by = |signed: usize, by: Clash| Some(Claimed { signed, by });
    let wanted = [
        by(0, Clash::Name),
        by(0, Clash::Name),
        by(0, Clash::Title),
        by(0, Clash::Title),
        by(0, Clash::File),
        by(1, Clash::File),
        by(2, Clash::Title),
        None,
    ];
    assert_eq!(claimed(&signed, &apps), wanted);
}

#[test]
fn a_claimed_app_is_installed_by_its_own_note_alone() {
    let shop = shop("claimed");
    ["skins/leaf.png", "skins/mine.png"].iter().for_each(|path| shop.rig.put(path, "x"));
    let signed =
        [release("Paddle", &[0xF_A001], &[]), release("Leaf", &[], &[]), release("Mine", &[], &["/skins/mine.png"])];
    let rows = installed(&[(PADDLE, 1 << 10)], &[], &signed);
    let apps = || {
        vec![
            release("Paddle Two", &[0xF_A001], &[]),
            release("Leaf", &[], &["/skins/leaf.png"]),
            release("Theirs", &[], &["/skins/mine.png"]),
        ]
    };
    assert_eq!(seen(&shop, apps(), &rows, &[], &[]).len(), 3);
    assert_eq!(seen(&shop, apps(), &rows, &[], &signed), []);
    let mut placed = Placed::default();
    placed.add_title(PADDLE);
    let note = [run(StoreId::of(LINK).origin(), "Paddle Two", "v1.0", "2026-05-01", placed)];
    let found = seen(&shop, apps(), &rows, &note, &signed);
    assert_eq!(
        found,
        [Seen { row: 0, standing: Standing::Current, version: Some("1.0.0".into()), is_noted: true, is_ahead: false }]
    );
}

#[test]
fn what_the_signed_table_says_does_not_move() {
    let signed = [release("Paddle", &[0xF_A001], &[])];
    let before = installed(&[(PADDLE, 1 << 10)], &[], &signed);
    let shop = shop("unmoved-table");
    let mut newer = release("Paddle", &[0xF_A001], &[]);
    newer.version = "v9.0".into();
    seen(&shop, vec![newer], &before, &[], &signed);
    let Some(Row::Title { news, .. }) = before.iter().find(|row| !row.is_section()) else { panic!("{before:?}") };
    assert_eq!((news.release, news.standing), (Some(0), Standing::Current));
}

#[test]
fn an_app_one_step_back_is_outdated_whatever_the_scan_tells() {
    for origin in [Origin::Table, StoreId::of(LINK).origin()] {
        let shop = shop("one-step-back");
        let (rig, app) = (&shop.rig, vec![release("Leaf", &[], &[])]);
        let standing = || {
            let notes = rig.store.noted().unwrap().installed;
            let own = seen(&shop, app.clone(), &[], &notes, &[]).pop().map(|own| (own.standing, own.version));
            let look = found::Look { placed: &found::Placed::default(), rows: &[], releases: &app };
            let (mut table, _) = NotedApps::read(rig.fs.as_ref(), &app).corrected(|_| Vec::new(), &look);
            own.or_else(|| table.pop().map(|own| (own.standing, own.version)))
        };
        let current = Some((Standing::Current, Some("v1.0".into())));
        for (version, text) in [("v0.9", "one"), ("v1.0", "newer")] {
            place_release(rig, &origin, ("Leaf", version), "/skins/leaf.png", text);
        }
        assert_eq!(standing(), current);
        rig.undo_last();
        assert_eq!(standing(), Some((Standing::Outdated, None)), "{origin:?}");
        for text in ["newer", "newest"] {
            place_release(rig, &origin, ("Leaf", "v1.0"), "/skins/leaf.png", text);
        }
        rig.undo_last();
        assert_eq!(standing(), current, "{origin:?}: installed twice");
    }
}

#[test]
fn a_program_one_step_back_is_outdated_though_its_scan_looks_newest() {
    let shop = shop("back-scanned");
    let (rig, app) = (&shop.rig, vec![release("Leaf", &[], &["%3DSX%/leaf.3dsx"])]);
    let rows = installed(&[], &["/3ds/leaf.3dsx"], &[]);
    let standing = || {
        let own = seen(&shop, app.clone(), &rows, &rig.store.noted().unwrap().installed, &[]).remove(0);
        (own.standing, own.version, own.is_noted)
    };
    for (version, text) in [("v0.9", "one"), ("v1.0", "newer")] {
        place_release(rig, &StoreId::of(LINK).origin(), ("Leaf", version), "/3ds/leaf.3dsx", text);
    }
    assert_eq!(standing(), (Standing::Current, Some("v1.0".into()), true));
    rig.undo_last();
    assert_eq!(standing(), (Standing::Outdated, None, true));
}

#[test]
fn files_of_a_stopped_run_are_no_app() {
    let shop = shop("stopped");
    shop.rig.put("skins/leaf.png", "x");
    let app = || vec![release("Leaf", &[], &["/skins/leaf.png"])];
    let placed = |is_replacing: bool| {
        let mut placed = Placed::default();
        placed.add_file("/skins/leaf.png", is_replacing, look(shop.rig.fs.as_ref(), "/skins/leaf.png"));
        placed
    };
    let origin = || StoreId::of(LINK).origin();
    let stopped = |is_replacing| Installed {
        is_unfinished: true,
        ..run(origin(), "Leaf", "v1.0", "2026-05-01", placed(is_replacing))
    };
    assert_eq!(seen(&shop, app(), &[], &[stopped(false)], &[]), []);
    // It was there before, or an earlier run ended.
    assert_eq!(seen(&shop, app(), &[], &[stopped(true)], &[]).len(), 1);
    let ended = run(origin(), "Leaf", "v1.0", "2026-05-01", placed(false));
    assert!(seen(&shop, app(), &[], &[ended, stopped(false)], &[])[0].is_noted);
}

#[test]
fn files_of_a_stopped_reinstall_are_no_app_once_the_first_ones_are_gone() {
    let shop = shop("stopped-again");
    let rig = &shop.rig;
    let origin = StoreId::of(LINK).origin();
    let steps = [
        ("downloadFile", &["file", "https://example.com/a", "output", "/skins/leaf.png"][..]),
        ("promptMessage", &["message", "Go on?", "count", "0"]),
        ("mkdir", &["directory", "/skins/more"]),
    ];
    let start = |text: &str| {
        rig.serve("/a", text.as_bytes());
        let follow = rig.start(Order { origin: origin.clone(), ..order("Leaf", "a", &steps) });
        question(&follow);
        follow
    };
    let found = || {
        let Noted { installed, unfinished } = rig.store.noted().unwrap();
        let runs = (installed.len(), unfinished.len());
        let notes = [installed, unfinished].concat();
        (runs, seen(&shop, vec![release("Leaf", &[], &["/skins/leaf.png"])], &[], &notes, &[]).len())
    };
    let follow = start("one");
    answer(&follow, true);
    rig.end(&follow).unwrap();
    assert_eq!(found(), ((1, 0), 1));
    rig.fs.remove_file("/skins/leaf.png").unwrap();
    assert_eq!(found(), ((1, 0), 0));
    let follow = start("another");
    follow.cancel();
    assert_eq!(rig.end(&follow), Err(Fault::cancelled()));
    assert_eq!(rig.card(), ["skins/leaf.png=another", "skins/more/"]);
    assert_eq!(found(), ((1, 1), 0));
}

#[test]
fn a_note_and_the_scan_prove_an_app_together() {
    let shop = shop("proofs");
    ["skins/leaf.png", "3ds/leaf.3dsx"].iter().for_each(|path| shop.rig.put(path, "x"));
    let mut placed = Placed::default();
    for path in ["/skins/leaf.png", "/3ds/leaf.3dsx"] {
        placed.add_file(path, false, look(shop.rig.fs.as_ref(), path));
    }
    let note = run(StoreId::of(LINK).origin(), "Leaf", "v1.0", "2026-05-01", placed);
    let notes = Noted { installed: vec![note], unfinished: Vec::new() };
    let here = Here::of(&installed(&[(PADDLE, 0)], &["/3ds/leaf.3dsx"], &[]), &NotedApps::default());
    let console = Console { fs: shop.rig.fs.as_ref(), here: &here, notes: &notes, signed: &[] };
    let job = shop.rig.state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
    let apps = kept(&shop, vec![release("Leaf", &[], &["/skins/leaf.png", "%3DSX%/leaf.3dsx"])], |_| Vec::new());
    let found = owned(&shop.sources, StoreId::of(LINK), &apps, &console, &job.transfer).remove(0).found;
    // The program leads, as the note names it.
    assert_eq!(found.proofs, [Proof::Scanned("/3ds/leaf.3dsx".into()), Proof::Path("/skins/leaf.png".into())]);
}
