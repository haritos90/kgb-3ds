//! Update all over apps that a person placed.

use server::undo;

use super::every::{BOTH, THREE, made, put, reason, stood, trio};
use super::*;

const LEFT: &str = "Replaces files KGB did not put there";
const ICON: &str = "/3ds/three.smdh";
const FOUR: &str = "/3ds/four.3dsx";

/// Cedar Three, placed by hand, beside two noted apps.
fn by_hand(test: &str, more: &[String]) -> Bench {
    let mut bench = stood(test, &trio(made("Cedar Three", "three", THREE, more)), &BOTH);
    put(&mut bench, &[THREE]);
    bench
}

/// The smallest space that undo offers.
fn small() -> UndoSpace {
    UndoSpace::ALL.into_iter().filter(|space| space.megabytes() > 0).min_by_key(|space| space.megabytes()).unwrap()
}

/// Makes the file at `path` `part` parts `of` that space.
fn stretch(test: &str, path: &str, (part, of): (u64, u64)) {
    let bytes = (u64::from(small().megabytes()) << 20) * part / of;
    let file = std::fs::File::create(crate::tests::root(test).join(&path[1..])).unwrap();
    file.set_len(bytes).unwrap();
}

/// The files undo holds, and their bytes.
fn kept(bench: &Bench) -> Vec<(String, Vec<u8>)> {
    let sd = bench.app.sd.as_ref();
    let entries = undo::entries(sd, &bench.app.state).unwrap();
    let items = entries.iter().flat_map(|entry| entry.items.iter().map(move |item| (entry, item)));
    items.map(|(entry, item)| (item.path.clone(), sd.read_all(&entry.stored(item)).unwrap())).collect()
}

#[test]
fn it_updates_an_app_placed_by_hand_and_undo_keeps_the_old_one() {
    let mut bench = by_hand("store-hand-updated", &[download("two", ICON)]);
    put(&mut bench, &[ICON]);
    option(&mut bench, "Update all");
    let sheet = prompt(&mut bench);
    let wanted = ("Update 3 apps?", vec!["Replaces three.3dsx, three.smdh"]);
    assert_eq!((sheet.title.as_str(), lines(&sheet)), wanted);
    let facts = page(&mut bench);
    let at = facts.iter().position(|(label, _)| label == "Replaces").expect("what goes");
    assert_eq!([facts[at].1.as_str(), facts[at + 1].1.as_str()], [THREE, ICON]);
    answer_from_page(&mut bench, Key::Y);
    assert!(asked(&mut bench).is_some() && bench.app.store_runs().iter().all(|run| run.is_ended()), "no page may");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(asked(&mut bench), None, "undo keeps it: no question");
    assert_eq!(on_card(&bench, THREE).as_deref(), Some(&b"3"[..]));
    let kept = kept(&bench);
    for path in [THREE, ICON] {
        assert!(kept.contains(&(path.into(), b"old".to_vec())), "{path} in {kept:?}");
    }
}

/// Cedar Three by hand; its script unpacks `member` into `into`.
fn unpacking(test: &str, file: &'static str, into: &str, member: &str) -> Bench {
    let steps = [
        download("three", file),
        download("data.zip", "/data.zip"),
        step("extractFile", &["file", "/data.zip", "input", "", "output", into]),
        step("deleteFile", &["file", "/data.zip"]),
    ];
    let mut bench = stood(test, &trio(outdated("Cedar Three", file, script("three", &steps))), &BOTH);
    let archive = zip(member, b"new");
    let length = Some(archive.len() as u64);
    bench.fake.host.sites.serve(&format!("{WEB}/data.zip"), Site::Body { bytes: archive, length });
    bench.app.sd.mkdirs("/3ds/three/data").unwrap();
    put(&mut bench, &[file]);
    bench
}

#[test]
fn it_leaves_out_an_archive_into_a_folder_that_holds_more() {
    let (program, data) = ("/3ds/three/three.3dsx", "/3ds/three/data/one.bin");
    for (at, into) in ["/", "/3ds/", "/3ds/three/", "/3ds/three/data/"].into_iter().enumerate() {
        let mut bench = unpacking(&format!("store-hand-folder-{at}"), program, into, "one.bin");
        put(&mut bench, &["/3ds/three/.DS_Store"]);
        option(&mut bench, "Update all");
        assert_eq!(prompt(&mut bench).title, "Update 3 apps?", "{into}: nothing else is there");
        answer(&mut bench, Key::B);
        put(&mut bench, &[data]);
        assert_eq!(reason(&mut bench, "Cedar Three"), LEFT, "{into}");
        answer(&mut bench, Key::Y);
        finish(&mut bench);
        assert_eq!((asked(&mut bench), on_card(&bench, data).as_deref()), (None, Some(&b"old"[..])), "{into}");
    }
}

#[test]
fn it_runs_the_apps_placed_by_hand_after_all_others() {
    let data = "/3ds/data.bin";
    let mut bench = unpacking("store-hand-last", THREE, "/3ds/", "data.bin");
    put(&mut bench, &[data]);
    option(&mut bench, "Update all");
    assert_eq!(prompt(&mut bench).title, "Update 3 apps?");
    answer(&mut bench, Key::Y);
    assert_eq!(question(&mut bench).title, "Replace files?");
    let updated = bench.app.state.finished_installs();
    assert_eq!(updated.iter().filter(|row| row.failure.is_none()).count(), 4, "two installs, two updates");
    answer(&mut bench, Key::B);
    finish(&mut bench);
    assert_eq!(on_card(&bench, data).as_deref(), Some(&b"old"[..]));
}

#[test]
fn undo_still_holds_the_old_one_after_every_update() {
    let test = "store-hand-newest";
    let mut bench = by_hand(test, &[]);
    bench.app.update_settings(|settings| settings.undo_space = small());
    for path in ["/3ds/one.3dsx", THREE] {
        stretch(test, path, (3, 5));
    }
    // As if the Store had placed one that large.
    let noted = String::from_utf8(bench.app.sd.read_all(server::storage::STORE_FILE).unwrap()).unwrap();
    let unseen = |line: &str| {
        line.rsplit_once('\t').filter(|_| line.starts_with('+')).map_or(line.into(), |own| own.0.to_string())
    };
    write_note(bench.app.sd.as_ref(), &noted.lines().map(unseen).collect::<Vec<String>>().join("\n"));
    option(&mut bench, "Update all");
    assert_eq!(prompt(&mut bench).title, "Update 3 apps?");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    let entries = undo::entries(bench.app.sd.as_ref(), &bench.app.state).unwrap();
    assert!(entries.iter().flat_map(|entry| &entry.items).any(|item| item.path == THREE));
}

#[test]
fn it_leaves_out_what_undo_cannot_keep() {
    let test = "store-hand-unkept";
    let mut bench = by_hand(test, &[]);
    bench.app.update_settings(|settings| settings.undo_space = no_undo());
    assert_eq!(reason(&mut bench, "Cedar Three"), LEFT);
    answer(&mut bench, Key::B);
    bench.app.update_settings(|settings| settings.undo_space = small());
    stretch(test, THREE, (3, 2));
    assert_eq!(reason(&mut bench, "Cedar Three"), LEFT);
    assert!(on_card(&bench, THREE).is_some());
}

#[test]
fn it_counts_what_the_apps_before_take_of_undo() {
    let test = "store-hand-room";
    let apps = [made("Cedar Three", "three", THREE, &[]), made("Dogwood Four", "one", FOUR, &[])];
    let mut bench = stood(test, &apps, &[]);
    bench.app.update_settings(|settings| settings.undo_space = small());
    put(&mut bench, &[THREE, FOUR]);
    for path in [THREE, FOUR] {
        stretch(test, path, (3, 5));
    }
    option(&mut bench, "Update all");
    let sheet = prompt(&mut bench);
    assert_eq!(
        (sheet.name.as_str(), lines(&sheet)),
        ("Cedar Three", vec!["Replaces three.3dsx", "Left out: Dogwood Four"])
    );
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(asked(&mut bench), None);
    assert_eq!(on_card(&bench, THREE).as_deref(), Some(&b"3"[..]));
}

#[test]
fn it_leaves_out_an_app_that_also_takes_a_persons_file() {
    let notes = "/3ds/three.txt";
    let mut bench = by_hand("store-hand-notes", &[step("deleteFile", &["file", notes])]);
    put(&mut bench, &[notes]);
    assert_eq!(reason(&mut bench, "Cedar Three"), LEFT);
}

#[test]
fn a_file_that_two_apps_name_proves_neither() {
    let apps = [made("Cedar Three", "three", THREE, &[]), made("Cedar Fork", "two", THREE, &[])];
    let mut bench = stood("store-hand-shared", &apps, &[]);
    put(&mut bench, &[THREE]);
    assert_eq!(list(&mut bench).counts[2], 0);
}

#[test]
fn an_archive_over_a_program_needs_undo_too() {
    let packed = |test: &str| {
        let steps = [
            download("three.zip", "/three.zip"),
            step("extractFile", &["file", "/three.zip", "input", ".*", "output", "/3ds/"]),
        ];
        let app = outdated("Cedar Three", THREE, script("three.zip", &steps));
        let mut bench = stood(test, &trio(app), &BOTH);
        put(&mut bench, &[THREE]);
        bench
    };
    let mut bench = packed("store-hand-archive");
    option(&mut bench, "Update all");
    assert_eq!(prompt(&mut bench).title, "Update 3 apps?");
    answer_from_page(&mut bench, Key::Y);
    assert!(asked(&mut bench).is_some(), "no page may");
    let mut bench = packed("store-hand-archive-unkept");
    bench.app.update_settings(|settings| settings.undo_space = no_undo());
    assert_eq!(reason(&mut bench, "Cedar Three"), LEFT);
}
