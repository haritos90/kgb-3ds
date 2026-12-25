//! Room planned for a job, taken as bytes are written.

use std::sync::mpsc::channel;
use std::time::Duration;

use super::*;

/// The bytes one pass of the pump brings.
const BLOCK: u64 = 128 << 10;

/// A card of `total` bytes, `kept` deleted files on it.
pub(super) fn small(name: &str, total: u64, kept: usize, size: u64) -> (Card, Arc<State>) {
    let (mut card, state) = Card::new(name);
    for at in 0..kept {
        let path = format!("/old-{at}");
        card.sized(&path, size);
        deleted(&card, &state, u64::MAX, &[&path]).unwrap();
    }
    card.capacity = Some(total);
    (card, state)
}

pub(super) fn left(card: &Card, state: &State) -> usize {
    entries(card, state).unwrap().len()
}

pub(super) fn free(card: &Card) -> u64 {
    card.space().unwrap().free
}

pub(super) fn failure(result: io::Result<impl Sized>) -> Failure {
    Failure::of_io(&result.err().unwrap())
}

/// Writes `bytes` more into `file`, block by block.
pub(super) fn bring(file: &mut dyn FileWrite, bytes: u64, block: u64) -> io::Result<()> {
    let zeros = vec![0; usize::try_from(block).unwrap()];
    let mut left = bytes;
    while left > 0 {
        let now = block.min(left);
        file.write(&zeros[..usize::try_from(now).unwrap()])?;
        left -= now;
    }
    Ok(())
}

#[test]
fn entries_leave_for_bytes_only_as_they_are_written() {
    let (card, state) = small("arriving", 70 * MB, 3, 20 * MB);
    assert_eq!(failure(Room::plan(&card, &state, 90 * MB, MB)), Failure::StorageFull);
    let room = Room::plan(&card, &state, 45 * MB, MB).unwrap();
    assert_eq!(left(&card, &state), 3, "a stated size takes nothing");
    let mut file = room.open(&card, "/new", 0, 45 * MB).unwrap();
    let mut stay = Vec::new();
    for _ in 1..=9 {
        bring(file.as_mut(), 5 * MB, MB).unwrap();
        stay.push(left(&card, &state));
    }
    assert_eq!(stay, [3, 2, 2, 2, 2, 1, 1, 1, 1]);
    // Past the last entry no room is left.
    let is_full = |_: &u64| bring(file.as_mut(), 5 * MB, MB).is_err();
    assert_eq!((10..=20).find(is_full), Some(14));
    assert_eq!(left(&card, &state), 0);
}

#[test]
fn a_gigabyte_asks_a_card_with_room_for_it_once() {
    const GB: u64 = 1 << 30;
    let (card, state) = small("once", 4 * GB, 2, MB);
    card.spaces.store(0, Ordering::Relaxed);
    // With the file at its size, and without.
    for size in [u64::MAX, 0] {
        let room = Room::plan(&card, &state, GB, 0).unwrap();
        let mut file = room.open(&card, "/new", 0, size).unwrap();
        bring(file.as_mut(), GB, MB).unwrap();
        assert_eq!(card.spaces.swap(0, Ordering::Relaxed), 1, "{size}");
    }
    assert_eq!(left(&card, &state), 2);
}

#[test]
fn a_gigabyte_from_the_undo_space_asks_three_times_for_each_entry_that_goes() {
    const GB: u64 = 1 << 30;
    let (card, state) = small("asks", GB + 300 * MB, 8, 100 * MB);
    let room = Room::plan(&card, &state, GB, 0).unwrap();
    card.spaces.store(0, Ordering::Relaxed);
    bring(room.open(&card, "/new", 0, u64::MAX).unwrap().as_mut(), GB, MB).unwrap();
    // 500 MB were free, so six of eight go.
    assert_eq!(left(&card, &state), 2);
    assert_eq!(card.spaces.load(Ordering::Relaxed), 18);
}

#[test]
fn a_file_takes_what_is_free_at_once_and_grows_past_it() {
    let (card, state) = small("grows", 100 * MB, 2, 20 * MB);
    let room = Room::plan(&card, &state, 75 * MB, 0).unwrap();
    let mut file = room.open(&card, "/new", 0, u64::MAX).unwrap();
    let made = card.stat("/new").unwrap().size;
    assert!((58 * MB..60 * MB).contains(&made), "{made}: a little stays free for the index");
    bring(file.as_mut(), made, BLOCK).unwrap();
    assert_eq!(left(&card, &state), 2, "nothing leaves for what the file holds");
    bring(file.as_mut(), 75 * MB - made, BLOCK).unwrap();
    assert_eq!(left(&card, &state), 1);
}

#[test]
fn entries_leave_while_the_index_still_fits_the_card() {
    let (card, state) = small("index", 50 * MB, 3, 10 * MB);
    let room = Room::plan(&card, &state, 40 * MB, 0).unwrap();
    // Any other size would leave more free at the end.
    card.sized("/odd", (50 * MB - card.used()) % BLOCK);
    let mut file = room.open(&card, "/new", 0, 0).unwrap();
    bring(file.as_mut(), 40 * MB - 2 * BLOCK, BLOCK).unwrap();
    assert_eq!(left(&card, &state), 0);
}

#[test]
fn two_jobs_never_count_the_same_free_room() {
    let (card, state) = small("two", 60 * MB, 0, 0);
    let first = Room::plan(&card, &state, 40 * MB, 0).unwrap();
    assert_eq!(failure(Room::plan(&card, &state, 40 * MB, 0)), Failure::StorageFull);
    assert!(!has_room(&card, &state, 40 * MB).unwrap() && has_room(&card, &state, 15 * MB).unwrap());
    let second = Room::plan(&card, &state, 15 * MB, 0).unwrap();
    for (room, path, size) in [(&second, "/second", 15 * MB), (&first, "/first", 40 * MB)] {
        bring(room.open(&card, path, 0, size).unwrap().as_mut(), size, MB).unwrap();
    }
    drop((first, second));
    card.remove_file("/first").unwrap();
    assert!(has_room(&card, &state, 40 * MB).unwrap(), "an ended job counts on nothing");
}

#[test]
fn a_job_taking_entries_leaves_what_another_saw_free() {
    let (card, state) = small("beside", 100 * MB, 2, 30 * MB);
    let sure = Room::plan(&card, &state, 35 * MB, 0).unwrap();
    // The undo space holds enough for one such job.
    let taking = Room::plan(&card, &state, 50 * MB, 0).unwrap();
    assert_eq!(failure(Room::plan(&card, &state, 50 * MB, 0)), Failure::StorageFull);
    let mut taken = taking.open(&card, "/taking", 0, 0).unwrap();
    bring(taken.as_mut(), 20 * MB, MB).unwrap();
    assert_eq!(left(&card, &state), 1);
    bring(sure.open(&card, "/sure", 0, 0).unwrap().as_mut(), 35 * MB, MB).unwrap();
    assert_eq!(left(&card, &state), 1, "its room was still there");
    bring(taken.as_mut(), 30 * MB, MB).unwrap();
}

#[test]
fn a_job_left_without_entries_takes_no_room_another_was_promised() {
    let (card, state) = small("promise", 100 * MB, 2, 30 * MB);
    let sure = Room::plan(&card, &state, 35 * MB, 0).unwrap();
    let taking = Room::plan(&card, &state, 50 * MB, 0).unwrap();
    let mut taken = taking.open(&card, "/taking", 0, 0).unwrap();
    bring(taken.as_mut(), 28 * MB, MB).unwrap();
    let listed = entries(&card, &state).unwrap();
    assert_eq!(listed.len(), 1);
    restore(&card, &state, listed[0].id).unwrap();
    assert_eq!(failure(bring(taken.as_mut(), 22 * MB, MB)), Failure::StorageFull);
    bring(sure.open(&card, "/sure", 0, 0).unwrap().as_mut(), 35 * MB, MB).unwrap();
}

#[test]
fn an_undo_while_bytes_arrive_stops_them_and_no_entry_goes_for_nothing() {
    let (card, state) = small("undone", 60 * MB, 3, 10 * MB);
    let room = Room::plan(&card, &state, 55 * MB, 0).unwrap();
    let mut file = room.open(&card, "/new", 0, 0).unwrap();
    bring(file.as_mut(), 28 * MB, BLOCK).unwrap();
    let listed = entries(&card, &state).unwrap();
    assert_eq!(listed.len(), 3);
    restore(&card, &state, listed[2].id).unwrap();
    assert!(card.has("/old-2"));
    assert_eq!(failure(bring(file.as_mut(), 27 * MB, BLOCK)), Failure::StorageFull);
    assert_eq!(left(&card, &state), 2, "what is left could not have been enough");
}

#[test]
fn a_writer_nobody_counted_costs_entries_and_never_the_job() {
    let (card, state) = small("uncounted", 200 * MB, 4, 40 * MB);
    let room = Room::plan(&card, &state, 100 * MB, 0).unwrap();
    let mut file = room.open(&card, "/upload", 0, u64::MAX).unwrap();
    bring(file.as_mut(), 41 * MB, MB).unwrap();
    assert_eq!(left(&card, &state), 3);
    // The console writes too: it fills what was just freed.
    card.sized("/console", free(&card));
    bring(file.as_mut(), 59 * MB, MB).unwrap();
    assert_eq!(left(&card, &state), 1);
}

#[test]
fn a_card_filled_from_outside_ends_the_job_once_no_entry_is_left() {
    let (card, state) = small("filled", 100 * MB, 0, 0);
    let room = Room::plan(&card, &state, 50 * MB, 0).unwrap();
    let mut file = room.open(&card, "/upload", 0, 0).unwrap();
    bring(file.as_mut(), 10 * MB, MB).unwrap();
    card.sized("/console", free(&card));
    card.spaces.store(0, Ordering::Relaxed);
    assert_eq!(failure(bring(file.as_mut(), MB, MB)), Failure::StorageFull);
    assert_eq!(card.spaces.load(Ordering::Relaxed), 1);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper threads")]
fn a_job_with_its_room_free_never_waits_for_the_undo_space() {
    let (card, state) = small("waits", 200 * MB, 3, 40 * MB);
    let sure = Room::plan(&card, &state, 20 * MB, 0).unwrap();
    let taking = Room::plan(&card, &state, 100 * MB, 0).unwrap();
    std::thread::scope(|scope| {
        // Emptying a large folder for good holds it as long.
        let held = state.undo_lock();
        let taken = scope.spawn(|| taking.take(70 * MB));
        let (sender, receiver) = channel();
        let (card, sure) = (&card, &sure);
        scope.spawn(move || {
            let mut file = sure.open(card, "/sure", 0, 0).unwrap();
            sender.send(bring(file.as_mut(), 20 * MB, MB)).unwrap();
        });
        receiver.recv_timeout(Duration::from_mins(1)).unwrap().unwrap();
        assert!(!taken.is_finished());
        drop(held);
    });
}

#[test]
fn a_job_writes_on_while_another_file_gets_its_size() {
    let (card, state) = small("making", 200 * MB, 0, 0);
    let room = Room::plan(&card, &state, 20 * MB, 0).unwrap();
    let mut file = room.open(&card, "/new", 0, 0).unwrap();
    let _making = state.making_file();
    bring(file.as_mut(), 20 * MB, MB).unwrap();
}

#[test]
fn an_entry_made_after_a_job_was_planned_never_leaves_for_it() {
    let (card, state) = small("own", 200 * MB, 1, 30 * MB);
    card.sized("/replaced", 40 * MB);
    let room = Room::plan(&card, &state, 150 * MB, 0).unwrap();
    bring(room.open(&card, "/first", 0, 100 * MB).unwrap().as_mut(), 100 * MB, MB).unwrap();
    // The first file lands: what it replaces is kept.
    let own = deleted(&card, &state, u64::MAX, &["/replaced"]).unwrap();
    card.sized("/console", 15 * MB);
    assert!(has_room(&card, &state, MB).is_ok(), "the card is read again");
    let mut second = room.open(&card, "/second", 0, 50 * MB).unwrap();
    assert_eq!(failure(bring(second.as_mut(), 50 * MB, MB)), Failure::StorageFull);
    assert!(entries(&card, &state).unwrap().iter().any(|entry| entry.id == own));
    // A job that begins now finds it older than itself.
    drop(second);
    drop(room);
    card.remove_file("/second").unwrap();
    let later = Room::plan(&card, &state, 50 * MB, 0).unwrap();
    bring(later.open(&card, "/later", 0, 0).unwrap().as_mut(), 50 * MB, MB).unwrap();
}

#[test]
fn free_room_alone_never_costs_an_entry() {
    let (card, state) = small("alone", 60 * MB, 2, 20 * MB);
    assert_eq!(failure(Room::free(&card, &state, 25 * MB, 0)), Failure::StorageFull);
    let room = Room::free(&card, &state, 10 * MB, 0).unwrap();
    assert_eq!(card.stat("/new").ok().map(|found| found.size), None);
    let mut file = room.whole(&card, "/new", 10 * MB).unwrap();
    assert_eq!(card.stat("/new").unwrap().size, 10 * MB);
    bring(file.as_mut(), 10 * MB, MB).unwrap();
    let mut more = room.open(&card, "/more", 0, 0).unwrap();
    assert_eq!(failure(bring(more.as_mut(), 25 * MB, MB)), Failure::StorageFull);
    assert_eq!(left(&card, &state), 2);
}

#[test]
fn a_reading_that_fails_plans_nothing() {
    let (mut card, state) = small("unread", 60 * MB, 1, 10 * MB);
    card.is_unread = true;
    assert_eq!(Room::plan(&card, &state, MB, 0).err().unwrap().kind(), io::ErrorKind::PermissionDenied);
    assert!(has_room(&card, &state, MB).is_err() && spare(&card, &state).is_err());
    card.is_unread = false;
    assert_eq!(spare(&card, &state).unwrap(), free(&card), "it counts on nothing");
}

#[test]
fn a_file_that_cannot_be_made_gives_its_bytes_back() {
    let (card, state) = small("unmade", 100 * MB, 0, 0);
    let room = Room::plan(&card, &state, 60 * MB, 0).unwrap();
    // No such folder.
    assert!(room.open(&card, "/none/file", 0, 50 * MB).is_err());
    assert!(Room::plan(&card, &state, 60 * MB, 0).is_ok(), "10 MB are still to come");
}

#[test]
fn a_size_past_all_numbers_is_refused_beside_another_job() {
    let (card, state) = small("huge", 100 * MB, 0, 0);
    let _first = Room::plan(&card, &state, 10 * MB, 0).unwrap();
    for (size, reserve) in [(u64::MAX, 0), (MB, u64::MAX), (u64::MAX, u64::MAX)] {
        assert_eq!(failure(Room::plan(&card, &state, size, reserve)), Failure::StorageFull);
    }
    assert!(Room::plan(&card, &state, 80 * MB, 0).is_ok());
}

#[test]
fn a_reserve_is_kept_from_the_jobs_that_come_later() {
    let (mut card, state) = small("reserve", 100 * MB, 2, 20 * MB);
    card.cluster = Some(1);
    let copy = Room::plan(&card, &state, 80 * MB, 4 * MB).unwrap();
    let mut copied = copy.open(&card, "/copy", 0, 0).unwrap();
    bring(copied.as_mut(), 10 * MB, MB).unwrap();
    assert_eq!(failure(Room::plan(&card, &state, 18 * MB, 0)), Failure::StorageFull);
    let upload = Room::plan(&card, &state, 14 * MB, 0).unwrap();
    bring(upload.open(&card, "/upload", 0, 0).unwrap().as_mut(), 14 * MB, MB).unwrap();
    bring(copied.as_mut(), 70 * MB, MB).unwrap();
    assert!(free(&card) >= 4 * MB);
}

#[test]
fn a_card_that_always_says_full_costs_no_entry() {
    let (mut card, state) = small("denied", 100 * MB, 3, 10 * MB);
    card.denied = 100 * MB;
    let room = Room::plan(&card, &state, 10 * MB, 0).unwrap();
    assert!(room.open(&card, "/upload", 0, 0).and_then(|mut file| file.write(&[0; 1000])).is_err());
    assert_eq!(left(&card, &state), 3);
}

#[test]
fn small_files_and_folders_take_whole_clusters() {
    let (mut card, state) = small("clusters", 10 * MB, 0, 0);
    card.cluster = Some(32 << 10);
    let cluster = Cluster::of(&card);
    let sizes = [Some(1), Some(32 << 10), Some((32 << 10) + 1), Some(0), None];
    assert_eq!(cluster.all(&mut sizes.into_iter()), 5 * (32 << 10));
    let room = Room::plan(&card, &state, cluster.all(&mut sizes.into_iter()), 0).unwrap();
    let (before, spared) = (free(&card), spare(&card, &state).unwrap());
    room.folder(&card, "/folder").unwrap();
    for (at, size) in sizes.into_iter().flatten().enumerate() {
        let mut file = room.open(&card, &format!("/folder/{at}"), 0, size).unwrap();
        bring(file.as_mut(), size, 10_000).unwrap();
        assert_eq!(spare(&card, &state).unwrap(), spared, "{size}");
    }
    assert_eq!(before - free(&card), 5 * (32 << 10));
    drop(room);
    assert_eq!(spare(&card, &state).unwrap(), free(&card));
}
