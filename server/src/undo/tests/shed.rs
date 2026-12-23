use super::super::index::INDEX;
use super::super::*;
use super::{Card, LIMIT, MB, deleted};
use crate::card::dirs;
use crate::state::{Finished, Kind as JobKind, Reach};

fn ids(card: &Card, state: &State) -> Vec<u32> {
    entries(card, state).unwrap().iter().map(|entry| entry.id).collect()
}

fn folders(card: &Card) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(card.root.join(dirs::UNDO.trim_start_matches('/')))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_oldest_entries_leave_once_the_size_is_passed() {
    let (card, state) = Card::new("by-size");
    let limit = 64 * MB;
    let made: Vec<u32> = (0..3)
        .map(|n| {
            let path = format!("/big{n}.bin");
            card.sized(&path, 30 * MB);
            deleted(&card, &state, limit, &[path.as_str()]).unwrap()
        })
        .collect();
    assert_eq!(ids(&card, &state), made[1..]);
    assert!(!card.has(&format!("{}/{}", dirs::UNDO, made[0])) && !card.has("/big0.bin"));
    assert_eq!(folders(&card), [made[1].to_string(), made[2].to_string(), "index".to_string()]);
    card.sized("/huge.bin", limit + 1);
    assert_eq!(deleted(&card, &state, limit, &["/huge.bin"]), None);
    assert!(card.has("/huge.bin") && ids(&card, &state) == made[1..]);
}

#[test]
fn the_oldest_entry_leaves_past_its_count() {
    let (card, state) = Card::new("by-count");
    let made: Vec<u32> = (0..=ENTRIES_MAX)
        .map(|n| {
            let path = format!("/f{n}.txt");
            card.write(&path, "x");
            deleted(&card, &state, LIMIT, &[path.as_str()]).unwrap()
        })
        .collect();
    let kept = ids(&card, &state);
    assert_eq!((kept.len(), kept.first(), kept.last()), (ENTRIES_MAX, Some(&made[1]), made.last()));
    let dropped = |line: &crate::state::Line| {
        line.text(lang::Language::DEFAULT.locale()).ends_with("CLEAR 1 oldest undo entry 1B")
    };
    assert!(state.with_log_since(0, |mut fresh| fresh.lines.any(dropped)));
}

#[test]
fn room_for_a_transfer_comes_from_the_oldest_entries() {
    let (mut card, state) = Card::new("room");
    card.capacity = Some(100 * MB);
    let made: Vec<u32> = (0..3)
        .map(|n| {
            let path = format!("/big{n}.bin");
            card.sized(&path, 20 * MB);
            deleted(&card, &state, LIMIT, &[path.as_str()]).unwrap()
        })
        .collect();
    let free = card.space().unwrap().free;
    assert_eq!(make_room(&card, &state, free).unwrap(), free);
    assert_eq!(ids(&card, &state).len(), 3);
    let room = make_room(&card, &state, free + 30 * MB).unwrap();
    assert!(room >= free + 30 * MB, "{room}");
    assert_eq!(ids(&card, &state), made[2..]);
}

#[test]
fn a_transfer_too_big_even_for_an_empty_space_drops_nothing() {
    let (mut card, state) = Card::new("too-big");
    card.capacity = Some(100 * MB);
    for n in 0..3 {
        let path = format!("/big{n}.bin");
        card.sized(&path, 20 * MB);
        deleted(&card, &state, LIMIT, &[path.as_str()]).unwrap();
    }
    let free = card.space().unwrap().free;
    assert_eq!(make_room(&card, &state, free + 80 * MB).unwrap(), free);
    assert_eq!(make_room(&card, &state, 1 << 40).unwrap(), free);
    assert_eq!(ids(&card, &state).len(), 3);
}

#[test]
fn a_big_folders_own_table_counts_as_room_its_drop_frees() {
    const CLUSTER: u64 = 4 << 10;
    let (mut card, state) = Card::new("long-names");
    (card.capacity, card.cluster) = (Some(100 * MB), Some(CLUSTER));
    let long = "x".repeat(60);
    (0..200).for_each(|n| card.write(&format!("/many/{n:03}-{long}.txt"), "x"));
    deleted(&card, &state, LIMIT, &["/many"]).unwrap();
    let free = card.space().unwrap().free;
    // 200 files, a cluster each; their names fill ten more.
    assert!(make_room(&card, &state, free + 206 * CLUSTER).unwrap() > free);
    assert!(ids(&card, &state).is_empty());
}

#[test]
fn many_small_files_stay_for_a_transfer_their_clusters_cannot_free() {
    let (mut card, state) = Card::new("small-files");
    (card.capacity, card.cluster) = (Some(100 * MB), Some(64 << 10));
    (0..100).for_each(|n| card.write(&format!("/many/{n}.txt"), "x"));
    deleted(&card, &state, LIMIT, &["/many"]).unwrap();
    let free = card.space().unwrap().free;
    // Its clusters free less; the bound per file counted more.
    assert_eq!(make_room(&card, &state, free + 10 * MB).unwrap(), free);
    assert_eq!(ids(&card, &state).len(), 1);
    assert!(make_room(&card, &state, free + 1).unwrap() > free);
    assert!(ids(&card, &state).is_empty());
}

#[test]
fn a_transfer_that_fits_only_with_the_records_gone_still_fits() {
    let (mut card, state) = Card::new("just-fits");
    card.capacity = Some(100 * MB);
    for n in 0..3 {
        let path = format!("/big{n}.bin");
        card.sized(&path, 20 * MB);
        deleted(&card, &state, LIMIT, &[path.as_str()]).unwrap();
    }
    // Their records free a little more than the files hold.
    let needed = card.space().unwrap().free + 60 * MB + 1;
    assert!(make_room(&card, &state, needed).unwrap() >= needed);
    assert!(ids(&card, &state).is_empty());
}

#[test]
fn ids_are_not_given_again_once_entries_leave() {
    let (card, state) = Card::new("ids");
    let first = deleted(&card, &state, LIMIT, &["/games/a.txt"]).unwrap();
    let second = deleted(&card, &state, LIMIT, &["/games/deep"]).unwrap();
    forget(&card, &state, first, Warned::No).unwrap();
    forget(&card, &state, second, Warned::No).unwrap();
    assert_eq!(folders(&card), ["index"]);
    assert!(entries(&card, &state).unwrap().is_empty());
    assert!(deleted(&card, &state, LIMIT, &["/games"]).unwrap() > second);
}

#[test]
fn an_entry_moved_in_but_never_listed_is_adopted() {
    let (card, state) = Card::new("adopt");
    let listed = deleted(&card, &state, LIMIT, &["/games/deep"]).unwrap();
    let items = vec![Item::stored(Kind::Deleted, "/games/a.txt", false, 5)];
    let mut keeping = Keeping::plan(&card, &state, LIMIT, items).unwrap().unwrap();
    keeping.store(0).unwrap();
    // The power goes before the index is written.
    drop(keeping);
    assert_eq!(ids(&card, &state), [listed]);
    sweep(&card, &state, LIMIT).unwrap();
    let adopted = ids(&card, &state);
    assert_eq!(adopted.len(), 2);
    restore(&card, &state, adopted[1]).unwrap();
    assert_eq!(card.read("/games/a.txt"), "alpha");
    let swept = state
        .finished()
        .into_iter()
        .any(|finished| matches!(finished, Finished::Job(job) if job.job.kind == JobKind::Clear));
    assert!(swept);
}

#[test]
fn an_entry_planned_but_never_moved_in_leaves_the_original() {
    let (card, state) = Card::new("planned");
    let items = vec![Item::stored(Kind::Deleted, "/games/a.txt", false, 5)];
    drop(Keeping::plan(&card, &state, LIMIT, items).unwrap().unwrap());
    sweep(&card, &state, LIMIT).unwrap();
    assert_eq!(card.read("/games/a.txt"), "alpha");
    assert!(entries(&card, &state).unwrap().is_empty());
    assert_eq!(folders(&card), ["index"]);
}

#[test]
fn a_sweep_removes_strays_and_forgets_lost_folders() {
    let (card, state) = Card::new("sweep");
    let kept = deleted(&card, &state, LIMIT, &["/games/a.txt"]).unwrap();
    let lost = deleted(&card, &state, LIMIT, &["/games/deep"]).unwrap();
    std::fs::remove_dir_all(card.root.join(format!("{}/{lost}", dirs::UNDO).trim_start_matches('/'))).unwrap();
    card.write(&format!("{}/{kept}.gone/0", dirs::UNDO), "left by a stop");
    card.write(&format!("{}/99/0", dirs::UNDO), "no record");
    card.write(&format!("{}/notes.txt", dirs::UNDO), "?");
    sweep(&card, &state, LIMIT).unwrap();
    assert_eq!(ids(&card, &state), [kept]);
    assert_eq!(folders(&card), [kept.to_string(), "index".to_string()]);
    assert!(state.with_log_since(0, |mut fresh| {
        fresh.lines.any(|line| line.text(lang::Language::DEFAULT.locale()).contains("3 unlisted"))
    }));
    // A tidy space makes no job.
    let jobs = state.finished().len();
    sweep(&card, &state, LIMIT).unwrap();
    assert_eq!(state.finished().len(), jobs);
}

#[test]
fn a_sweep_rebuilds_a_damaged_index_and_fits_a_smaller_space() {
    let (card, state) = Card::new("sweep-damaged");
    card.sized("/big.bin", 40 * MB);
    let big = deleted(&card, &state, LIMIT, &["/big.bin"]).unwrap();
    let small = deleted(&card, &state, LIMIT, &["/games/a.txt"]).unwrap();
    card.write(INDEX, &format!("{} undo 1\tx\n", crate::ID));
    sweep(&card, &state, 32 * MB).unwrap();
    assert_eq!(ids(&card, &state), [small]);
    assert!(!card.has(&format!("{}/{big}", dirs::UNDO)));
    sweep(&card, &state, 0).unwrap();
    assert!(ids(&card, &state).is_empty() && !card.has("/games/a.txt"));
}

#[test]
fn an_entry_whose_index_could_not_be_written_is_adopted() {
    let (mut card, state) = Card::new("index-stuck");
    deleted(&card, &state, LIMIT, &["/games/deep"]).unwrap();
    card.is_index_stuck = true;
    let items = vec![Item::stored(Kind::Deleted, "/games/a.txt", false, 5)];
    let mut keeping = Keeping::plan(&card, &state, LIMIT, items).unwrap().unwrap();
    keeping.store(0).unwrap();
    assert!(keeping.close(None).is_err());
    // The file waits in the space, in its own record.
    assert!(!card.has("/games/a.txt") && ids(&card, &state).len() == 1);
    card.is_index_stuck = false;
    sweep(&card, &state, LIMIT).unwrap();
    let kept = ids(&card, &state);
    assert_eq!(kept.len(), 2);
    restore(&card, &state, kept[1]).unwrap();
    assert_eq!(card.read("/games/a.txt"), "alpha");
}

#[test]
fn a_restore_that_stops_midway_keeps_what_did_not_come_back() {
    let (card, state) = Card::new("restore-midway");
    let id = deleted(&card, &state, LIMIT, &["/games/a.txt", "/games/deep/b.txt"]).unwrap();
    // A file stands where the second item's folder was.
    std::fs::remove_dir_all(card.root.join("games/deep")).unwrap();
    card.write("/games/deep", "in the way");
    let restored = restore(&card, &state, id).unwrap();
    assert_eq!(restored.placed.len(), 1);
    assert_eq!(restored.failed.iter().map(|(path, _)| path.as_str()).collect::<Vec<_>>(), ["/games/deep/b.txt"]);
    assert_eq!(card.read("/games/a.txt"), "alpha");
    let left = entries(&card, &state).unwrap();
    assert_eq!((left.len(), left[0].items.len(), left[0].items[0].path.as_str()), (1, 1, "/games/deep/b.txt"));
    std::fs::remove_file(card.root.join("games/deep")).unwrap();
    restore(&card, &state, id).unwrap();
    assert_eq!(card.read("/games/deep/b.txt"), "beta");
}

/// The newest line of the log.
fn logged(state: &State) -> Vec<String> {
    state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(lang::Language::DEFAULT.locale())).collect())
}

#[test]
fn a_full_card_lets_the_oldest_entries_go_to_keep_a_delete() {
    let (mut card, state) = Card::new("full-keep");
    card.sized("/old.bin", 40 * MB);
    let old = deleted(&card, &state, LIMIT, &["/old.bin"]).unwrap();
    card.capacity = Some(Card::used(&card.root));
    let active = state.begin(crate::state::Job::from(JobKind::Delete), 0, Reach::Anywhere);
    crate::files::delete(&card, Some(&card), &state, "/games/a.txt", &active.transfer).unwrap();
    assert!(!card.has("/games/a.txt"));
    let kept = entries(&card, &state).unwrap();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].id != old && kept[0].items[0].path == "/games/a.txt");
}

#[test]
fn a_full_card_drops_no_moves_for_a_delete_they_make_no_room_for() {
    let (mut card, state) = Card::new("full-moves");
    let kept = ["x", "y"].map(|name| {
        card.write(&format!("/games/{name}"), name);
        moved(&card, &state, &format!("/games/{name}"), &format!("/{name}"))
    });
    card.capacity = Some(Card::used(&card.root));
    let paths = ["/games/a.txt".to_string()];
    let active = crate::files::begin(&state, crate::files::Job::Delete, &paths, Reach::Anywhere);
    crate::files::delete_kept(active, &card, &state, &paths);
    assert!(card.has("/games/a.txt"));
    let shown: Vec<u32> = state.undo_snapshot().unwrap().iter().map(|entry| entry.id).collect();
    assert_eq!(shown, kept, "{:?}", logged(&state));
    assert_eq!(entries(&card, &state).unwrap().len(), kept.len());
}

#[test]
fn a_full_card_with_nothing_to_drop_deletes_forever_and_says_so() {
    let (mut card, state) = Card::new("full-empty");
    card.capacity = Some(Card::used(&card.root));
    let active = state.begin(crate::state::Job::from(JobKind::Delete), 0, Reach::Anywhere);
    crate::files::delete(&card, Some(&card), &state, "/games/a.txt", &active.transfer).unwrap();
    assert!(!card.has("/games/a.txt") && entries(&card, &state).unwrap().is_empty());
    let warned = |line: &String| line.contains("KEEP a.txt for undo: not enough space");
    assert!(logged(&state).iter().any(warned), "{:?}", logged(&state));
}

#[test]
fn a_replacement_waits_for_room_on_a_card_too_full_to_keep_the_old() {
    let (mut card, state) = Card::new("full-replace");
    card.write("/games/.a.txt.part", "newer");
    card.capacity = Some(Card::used(&card.root));
    let active = state.begin(crate::state::Job::from(JobKind::Upload), 0, Reach::Anywhere);
    let at = crate::files::Replacing {
        fs: &card,
        card: Some(&card),
        state: &state,
        transfer: &active.transfer,
        moved_from: None,
    };
    let arrival = crate::files::Arrival::Renamed("/games/.a.txt.part");
    let refused = crate::files::replace(&at, "/games/a.txt", arrival).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::StorageFull);
    let told = Failure::of_io(&refused);
    assert_eq!(told.message(lang::Language::DEFAULT), "not enough space");
    assert_eq!(told.fix(lang::Language::DEFAULT), "free some space or turn the undo space off");
    assert_eq!((card.read("/games/a.txt"), card.read("/games/.a.txt.part")), ("alpha".into(), "newer".into()));
    assert!(logged(&state).iter().any(|line| line.contains("KEEP a.txt for undo: ")), "{:?}", logged(&state));
}

/// Moves `from` to `to` and records it; its entry.
fn moved(card: &Card, state: &State, from: &str, to: &str) -> u32 {
    card.inner.rename(from, to).unwrap();
    note_moves(card, state, vec![Item::moved(from, to, false)], None).unwrap().unwrap()
}

#[test]
fn a_moved_file_changed_since_is_not_moved_back() {
    let (card, state) = Card::new("moved-changed");
    let other_size = moved(&card, &state, "/games/a.txt", "/games/b.txt");
    card.write("/games/b.txt", "something else");
    let restored = restore(&card, &state, other_size).unwrap();
    assert_eq!(restored.missing, ["/games/a.txt"]);
    assert!(!card.has("/games/a.txt") && card.read("/games/b.txt") == "something else");
    // The same size written later is another file too.
    let other_time = moved(&card, &state, "/games/deep/b.txt", "/games/c.txt");
    card.write("/games/c.txt", "atteb");
    let past = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    let file = std::fs::File::options().write(true).open(card.root.join("games/c.txt")).unwrap();
    file.set_modified(past).unwrap();
    assert_eq!(restore(&card, &state, other_time).unwrap().missing, ["/games/deep/b.txt"]);
    // Untouched, it moves back.
    let same = moved(&card, &state, "/games/c.txt", "/games/d.txt");
    assert_eq!(restore(&card, &state, same).unwrap().placed[0].at, "/games/c.txt");
}

#[test]
fn a_sweep_names_what_it_removes_without_a_record() {
    let (card, state) = Card::new("unreadable");
    card.write(&format!("{}/99/0", dirs::UNDO), "private");
    card.write(&format!("{}/98/info", dirs::UNDO), "not a record");
    card.write(&format!("{}/98/0/deep.txt", dirs::UNDO), "ab");
    // A record that reads, with nothing left, costs nothing.
    let items = vec![Item::stored(Kind::Deleted, "/games/a.txt", false, 5)];
    drop(Keeping::plan(&card, &state, LIMIT, items).unwrap().unwrap());
    sweep(&card, &state, LIMIT).unwrap();
    assert_eq!(folders(&card), ["index"]);
    let warned: Vec<String> = logged(&state).into_iter().filter(|line| line.contains("unreadable")).collect();
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].ends_with("CLEAR 2 unreadable undo entries 9B"), "{warned:?}");
}

#[test]
fn a_smaller_space_names_what_would_leave_before_it_goes() {
    let (card, state) = Card::new("leaving");
    for n in 0..3 {
        let path = format!("/big{n}.bin");
        card.sized(&path, 10 * MB);
        deleted(&card, &state, LIMIT, &[path.as_str()]).unwrap();
    }
    let kept = ids(&card, &state);
    assert_eq!(leaving(&card, &state, LIMIT).unwrap(), Leaving::default());
    assert_eq!(leaving(&card, &state, 25 * MB).unwrap(), Leaving { entries: 1, bytes: 10 * MB });
    assert_eq!(leaving(&card, &state, 0).unwrap(), Leaving { entries: 3, bytes: 30 * MB });
    // Asking deletes nothing.
    assert_eq!(ids(&card, &state), kept);
}

#[test]
fn file_most_treats_a_zero_cluster_as_unknown() {
    assert_eq!(file_most(1000, Some(0)), file_most(1000, None));
    assert_eq!(file_most(0, Some(0)), file_most(0, None));
}

#[test]
fn entries_a_run_holds_never_leave_for_room() {
    let (mut card, state) = Card::new("held");
    card.capacity = Some(100 * MB);
    let make = |name: &str| {
        card.sized(name, 20 * MB);
        deleted(&card, &state, LIMIT, &[name]).unwrap()
    };
    let older = make("/older");
    let hold = hold(&card, &state);
    let own = make("/own");
    // All free room and both entries, less what is held.
    assert!(make_room(&card, &state, 70 * MB).unwrap() >= 70 * MB);
    assert_eq!(ids(&card, &state), [own], "{older} left alone");
    assert!(make_room(&card, &state, 95 * MB).unwrap() < 95 * MB);
    assert_eq!(leaving(&card, &state, MB).unwrap(), Leaving::default());
    card.sized("/more", 50 * MB);
    let more = deleted(&card, &state, 60 * MB, &["/more"]).unwrap();
    assert_eq!(ids(&card, &state), [own, more], "past its size for as long as the run lasts");
    drop(hold);
    assert_eq!(leaving(&card, &state, 60 * MB).unwrap().entries, 1);
}

#[test]
fn an_allowance_counts_what_a_run_holds() {
    let (card, state) = Card::new("allowance");
    let file = |bytes: u64| Item::stored(Kind::Deleted, "/a", false, bytes);
    let takes = |bytes: u64| Allowance::now(&card, &state).unwrap().takes(&file(bytes));
    card.sized("/older", 100 * MB);
    deleted(&card, &state, LIMIT, &["/older"]).unwrap();
    assert!(takes(LIMIT) && !takes(LIMIT + 1), "older entries leave for it");
    let _hold = hold(&card, &state);
    card.sized("/own", 28 * MB);
    deleted(&card, &state, LIMIT, &["/own"]).unwrap();
    assert!(takes(100 * MB) && !takes(100 * MB + 1));
    let mut room = Allowance::now(&card, &state).unwrap();
    assert!(!room.takes(&Item::stored(Kind::Deleted, "/Nintendo 3DS/x", false, 1)), "not covered");
    let taken = (0..ITEMS_MAX).filter(|_| room.takes(&file(0))).count();
    assert_eq!(taken, ITEMS_MAX - 1, "one item is held");
}

#[test]
fn entries_leave_for_bytes_only_as_they_arrive() {
    let (mut card, state) = Card::new("arriving");
    for name in ["/a", "/b", "/c"] {
        card.sized(name, 20 * MB);
        deleted(&card, &state, LIMIT, &[name]).unwrap();
    }
    card.capacity = Some(70 * MB);
    let full = |planned: io::Result<Room<'_>>| Failure::of_io(&planned.err().unwrap());
    assert_eq!(full(Room::plan(&card, &state, 90 * MB, MB)), Failure::StorageFull);
    let mut room = Room::plan(&card, &state, 45 * MB, MB).unwrap();
    assert!(!room.is_free());
    assert_eq!(ids(&card, &state).len(), 3, "a stated size takes nothing");
    let mut left = Vec::new();
    for arrived in 1..=9 {
        room.take(5 * MB).unwrap();
        card.sized("/new", arrived * 5 * MB);
        left.push(ids(&card, &state).len());
    }
    assert_eq!(left, [3, 2, 2, 2, 2, 1, 1, 1, 1]);
    // Past the last entry no room is left.
    let is_full = |arrived: &u64| {
        let taken = room.take(5 * MB);
        card.sized("/new", arrived * 5 * MB);
        taken.is_err()
    };
    assert_eq!((10..=20).find(is_full), Some(14));
    assert!(ids(&card, &state).is_empty());
}
