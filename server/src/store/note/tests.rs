#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use std::fmt::Write;

use super::*;
use crate::time::DAY_SECONDS;
use crate::undo::Seen;

const SEEN: Seen = Seen { size: 7, mtime: Some(1_700_000_000) };

fn run(app: &str, script: &str, files: &[&str]) -> Installed {
    let mut placed = Placed::default();
    files.iter().for_each(|file| placed.add_file(file, false, SEEN));
    let (version, released) = ("v1\t2".into(), "2026-05-01".into());
    let (app, script) = (app.into(), script.into());
    Installed { app, script, version, released, when: 7, placed, ..Installed::default() }
}

#[test]
fn runs_read_back_as_written() {
    let mut one = run("One\\ \n", "a.zip", &["/a", "/B/c"]);
    one.placed.add_file("/old", true, Seen { mtime: None, ..SEEN });
    one.placed.announce_file("/a", false, Seen { size: 9, ..SEEN });
    let earlier = Some(Seen { size: 9, ..SEEN });
    one.placed.files.find_mut("/b/c").unwrap().earlier = earlier;
    one.placed.add_file("/d", false, SEEN);
    let again = one.placed.files.find_mut("/d").unwrap();
    (again.earlier, again.is_reinstalled) = (earlier, true);
    one.placed.add_folder("/B");
    one.placed.add_title(0x0004_0000_0009_9900);
    let whole = Stamp { number: Some(16), installed: SEEN.mtime, came: Came::Landed };
    one.placed.land_title(1, whole);
    one.placed.land_title(2, Stamp { installed: None, ..whole });
    one.placed.land_title(3, Stamp { number: None, ..whole });
    one.placed.land_title(4, Stamp { came: Came::Late, ..whole });
    one.placed.land_title(5, Stamp { came: Came::Stayed, ..whole });
    one.placed.land_title(6, Stamp { came: Came::Stayed, ..Stamp::default() });
    one.placed.land_title(7, Stamp { came: Came::Found, ..whole });
    one.placed.unlisted = 3;
    let two = Installed { origin: Origin::Added("a@\tb".into()), ..run("Two", "b", &[]) };
    let mut three = Installed { origin: Origin::Added(String::new()), is_unfinished: true, ..run("Three", "c", &[]) };
    three.placed.moved("/from\there", "/to", false, false);
    let runs = vec![one, two, three];
    let text: String = runs.iter().map(Installed::text).collect();
    assert_eq!(parse(&text), runs);
    let lines = [
        "=\t0004000000099900\n",
        "=\t0000000000000001\t16/1700000000\n",
        "=\t0000000000000002\t16/\n",
        "=\t0000000000000003\t/1700000000\n",
        "=\t0000000000000004\t16/1700000000/late\n",
        "=\t0000000000000005\t16/1700000000/stayed\n",
        "=\t0000000000000006\t//stayed\n",
        "=\t0000000000000007\t16/1700000000/found\n",
        "*\t/old\t7/\n",
        "+\t/a\t7/1700000000\t9/1700000000\n",
        "+\t/B/c\t7/1700000000\t\t9/1700000000\n",
        "+\t/d\t7/1700000000\t\t9/1700000000\tsame\n",
    ];
    assert!(lines.iter().all(|line| text.contains(line)), "{text}");
}

#[test]
fn damaged_lines_are_passed_over() {
    let text = "+\t/stray\t1/2\nrun\t\tOne\ta\tv\td\t5\n+\t/a\t1/2\n+\t/b\\x\t1/2\nlater\tx\n=\tnone\n\
        +\t/bare\n+\t/sizeless\t/2\n+\t/timed\t1/x\nrun\t\tTwo\n+\t/c\t1/2\n\
        run\t\tThree\\x\ta\tv\td\t5\n+\t/d\t1/2\nrun\tstore\tFour\ta\tv\td\t5\n+\t/e\t1/2\n";
    let runs = parse(text);
    assert_eq!(runs.len(), 1);
    let files: Vec<&str> = runs[0].placed.files().map(|file| file.path.as_str()).collect();
    assert_eq!(files, ["/a"]);
}

#[test]
fn a_titles_line_may_hold_less_or_more_than_is_known() {
    let of = |cells: &str| {
        let runs = parse(&format!("run\t\tOne\ta\tv\td\t5\n=\t1{cells}\n"));
        runs[0].placed.titles.first().map(|(_, stamp)| (stamp.number, stamp.installed))
    };
    for (cells, told) in [
        ("", (None, None)),
        ("\t", (None, None)),
        ("\t16", (None, None)),
        ("\t70000/x", (None, None)),
        ("\t16/5\tlater", (Some(16), Some(5))),
    ] {
        assert_eq!(of(cells), Some(told), "{cells:?}");
    }
}

#[test]
fn what_was_read_of_a_title_must_match_and_the_rest_need_not() {
    let (number, installed) = (Some(16), Some(100));
    let is_of = |stamp: Stamp, now: Stamp| Mark { when: 90, stamp }.is_of(now);
    let whole = Stamp { number, installed, ..Stamp::default() };
    let (undated, unnumbered) = (Stamp { installed: None, ..whole }, Stamp { number: None, ..whole });
    let (renumbered, later) = (Stamp { number: Some(17), ..whole }, Stamp { installed: Some(160), ..whole });
    for (stamp, says) in [
        (whole, [true, false, false, false, false]),
        (Stamp { came: Came::Late, ..whole }, [true, false, false, false, false]),
        (Stamp { came: Came::Stayed, ..whole }, [true, false, false, false, false]),
        (Stamp { came: Came::Stayed, ..Stamp::default() }, [false; 5]),
        (Stamp { came: Came::Found, ..whole }, [false; 5]),
        (undated, [true, true, false, false, true]),
        (unnumbered, [true, false, true, true, false]),
        (Stamp::default(), [true, true, true, true, true]),
    ] {
        assert_eq!([whole, undated, unnumbered, renumbered, later].map(|now| is_of(stamp, now)), says, "{stamp:?}");
        assert_eq!(Mark { when: 90, stamp }.is_exact(), stamp == whole, "{stamp:?}");
    }
    // Without its time, the start of the run tells.
    let of_a_run_at = |when| Mark { when, stamp: undated }.is_of(whole);
    assert_eq!([96, 200].map(of_a_run_at), [true, false], "installed before it");
}

#[test]
fn a_title_is_whose_its_number_and_time_say() {
    const START: u64 = 1_000_000;
    let of = |number, installed| Stamp { number, installed, ..Stamp::default() };
    let whose = |stamp: Stamp, now: Stamp| Mark { when: START, stamp }.whose(now);
    let (own, later, before) = (START + 60, START + 120, START - 60);
    let whole = of(Some(16), Some(own));
    let stayed = |stamp| Stamp { came: Came::Stayed, ..stamp };
    let cases = [
        // Any other time is another copy's, an earlier one too.
        (whole, whole, Whose::Own),
        (whole, of(Some(16), Some(later)), Whose::Another),
        (whole, of(Some(16), Some(before)), Whose::Another),
        (whole, of(Some(17), Some(before)), Whose::Another),
        (whole, of(Some(17), None), Whose::Another),
        (whole, of(Some(16), None), Whose::Before),
        // Only without a time does the start decide.
        (of(Some(16), None), whole, Whose::Own),
        (of(Some(16), None), of(Some(16), Some(before)), Whose::Before),
        (of(Some(16), None), of(Some(17), Some(before)), Whose::Another),
        (Stamp::default(), of(Some(17), Some(before)), Whose::Before),
        (Stamp::default(), of(Some(17), Some(START + 2 * DAY_SECONDS)), Whose::Another),
        // One that stayed is known by both, whatever the clock.
        (stayed(whole), whole, Whose::Before),
        (stayed(whole), of(Some(16), Some(before)), Whose::Another),
        (stayed(whole), of(Some(17), Some(own)), Whose::Another),
        (stayed(Stamp::default()), of(Some(16), Some(before)), Whose::Before),
        (stayed(Stamp::default()), whole, Whose::Another),
        (Stamp { came: Came::Found, ..whole }, whole, Whose::Before),
        (Stamp { came: Came::Found, ..whole }, of(Some(16), Some(later)), Whose::Another),
    ];
    for (stamp, now, says) in cases {
        assert_eq!(whose(stamp, now), says, "{stamp:?} {now:?}");
    }
}

#[test]
fn a_titles_look_stays_beside_the_release_it_came_with() {
    let (fs, state, notes) = bench("note-title-look");
    let of = |number| Stamp { number: Some(number), installed: SEEN.mtime, ..Stamp::default() };
    let (old, new) = (of(16), of(32));
    let after = |version: &str, landed: Option<Stamp>| {
        let mut run = Installed { version: version.into(), ..run("Good", "a", &["/a"]) };
        landed.into_iter().for_each(|stamp| run.placed.land_title(1, stamp));
        notes.add(&fs, &state, run).unwrap();
        notes.read(&fs, &state).unwrap().installed[0].placed.titles.clone()
    };
    assert_eq!(after("1", Some(old)), [(1, old)]);
    assert_eq!(after("1", None), [(1, old)], "the release's script left it out this time");
    assert_eq!(after("1", Some(new)), [(1, new)]);
    assert_eq!(after("1", Some(Stamp::default())), [(1, Stamp::default())], "it could not be read");
    assert_eq!(after("1", Some(new)), [(1, new)]);
    let stayed = Stamp { came: Came::Stayed, ..new };
    assert_eq!(after("2", None), [(1, stayed)]);
    assert_eq!(after("2", None), [(1, stayed)], "nor is it the newest one's the second time");
    assert_eq!(after("3", None), [(1, stayed)]);
    assert_eq!(after("3", Some(old)), [(1, old)]);
    let found = Stamp { came: Came::Found, ..old };
    assert_eq!(after("3", Some(found)), [(1, found)]);
    assert_eq!(after("4", None), [(1, found)], "another's never becomes the app's");
}

#[test]
fn a_file_is_new_until_it_covers_a_foreign_one() {
    let mut placed = Placed::default();
    placed.add_file("/a", false, SEEN);
    placed.add_file("/A", true, SEEN);
    assert!(placed.is_new("/a") && placed.files().count() == 1, "its own file is none of the card's");
    placed.add_file("/b", true, SEEN);
    placed.add_file("/b", true, SEEN);
    assert!(!placed.is_new("/b"));
}

#[test]
fn renames_and_deletes_are_followed() {
    let mut placed = Placed::default();
    for path in ["/s/a", "/s/d/b", "/sample"] {
        placed.add_file(path, false, SEEN);
    }
    placed.add_folder("/s");
    placed.moved("/s/a", "/t/a", true, false);
    placed.moved("/s", "/u", false, true);
    let files: Vec<(&str, bool)> = placed.files().map(|file| (file.path.as_str(), file.is_replaced)).collect();
    assert_eq!(files, [("/sample", false), ("/t/a", true), ("/u/d/b", false)]);
    assert_eq!(placed.folders().collect::<Vec<_>>(), ["/u"]);
    placed.forget("/U");
    assert_eq!((placed.files().count(), placed.folders().count()), (2, 0));
}

#[test]
fn what_was_moved_is_followed_to_where_it_stands() {
    let mut placed = Placed::default();
    placed.add_file("/own", false, SEEN);
    let told =
        |placed: &Placed| placed.moves().iter().map(|one| format!("{} {}", one.from, one.to)).collect::<Vec<_>>();
    placed.moved("/roms/a", "/x/a", false, false);
    placed.moved("/save", "/x/save", true, false);
    placed.moved("/x", "/y", false, true);
    assert_eq!(told(&placed), ["/roms/a /y/a", "/save /y/save", "/x /y"]);
    // Put back, covered and deleted: nothing to tell.
    placed.moved("/Y/a", "/roms/A", false, false);
    placed.add_file("/y/save", true, SEEN);
    assert_eq!(told(&placed), ["/x /y"]);
    placed.forget("/y");
    assert_eq!((told(&placed).len(), placed.files().count()), (0, 1));
}

#[test]
fn an_update_remembers_files_that_were_not_listed() {
    let (fs, ..) = bench("note-counted");
    fs.mkdir("/D").unwrap();
    let mut older = run("One", "a", &[]);
    (older.placed.unlisted, older.placed.folders) = (5, [("/d".into(), "/D".into())].into());
    let after = |paths: &[&str]| merged(vec![older.clone()], run("One", "a", paths), &fs).remove(0).placed;
    let small = after(&["/d/1", "/d/2"]);
    assert_eq!((small.unlisted, small.files().count(), small.folders().count()), (3, 2, 1));
    assert!(small.holds("/d/4") && !small.holds("/e"));
    assert_eq!(after(&["/d/1", "/d/2", "/d/3", "/d/4", "/d/5"]).unlisted, 0);
}

/// An empty card, and a note on it.
fn bench(test: &str) -> (crate::host::HostFs, std::sync::Arc<State>, Notes) {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/store-unit").join(test);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let state = State::new(crate::config::Settings::default());
    (crate::host::HostFs::new(&root).unwrap(), state, Notes::default())
}

#[test]
fn a_write_the_power_cut_leaves_the_old_note() {
    let (fs, state, notes) = bench("note-cut");
    notes.add(&fs, &state, run("One", "a", &["/a"])).unwrap();
    // The old file is aside, the new one not there.
    fs.rename(STORE_FILE, &card::aside_path(STORE_FILE)).unwrap();
    notes.add(&fs, &state, run("Two", "a", &["/b"])).unwrap();
    let apps = notes.read(&fs, &state).unwrap().installed.into_iter().map(|run| run.app).collect::<Vec<String>>();
    assert_eq!(apps, ["Two", "One"]);
    assert!(fs.stat(&card::aside_path(STORE_FILE)).is_err());
}

/// `count` files in `folder`, as the app `Sample` of `origin`.
fn many(origin: &Origin, folder: &str, count: usize) -> Installed {
    let paths: Vec<String> = (0..count).map(|at| format!("{folder}/{at:05}")).collect();
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let mut run = Installed { origin: origin.clone(), ..run("Sample", "a", &paths) };
    run.placed.add_folder(folder);
    run
}

fn counts(run: &Installed) -> (usize, usize) {
    (run.placed.files().count(), run.placed.unlisted())
}

#[test]
fn an_added_app_lists_only_its_share_and_costs_no_other_app_its_list() {
    let (fs, state, notes) = bench("note-share");
    let (table, store) = (Origin::Table, |at: usize| Origin::Added(at.to_string()));
    let folder = format!("/{}", "d".repeat(190));
    let size = || fs.stat(STORE_FILE).unwrap().size as usize;
    notes.add(&fs, &state, many(&store(0), &folder, 5230)).unwrap();
    let runs = notes.read(&fs, &state).unwrap().installed;
    let (listed, counted) = counts(&runs[0]);
    assert_eq!((listed + counted, runs[0].placed.folders().count()), (5230, 1));
    assert!(size() <= MOST_ADDED_BYTES && size() + 300 > MOST_ADDED_BYTES, "{} bytes, {listed} listed", size());
    // All its scripts share that.
    let more = Installed { script: "b".into(), ..many(&store(0), "/more", 2000) };
    notes.add(&fs, &state, more).unwrap();
    assert!(size() <= MOST_ADDED_BYTES, "{}", size());
    // Beside many added apps, signed ones are listed whole.
    (1..20).for_each(|at| notes.add(&fs, &state, many(&store(at), &format!("{folder}{at}"), 400)).unwrap());
    notes.add(&fs, &state, many(&table, "/signed", 30_000)).unwrap();
    let runs = notes.read(&fs, &state).unwrap().installed;
    assert_eq!((counts(&runs[0]), size() <= MOST_NOTE_BYTES), ((30_000, 0), true));
    // Each added app is still known by its folder.
    assert_eq!(runs.len(), 22);
    assert!(runs.iter().all(|run| run.placed.folders().count() == 1), "{runs:?}");
}

#[test]
fn a_run_under_way_shortens_its_own_list_before_what_is_installed() {
    let (fs, state, notes) = bench("note-under-way");
    let store = Origin::Added("1".into());
    notes.add(&fs, &state, many(&store, "/first", 2000)).unwrap();
    // What a first reading finds undone would go.
    notes.read(&fs, &state).unwrap();
    let coming = Installed { is_unfinished: true, when: 2, ..many(&store, "/second", 4000) };
    notes.add(&fs, &state, coming).unwrap();
    let noted = notes.read(&fs, &state).unwrap();
    assert_eq!(counts(&noted.installed[0]), (2000, 0));
    let (listed, counted) = counts(&noted.unfinished[0]);
    assert!(listed > 0 && counted > 0 && listed + counted == 4000, "{listed} and {counted}");
}

#[test]
fn a_title_about_to_be_replaced_is_no_ones_after_a_cut() {
    let (fs, state, notes) = bench("note-title-coming");
    let mut older = run("Good", "a", &["/a"]);
    [1, 2].into_iter().for_each(|title| older.placed.add_title(title));
    older.when = 1;
    notes.read(&fs, &state).unwrap();
    notes.add(&fs, &state, older).unwrap();
    let mut coming = Installed { is_unfinished: true, ..run("Nice", "a", &[]) };
    coming.placed.announce_title(2);
    notes.add(&fs, &state, coming.clone()).unwrap();
    let titles =
        || notes.read(&fs, &state).unwrap().all().map(|run| run.placed.titles().collect()).collect::<Vec<Vec<u64>>>();
    assert_eq!(titles(), [[1]]);
    // The install failed: the title is as it was.
    coming.placed.arriving_titles.clear();
    notes.add(&fs, &state, coming).unwrap();
    assert_eq!(titles(), [[1, 2]]);
}

#[test]
fn no_run_leaves_when_the_note_is_full() {
    let (fs, state, notes) = bench("note-full");
    let long = |app: &str| run(app, &"a".repeat(MOST_NOTE_BYTES / 5 * 2), &[&format!("/{app}")]);
    for run in ["One", "Two"].map(long) {
        notes.add(&fs, &state, run).unwrap();
    }
    let apps = || notes.read(&fs, &state).unwrap().installed.into_iter().map(|run| run.app).collect::<Vec<String>>();
    let refused = notes.add(&fs, &state, long("Three")).unwrap_err();
    assert_eq!((Failure::of_io(&refused), apps()), (Failure::TooLarge, vec!["Two".into(), "One".into()]));
    notes.add(&fs, &state, run("Four", "a", &["/a"])).unwrap();
    assert_eq!(apps(), ["Four", "Two", "One"]);
}

#[test]
fn how_files_were_goes_before_any_file_is_only_counted() {
    let mut placed = run("One", "a", &["/a", "/b", "/c"]).placed;
    let listed: usize = placed.files().map(|file| file.line().len()).sum();
    placed.files.values_mut().for_each(|file| file.earlier = Some(SEEN));
    let whole: usize = placed.files().map(|file| file.line().len()).sum();
    placed.shorten(whole - listed, false);
    assert_eq!((placed.files().count(), placed.unlisted), (3, 0));
    placed.shorten(1, false);
    assert_eq!((placed.files().count(), placed.unlisted), (2, 1));
}

#[test]
fn bulk_reverse_and_interleaved_path_maps_stay_sorted_and_fast() {
    const COUNT: usize = 4_000;
    let (fs, ..) = bench("note-bulk");
    let key = |index: usize| format!("/dir/file_{index:05}");
    // Reverse FromIterator with duplicates: later entry wins.
    let mut reversed: Vec<(String, usize)> = (0..COUNT).rev().map(|index| (key(index), index)).collect();
    reversed.extend((0..COUNT).step_by(2).rev().map(|index| (key(index), index + COUNT)));
    let mut map: PathMap<usize> = reversed.into_iter().collect();
    assert_eq!(map.len(), COUNT);
    assert!(map.keys().enumerate().all(|(index, found)| found.as_str() == key(index)));
    assert_eq!(map.get(&key(0)), Some(&COUNT));
    assert_eq!(map.get(&key(1)), Some(&1));

    // Interleaved Extend overwrites existing keys and keeps sorted order.
    let extra: Vec<(String, usize)> = (0..COUNT).rev().map(|index| (key(index * 2), index + 10_000)).collect();
    map.extend(extra);
    assert_eq!(map.len(), COUNT + COUNT / 2);
    assert_eq!(map.get(&key(0)), Some(&10_000));
    assert_eq!(map.get(&key(COUNT * 2 - 2)), Some(&(COUNT - 1 + 10_000)));
    assert!(map.iter().map(|(found, _)| found).collect::<Vec<_>>().windows(2).all(|pair| pair[0] < pair[1]));

    // Reverse note lines keep last file and first folder.
    let mut text = String::from("run\t\tBulk\ta\tv1\t2026-05-01\t7\n");
    for index in (0..COUNT).rev() {
        writeln!(text, "+\t/Dir/File_{index:05}\t1/2").unwrap();
    }
    text.push_str("+\t/dir/file_00000\t9/2\n/\t/Dir\n/\t/dir\n");
    let parsed = parse(&text);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].placed.files().count(), COUNT);
    assert_eq!(parsed[0].placed.file("/dir/file_00000").unwrap().seen.size, 9);
    assert_eq!(parsed[0].placed.folders().collect::<Vec<_>>(), ["/Dir"]);

    // Take over merges large sorted maps without quadratic shifts.
    fs.mkdir("/old").unwrap();
    fs.create("/old/kept", Some(1)).unwrap();
    let older_files = (0..COUNT).rev().map(|index| (key(index), File::new(&key(index), false, SEEN))).collect();
    let mut older = Placed { files: older_files, ..Placed::default() };
    older.add_file("/old/kept", false, SEEN);
    older.add_folder("/old");
    let newer_files = (0..COUNT).step_by(2).map(|index| (key(index), File::new(&key(index), false, SEEN))).collect();
    let mut newer = Placed { files: newer_files, ..Placed::default() };
    newer.take_over(older, &fs);
    assert!(newer.lists("/old/kept"));
    assert_eq!(newer.folders().collect::<Vec<_>>(), ["/old"]);
    assert_eq!(newer.files().count(), COUNT / 2 + 1);
}
