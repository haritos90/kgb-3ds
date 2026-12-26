//! What a run asks about files and titles of others.

use super::*;
use crate::platform::{Media, Title, Titles};
use crate::state::Reach;
use crate::store::follow::{Changed, Held, MOST_LISTED, Replaced, Theirs};
use crate::store::note::Holder;
use crate::store::tests::{Line, question, size_undo};
use crate::time::DAY_SECONDS;
use crate::title_id;
use crate::version::Version;

mod agreed;
mod parts;

const GOOD: &str = "/apps/good.3dsx";
const FETCH: Line<'static> = ("downloadFile", &["file", "https://example.com/new", "output", GOOD]);
const PACKAGE: [Line<'static>; 3] = [
    ("downloadFile", &["file", "https://example.com/a.cia", "output", "/a.cia"]),
    ("installCia", &["file", "/a.cia"]),
    ("deleteFile", &["file", "/a.cia"]),
];
/// Title versions, an older one first.
const OLD: u16 = 0x0400;
const NEW: u16 = 0x0800;

fn store(name: &str) -> Origin {
    Origin::Added(name.into())
}

/// `steps` as the app `Nice` of an added store.
fn nice(steps: &[Line<'_>]) -> Order {
    Order { origin: store("1"), ..order("Nice", "a", steps) }
}

/// Runs `steps` as `origin`'s app `Good`, before any other app.
fn good(rig: &Rig, origin: &Origin, steps: &[Line<'_>]) {
    rig.end(&rig.start(Order { origin: origin.clone(), ..order("Good", "a", steps) })).unwrap();
}

fn held(origin: &Origin, path: &str) -> Held {
    Held { path: path.into(), holder: Some(Holder { origin: origin.clone(), app: "Good".into() }), is_lost: false }
}

fn theirs(files: &[Held], is_replaced: bool) -> Ask {
    let placed = files.iter().filter(|file| file.holder.is_some()).count();
    Ask::Theirs(Theirs { first: files.to_vec(), count: files.len(), placed, lost: 0, has_undo: true, is_replaced })
}

fn package(version: u16) -> Vec<u8> {
    let mut bytes = test_cia(TITLE);
    bytes[0x221C..0x221E].copy_from_slice(&version.to_be_bytes());
    bytes
}

fn version(rig: &Rig) -> Option<u16> {
    rig.system.installed_version(TITLE, Media::Sd)
}

/// What removing `Good` or `Nice` would name.
fn told(rig: &Rig, origin: &Origin, app: &str) -> Removal {
    Removal::noted(rig.fs.as_ref(), rig.system.as_ref(), &rig.store.noted().unwrap(), origin, app).unwrap()
}

#[test]
fn a_package_asks_before_it_replaces_a_title_its_app_did_not_install() {
    for (at, holder) in [None, Some(Origin::Table), Some(store("2"))].into_iter().enumerate() {
        for (from, to) in [(OLD, NEW), (NEW, OLD), (OLD, OLD)] {
            let rig = rig(&format!("title-asked-{at}"));
            if let Some(origin) = &holder {
                rig.serve("/a.cia", &package(from));
                good(&rig, origin, &PACKAGE);
            } else {
                let title = Title { id: TITLE, media: Some(Media::Sd), version: from, ..Title::default() };
                rig.system.add_title(Title { name: "Lantern Bay".into(), ..title });
            }
            let before = rig.store.noted().unwrap();
            rig.serve("/a.cia", &package(to));
            let ask = Replaced {
                title: TITLE,
                name: holder.is_none().then(|| "Lantern Bay".into()),
                installed: Version::of_title(from),
                package: Version::of_title(to),
                holder: holder.as_ref().and_then(|origin| held(origin, "").holder),
            };
            assert_eq!(ask.is_older(), to < from);
            let follow = rig.start(nice(&PACKAGE));
            assert_eq!(answer(&follow, false), Ask::Title(ask.clone()));
            assert_eq!((rig.end(&follow), version(&rig)), (Err(Fault::cancelled()), Some(from)));
            assert_eq!((rig.store.noted().unwrap(), rig.card().len()), (before, 0));
            let follow = rig.start(nice(&PACKAGE));
            assert_eq!(answer(&follow, true), Ask::Title(ask));
            assert_eq!((rig.end(&follow), version(&rig)), (Ok(()), Some(to)));
            assert_eq!(told(&rig, &store("1"), "Nice").titles, [TITLE]);
            let noted = rig.store.noted().unwrap().installed;
            assert_eq!(noted.len(), 1, "the older claim has ended: {noted:?}");
        }
    }
}

#[test]
fn a_title_is_asked_about_only_while_another_installed_it() {
    let rig = rig("title-own");
    rig.serve("/a.cia", &package(OLD));
    // Not installed yet; then its own, twice in one run.
    let twice: Vec<Line<'_>> = PACKAGE.into_iter().chain(PACKAGE).collect();
    for _ in 0..2 {
        rig.end(&rig.start(nice(&twice))).unwrap();
    }
    // The table gives it to another app; no name does.
    let follow = rig.start(Order { ids: vec![TITLE], ..order("Good", "a", &PACKAGE) });
    assert!(matches!(answer(&follow, true), Ask::Title(_)));
    rig.end(&follow).unwrap();
    assert_eq!(told(&rig, &Origin::Table, "Good").titles, [TITLE]);
    let follow = rig.start(nice(&twice));
    assert!(matches!(answer(&follow, true), Ask::Title(_)));
    assert_eq!((rig.end(&follow), told(&rig, &Origin::Table, "Good").titles.len()), (Ok(()), 0));
}

#[test]
fn a_signed_package_asks_over_a_strange_or_newer_title() {
    let (table, noted) = (vec![TITLE], || vec![]);
    // IDs, whether noted, versions, whether told, whether asked.
    let cases = [
        ("strange", noted(), false, OLD, NEW, false, true),
        ("listed", table.clone(), false, OLD, NEW, false, false),
        ("listed-older", table.clone(), false, NEW, OLD, false, true),
        ("listed-told", table.clone(), false, NEW, OLD, true, false),
        ("listed-other", table.clone(), false, OLD, NEW, false, true),
        ("listed-other-told", table.clone(), false, NEW, OLD, true, true),
        ("listed-unnamed", table.clone(), false, OLD, NEW, false, true),
        ("listed-akin", table, false, OLD, NEW, false, true),
        ("noted", noted(), true, OLD, NEW, false, false),
        ("noted-again", noted(), true, OLD, OLD, false, false),
        ("noted-older", noted(), true, NEW, OLD, false, true),
        ("noted-told", noted(), true, NEW, OLD, true, false),
    ];
    for (test, ids, is_noted, from, to, is_step_back, is_asked) in cases {
        let rig = rig(&format!("signed-title-{test}"));
        rig.serve("/a.cia", &package(from));
        if is_noted {
            good(&rig, &Origin::Table, &PACKAGE);
        } else {
            let name = match test {
                "listed-unnamed" => "",
                "listed-other" | "listed-other-told" => "Lantern Bay",
                _ => "Good 3DS",
            };
            let title = Title { id: TITLE, media: Some(Media::Sd), version: from, ..Title::default() };
            rig.system.add_title(Title { name: name.into(), ..title });
        }
        rig.serve("/a.cia", &package(to));
        // Its sheet may show it as an akin app's.
        let titles = if test == "listed-akin" { Vec::new() } else { ids.clone() };
        let start = || {
            let known = Order { ids: ids.clone(), titles: titles.clone(), ..order("Good", "a", &PACKAGE) };
            rig.start(Order { is_step_back, ..known })
        };
        if is_asked {
            let follow = start();
            let Ask::Title(asked) = answer(&follow, false) else { panic!("{test}: another question") };
            assert_eq!((asked.title, asked.is_older(), asked.holder), (TITLE, to < from, None), "{test}");
            assert_eq!((rig.end(&follow), version(&rig)), (Err(Fault::cancelled()), Some(from)), "{test}");
        }
        let follow = start();
        if is_asked {
            answer(&follow, true);
        }
        assert_eq!((rig.end(&follow), version(&rig)), (Ok(()), Some(to)), "{test}");
    }
}

#[test]
fn a_title_replaced_since_the_apps_own_run_is_asked_about() {
    let content =
        "Nintendo 3DS/0123456789abcdef0123456789abcdef/00000000000000000000000000000000/title/00040000/00099900";
    // Days since the run, its name, whether known.
    let cases = [
        (0, "Good Fork", false, false),
        (3, "Good Fork", false, true),
        (3, "Good Fork", true, false),
        (3, "Lantern Bay", true, true),
    ];
    for (later, name, is_known, is_asked) in cases {
        let rig = rig(&format!("replaced-title-{later}-{is_known}-{is_asked}"));
        rig.serve("/a.cia", &package(OLD));
        good(&rig, &Origin::Table, &PACKAGE);
        let when = rig.store.noted().unwrap().installed[0].when;
        rig.system.delete_title(TITLE, Media::Sd).unwrap();
        let title = Title { id: TITLE, media: Some(Media::Sd), version: OLD, ..Title::default() };
        rig.system.add_title(Title { name: name.into(), ..title });
        let content = format!("{content}/content/00000000.tmd");
        rig.put(&content, "");
        let file = std::fs::File::options().write(true).open(rig.root.join(content)).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(when + later * DAY_SECONDS)).unwrap();
        rig.serve("/a.cia", &package(NEW));
        let titles = if is_known { vec![TITLE] } else { Vec::new() };
        let follow = rig.start(Order { ids: vec![TITLE], titles, ..order("Good", "a", &PACKAGE) });
        if is_asked {
            let Ask::Title(asked) = answer(&follow, true) else { panic!("another question") };
            assert_eq!((asked.title, asked.name.as_deref()), (TITLE, Some(name)));
        }
        assert_eq!((rig.end(&follow), version(&rig)), (Ok(()), Some(NEW)), "{later} {name}");
    }
}

#[test]
fn undo_makes_no_room_for_a_package_not_let_in() {
    let space = Space { free: 0, total: 1 << 30 };
    let rig = rig_with("title-room", HostSystem::default(), Some(space), Box::new(|_| None));
    rig.system.add_title(Title { id: TITLE, media: Some(Media::Sd), ..Title::default() });
    rig.put("a.cia", "");
    std::fs::write(rig.root.join("a.cia"), package(NEW)).unwrap();
    let install = |is_yes: bool| {
        let follow = rig.start(nice(&[PACKAGE[1]]));
        answer(&follow, is_yes);
        rig.end(&follow).unwrap_err().failure
    };
    // No room is a reason only after the answer.
    assert_eq!((install(false), install(true)), (Failure::Cancelled, Failure::SdFull));
}

#[test]
fn a_script_asks_before_it_changes_another_stores_file() {
    let steps: [(&str, &[Line<'_>], &[&str]); 7] = [
        ("covers", &[FETCH], &["apps/good.3dsx=new"]),
        (
            "unpacks",
            &[ARCHIVE, ("extractFile", &["file", "/a.zip", "input", "", "output", "/"])],
            &["apps/good.3dsx=zip"],
        ),
        ("deletes", &[("deleteFile", &["file", GOOD])], &[]),
        ("moves", &[("move", &["old", GOOD, "new", "/other"])], &["other=good"]),
        ("moves-onto", &[("move", &["old", "/mine", "new", GOOD])], &["apps/good.3dsx=mine"]),
        ("moves-folder", &[("move", &["old", "/apps", "new", "/more"])], &["more/good.3dsx=good"]),
        ("removes-folder", &[("rmdir", &["directory", "/apps"])], &[]),
    ];
    for (test, steps, after) in steps {
        for (origin, megabytes) in [(Origin::Table, 0), (Origin::Table, 64), (store("2"), 64)] {
            let rig = rig(&format!("theirs-{test}"));
            size_undo(&rig, megabytes);
            rig.serve("/new", b"good");
            good(&rig, &origin, &[FETCH]);
            rig.put("mine", "mine");
            rig.serve("/new", b"new");
            rig.serve("/a.zip", &zip(&[("apps/good.3dsx", b"zip")]));
            let (before, noted) = (rig.card(), rig.store.noted().unwrap().installed);
            for is_yes in [false, true] {
                let follow = rig.start(nice(steps));
                if test == "removes-folder" {
                    assert_eq!(answer(&follow, true), Ask::Remove(listed(&["/apps"])));
                }
                let Ask::Theirs(asked) = answer(&follow, is_yes) else { panic!("{test}") };
                // Undo off: one question tells of the loss too.
                let is_lost = megabytes == 0 && !matches!(test, "moves" | "moves-folder");
                assert_eq!((asked.count, asked.placed, asked.lost), (1, 1, usize::from(is_lost)), "{test}");
                assert_eq!(asked.has_undo, megabytes > 0, "{test}: undo promised only while it is on");
                let is_replaced = matches!(test, "covers" | "unpacks" | "moves-onto");
                assert_eq!((asked.is_replaced, asked.first[0].is_lost), (is_replaced, is_lost), "{test}");
                assert!(paths::is_same(&asked.first[0].path, GOOD), "{asked:?}");
                assert_eq!(asked.first[0].holder, held(&origin, "").holder, "{test}");
                if is_yes {
                    // A folder may hold more than was told.
                    if is_lost && test == "removes-folder" {
                        assert_eq!(answer(&follow, true), Ask::Lost(listed(&["/apps"])));
                    }
                    assert_eq!(rig.end(&follow), Ok(()), "{test}");
                } else {
                    assert_eq!(rig.end(&follow), Err(Fault::cancelled()), "{test}");
                    // What it downloaded itself may stay, as ever.
                    let card: Vec<String> = rig.card().into_iter().filter(|file| !file.starts_with("a.zip=")).collect();
                    assert_eq!((card, rig.store.noted().unwrap().installed), (before.clone(), noted.clone()), "{test}");
                }
            }
            let card = rig.card();
            assert!(after.iter().all(|file| card.iter().any(|there| there == file)), "{test}: {card:?}");
            assert_eq!(told(&rig, &origin, "Good").files, [], "{test}: none of it is its own now");
        }
    }
}

#[test]
fn a_signed_script_asks_nothing_and_takes_over_what_it_places() {
    let rig = rig("theirs-signed");
    rig.serve("/new", b"good");
    rig.end(&rig.start(nice(&[FETCH]))).unwrap();
    good(&rig, &Origin::Table, &[FETCH]);
    assert_eq!(told(&rig, &store("1"), "Nice").files, []);
    assert_eq!(leaving(&told(&rig, &Origin::Table, "Good")), [(GOOD, true)]);
    // Its own files, and those of its store's other apps.
    for app in ["Good", "Better"] {
        rig.end(&rig.start_unnamed(order(app, "a", &[FETCH]))).unwrap();
    }
}

#[test]
fn an_archive_over_unnamed_files_asks_once_before_it_lands() {
    let rig = rig("theirs-unnamed");
    rig.serve("/new", b"good");
    good(&rig, &Origin::Table, &[FETCH]);
    rig.end(&rig.start(nice(&[("downloadFile", &["file", "https://example.com/new", "output", "/s/nice"])]))).unwrap();
    for path in ["s/mine", "s/named", "t/mine"] {
        rig.put(path, "mine");
    }
    let paths = ["s/mine", "s/named", "s/nice", "s/new", "t/mine", "apps/good.3dsx"];
    rig.serve("/a.zip", &zip(&paths.map(|path| (path, &b"new"[..]))));
    let [first, second, third] = [["^s/", "/s/"], ["^t/", "/t/"], ["^apps/", "/apps/"]]
        .map(|[input, output]| ["file", "/a.zip", "input", input, "output", output]);
    let steps = [ARCHIVE, extract(&first), extract(&second), extract(&third), DELETE_ARCHIVE];
    let start = || rig.start_unnamed(Order { gone: vec!["/s/named".into()], ..order("Sample", "a", &steps) });
    let held = |path: &str, holder| Held { path: path.into(), holder, is_lost: false };
    let nice = Holder { origin: store("1"), app: "Nice".into() };
    // One file of each kind of holder leads the list.
    let asked = theirs(&[held("/s/mine", None), held("/s/nice", Some(nice)), held("/t/mine", None)], true);
    let (before, follow) = (rig.card(), start());
    assert_eq!(answer(&follow, false), asked);
    assert_eq!((rig.end(&follow), rig.card()), (Err(Fault::cancelled()), before));
    let follow = start();
    assert_eq!(answer(&follow, true), asked);
    assert_eq!(rig.end(&follow), Ok(()));
    let undone = rig.undone().concat();
    assert!(["/s/mine", "/s/named", "/t/mine"].iter().all(|path| undone.iter().any(|own| own == path)), "{undone:?}");
    // Now they are its own.
    rig.end(&rig.start_unnamed(order("Sample", "a", &steps))).unwrap();
}

#[test]
fn a_removal_after_a_yes_takes_the_bytes_of_its_own_app_alone() {
    let rig = rig("theirs-removed");
    rig.serve("/new", b"good");
    good(&rig, &Origin::Table, &[FETCH, ("downloadFile", &["file", "https://example.com/new", "output", "/apps/b"])]);
    rig.serve("/new", b"new");
    let follow = rig.start(nice(&[FETCH]));
    answer(&follow, true);
    rig.end(&follow).unwrap();
    let signed = told(&rig, &Origin::Table, "Good");
    assert_eq!(leaving(&signed), [("/apps/b", false)]);
    assert_eq!(leaving(&told(&rig, &store("1"), "Nice")), [(GOOD, true)]);
    rig.store.remove(&signed, Reach::Anywhere, false).unwrap();
    assert_eq!(rig.card(), ["apps/good.3dsx=new"]);
}

#[test]
fn one_question_names_what_the_whole_script_would_change() {
    let rig = rig("theirs-once");
    let paths = ["/apps/a", "/apps/b", "/apps/d/c", "/apps/e", GOOD];
    rig.serve("/new", b"good");
    let fetch = paths.map(|path| ["file", "https://example.com/new", "output", path]);
    let fetch: Vec<Line<'_>> = fetch.iter().map(|fields| ("downloadFile", &fields[..])).collect();
    good(&rig, &Origin::Table, &fetch);
    rig.serve("/a.zip", &zip(&[("a", b"zip"), ("e", b"zip")]));
    let steps: [Line<'_>; 7] = [
        ("deleteFile", &["file", "/apps/a"]),
        ("move", &["old", "/apps/d", "new", "/d"]),
        ("deleteFile", &["file", "/d/c"]),
        fetch[1],
        ARCHIVE,
        ("extractFile", &["file", "/a.zip", "input", "", "output", "/apps/"]),
        DELETE_ARCHIVE,
    ];
    let follow = rig.start(nice(&steps));
    let files = ["/apps/a", "/apps/b", "/apps/d/c"].map(|path| held(&Origin::Table, path));
    assert_eq!(answer(&follow, true), theirs(&files, false));
    // Only the archive itself tells of this one.
    assert_eq!(answer(&follow, true), theirs(&[held(&Origin::Table, "/apps/e")], true));
    assert_eq!(rig.end(&follow), Ok(()));
    assert_eq!(leaving(&told(&rig, &Origin::Table, "Good")), [(GOOD, false)]);
}

#[test]
fn a_long_list_names_every_app_first_and_counts_the_rest() {
    let rig = rig("theirs-many");
    let names: Vec<String> = (0..=MOST_LISTED).map(|at| format!("apps/{at:03}")).collect();
    let members: Vec<(&str, &[u8])> = names.iter().map(|name| (name.as_str(), &b"x"[..])).collect();
    let unpack = extract(&["file", "/a.zip", "input", "", "output", "/"]);
    rig.serve("/a.zip", &zip(&members));
    good(&rig, &Origin::Table, &[ARCHIVE, unpack, DELETE_ARCHIVE]);
    rig.serve("/new", b"x");
    rig.end(&rig.start(Order { origin: store("2"), ..order("Last", "a", &[FETCH]) })).unwrap();
    let steps = [("rmdir", &["directory", "/apps"][..])];
    let follow = rig.start(nice(&steps));
    answer(&follow, true);
    let Ask::Theirs(asked) = answer(&follow, false) else { panic!() };
    assert_eq!((asked.first.len(), asked.count), (MOST_LISTED, names.len() + 1));
    assert_eq!((asked.first[0].path.as_str(), asked.first[1].path.as_str()), ("/apps/000", GOOD));
    assert_eq!(asked.first[1].holder, Some(Holder { origin: store("2"), app: "Last".into() }));
    assert_eq!((rig.end(&follow), rig.card().len()), (Err(Fault::cancelled()), names.len() + 1));
}

#[test]
fn a_cancel_or_a_cut_while_it_asks_changes_nothing() {
    for (test, steps) in [("title", &PACKAGE[..]), ("file", &[FETCH][..])] {
        let rig = rig(&format!("asked-and-cancelled-{test}"));
        rig.serve("/new", b"good");
        rig.serve("/a.cia", &package(OLD));
        good(&rig, &Origin::Table, &[&[FETCH], &PACKAGE[..]].concat());
        rig.serve("/new", b"new");
        rig.serve("/a.cia", &package(NEW));
        let (card, noted) = (rig.card(), rig.store.noted().unwrap());
        let follow = rig.start(nice(steps));
        question(&follow);
        // The card a cut leaves: another start reads it so.
        let left = Notes::default().read(rig.fs.as_ref(), &rig.state).unwrap();
        assert_eq!((rig.card(), &left, version(&rig)), (card.clone(), &noted, Some(OLD)), "{test}");
        follow.cancel();
        assert_eq!(rig.end(&follow), Err(Fault::cancelled()), "{test}");
        assert_eq!((rig.card(), rig.store.noted().unwrap(), version(&rig)), (card, noted, Some(OLD)), "{test}");
        assert_eq!((rig.aside().len(), rig.undone().len()), (0, 0), "{test}");
    }
}

#[test]
fn a_cut_while_files_land_leaves_each_file_to_its_app() {
    // The note once the first of two files landed.
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/store-unit/theirs-cut");
    let seen = Arc::new(std::sync::Mutex::new(None));
    let last = seen.clone();
    let at = move |op: Op<'_>| {
        if matches!(op, Op::Rename(_, "/apps/b")) {
            let has_landed = std::fs::read(root.join("apps/a")).is_ok_and(|text| text == b"new");
            let note = std::fs::read(root.join(&STORE_FILE[1..])).ok();
            *last.lock().unwrap() = note.filter(|_| has_landed);
        }
        None
    };
    let rig = rig_at("theirs-cut", Box::new(at));
    let unpack = extract(&["file", "/a.zip", "input", "", "output", "/"]);
    rig.serve("/a.zip", &zip(&[("apps/a", b"good"), ("apps/b", b"good"), ("apps/c", b"good")]));
    good(&rig, &Origin::Table, &[ARCHIVE, unpack, DELETE_ARCHIVE]);
    rig.serve("/a.zip", &zip(&[("apps/a", b"new"), ("apps/b", b"new")]));
    let follow = rig.start(nice(&[ARCHIVE, unpack, DELETE_ARCHIVE]));
    answer(&follow, true);
    rig.end(&follow).unwrap();
    let note = seen.lock().unwrap().take().unwrap();
    crate::card::write_whole(rig.fs.as_ref(), STORE_FILE, &note).unwrap();
    let left = || {
        let [good, nice] = [told(&rig, &Origin::Table, "Good"), told(&rig, &store("1"), "Nice")];
        [good, nice].map(|told| leaving(&told).into_iter().map(|(path, _)| path.to_string()).collect::<Vec<_>>())
    };
    assert_eq!(left(), [vec!["/apps/c"], vec!["/apps/a", "/apps/b"]]);
    // As if the cut had come before the first landed.
    let entry = undo::entries(rig.fs.as_ref(), &rig.state).unwrap().last().unwrap().id;
    undo::restore(rig.fs.as_ref(), &rig.state, entry).unwrap();
    assert_eq!(left(), [vec!["/apps/a", "/apps/b", "/apps/c"], vec![]]);
}

#[test]
fn an_added_app_asks_about_a_file_in_its_folder_that_its_note_does_not_list() {
    let fetch = |to: &'static str| ("downloadFile", ["file", "https://example.com/new", "output", to]);
    let steps = [fetch("/roms/listed.gba"), fetch("/roms/mine.gba")];
    let steps: Vec<Line<'_>> = steps.iter().map(|(kind, fields)| (*kind, &fields[..])).collect();
    for (test, origin, mark) in [("added", store("1"), "@1"), ("signed", Origin::Table, "")] {
        let rig = rig(&format!("counted-{test}"));
        rig.serve("/new", b"new");
        ["roms/listed.gba", "roms/mine.gba"].iter().for_each(|path| rig.put(path, "mine"));
        // A shortened note, with one of its files listed.
        let listed = rig.line("/roms/listed.gba");
        rig.put(&STORE_FILE[1..], &format!("run\t{mark}\tNice\ta\tv1\t2026-05-01\t1\n/\t/roms\n{listed}#\t3\n"));
        let noted = rig.store.noted().unwrap();
        assert!(
            noted.installed[0].placed.lists("/roms/listed.gba") && noted.installed[0].placed.holds("/roms/mine.gba")
        );
        let start = || rig.start_unnamed(Order { origin: origin.clone(), ..order("Nice", "a", &steps) });
        if origin.is_signed() {
            rig.end(&start()).unwrap();
        } else {
            let mine = Held { path: "/roms/mine.gba".into(), holder: None, is_lost: false };
            let follow = start();
            assert_eq!(answer(&follow, false), theirs(std::slice::from_ref(&mine), true));
            assert_eq!(rig.end(&follow), Err(Fault::cancelled()));
            assert_eq!(std::fs::read(rig.root.join("roms/mine.gba")).unwrap(), b"mine");
            let follow = start();
            assert_eq!(answer(&follow, true), theirs(&[mine], true));
            rig.end(&follow).unwrap();
        }
        assert_eq!(rig.card(), ["roms/listed.gba=new", "roms/mine.gba=new"], "{test}");
    }
}
