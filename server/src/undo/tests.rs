use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::index::INDEX;
use super::*;
use crate::card::dirs;
use crate::config::Settings;
use crate::host::{HostFs, held};
use crate::platform::{Entry as Found, FileRead, FileWrite, Space};

mod capped;
mod many;
mod packages;
mod room;
mod shed;
mod storm;
mod tickets;

const MB: u64 = 1 << 20;
const LIMIT: u64 = 128 * MB;

/// A host card that may refuse renames or be small.
pub(super) struct Card {
    pub root: PathBuf,
    pub inner: HostFs,
    /// Renames from outside into here fail.
    pub refused: Option<&'static str>,
    /// Free space is this less what the files hold.
    pub capacity: Option<u64>,
    /// Bytes that read as free, though no file gets them.
    pub denied: u64,
    /// The index cannot be written.
    pub is_index_stuck: bool,
    pub cluster: Option<u64>,
    /// Its free room cannot be read.
    pub is_unread: bool,
    /// Times the free room was read.
    pub spaces: AtomicUsize,
}

impl Card {
    pub fn new(name: &str) -> (Card, Arc<State>) {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/undo-unit").join(name);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("games/deep")).unwrap();
        std::fs::write(root.join("games/a.txt"), b"alpha").unwrap();
        std::fs::write(root.join("games/deep/b.txt"), b"beta").unwrap();
        let inner = HostFs::new(&root).unwrap();
        (
            Card {
                root,
                inner,
                refused: None,
                capacity: None,
                denied: 0,
                is_index_stuck: false,
                cluster: None,
                is_unread: false,
                spaces: AtomicUsize::new(0),
            },
            State::new(Settings::default()),
        )
    }

    /// Refuses new files and folders once the card is full.
    fn has_room(&self) -> io::Result<()> {
        let is_full = self.capacity.is_some_and(|total| self.used() >= total);
        if is_full { Err(io::ErrorKind::StorageFull.into()) } else { Ok(()) }
    }

    pub fn has(&self, path: &str) -> bool {
        self.root.join(path.trim_start_matches('/')).exists()
    }

    pub fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.root.join(path.trim_start_matches('/'))).unwrap()
    }

    pub fn write(&self, path: &str, text: &str) {
        let at = self.root.join(path.trim_start_matches('/'));
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }

    /// A sparse file of `bytes`.
    pub fn sized(&self, path: &str, bytes: u64) {
        self.write(path, "");
        std::fs::File::options()
            .write(true)
            .open(self.root.join(path.trim_start_matches('/')))
            .unwrap()
            .set_len(bytes)
            .unwrap();
    }

    /// Bytes its files and folders hold.
    pub fn used(&self) -> u64 {
        held(&self.root, self.cluster.unwrap_or(1))
    }

    /// Bytes a file of `size` holds.
    pub fn whole(&self, size: u64) -> u64 {
        size.next_multiple_of(self.cluster.unwrap_or(1))
    }
}

impl Fs for Card {
    fn stat(&self, path: &str) -> io::Result<Found> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Found) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.has_room()?;
        if self.is_index_stuck && path == crate::card::part_path(INDEX) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        match self.capacity {
            Some(total) => capped::File::open(self, total - self.denied, path, (0, size)),
            None => self.inner.create(path, size),
        }
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        match self.capacity {
            Some(total) => capped::File::open(self, total - self.denied, path, (self.stat(path)?.size, size)),
            None => self.inner.append(path, size),
        }
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.has_room()?;
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let crosses = |folder: &str| paths::is_inside(folder, to) && !paths::is_inside(folder, from);
        if self.refused.is_some_and(crosses) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.spaces.fetch_add(1, Ordering::Relaxed);
        if self.is_unread {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let Some(total) = self.capacity else { return self.inner.space() };
        Ok(Space { free: total.saturating_sub(self.used()), total })
    }
    fn cluster(&self) -> Option<u64> {
        self.cluster
    }
}

/// Deletes `paths` into one entry; its id.
pub(super) fn deleted(card: &Card, state: &State, limit: u64, paths: &[&str]) -> Option<u32> {
    let item = |path: &&str| {
        let found = card.stat(path).unwrap();
        Item::stored(Kind::Deleted, path, found.is_folder, found.size)
    };
    let mut keeping = Keeping::plan(card, state, limit, paths.iter().map(item).collect()).unwrap()?;
    (0..paths.len()).for_each(|at| keeping.store(at).unwrap());
    keeping.close(None).unwrap()
}

/// Asks for `needed` bytes at once; what is free then.
pub(super) fn make_room(card: &Card, state: &State, needed: u64) -> io::Result<u64> {
    match Room::plan(card, state, needed, 0).and_then(|room| room.take(needed)) {
        Err(error) if !is_full(&error) => return Err(error),
        _ => {}
    }
    Ok(card.space()?.free)
}

fn last(state: &State) -> String {
    state.with_log_since(0, |mut fresh| {
        fresh.lines.next_back().map_or_default(|line| line.text(lang::Language::DEFAULT.locale()))
    })
}

#[test]
fn a_deleted_file_and_folder_come_back_where_they_were() {
    let (card, state) = Card::new("delete");
    let id = deleted(&card, &state, LIMIT, &["/games/a.txt", "/games/deep"]).unwrap();
    assert!(!card.has("/games/a.txt") && !card.has("/games/deep"));
    assert_eq!(card.read(&format!("{}/{id}/0", dirs::UNDO)), "alpha");
    let listed = entries(&card, &state).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        listed[0].items.iter().map(|item| item.path.as_str()).collect::<Vec<_>>(),
        ["/games/a.txt", "/games/deep"]
    );
    assert!(listed[0].items[1].is_folder && listed[0].touches("/games") && !listed[0].touches("/"));
    let restored = restore(&card, &state, id).unwrap();
    assert_eq!(restored.placed.len(), 2);
    assert!(restored.placed.iter().all(|placed| placed.at == placed.path));
    assert_eq!((card.read("/games/a.txt"), card.read("/games/deep/b.txt")), ("alpha".into(), "beta".into()));
    assert!(entries(&card, &state).unwrap().is_empty() && !card.has(&format!("{}/{id}", dirs::UNDO)));
    assert!(last(&state).ends_with("UNDO 2 items"), "{}", last(&state));
    let gone = restore(&card, &state, id).unwrap_err();
    assert_eq!(Failure::of_io(&gone), Failure::UndoGone);
}

#[test]
fn a_taken_name_restores_beside_with_a_number() {
    let (card, state) = Card::new("taken");
    card.write("/games/.hidden", "dot");
    let id = deleted(&card, &state, LIMIT, &["/games/a.txt", "/games/deep", "/games/.hidden"]).unwrap();
    card.write("/games/a.txt", "new");
    card.write("/games/a (1).txt", "taken too");
    card.write("/games/deep/other.txt", "other");
    card.write("/games/.hidden", "again");
    let restored = restore(&card, &state, id).unwrap();
    let at: Vec<&str> = restored.placed.iter().map(|placed| placed.at.as_str()).collect();
    assert_eq!(at, ["/games/.hidden (1)", "/games/deep (1)", "/games/a (2).txt"]);
    assert_eq!((card.read("/games/a.txt"), card.read("/games/a (2).txt")), ("new".into(), "alpha".into()));
    assert_eq!(card.read("/games/deep (1)/b.txt"), "beta");
    assert_eq!(card.read("/games/.hidden"), "again");
    let beside = |line: &crate::state::Line| {
        line.text(lang::Language::DEFAULT.locale()).ends_with("UNDO /games/a.txt as a (2).txt")
    };
    assert!(state.with_log_since(0, |mut fresh| fresh.lines.any(beside)));
}

#[test]
fn a_restore_makes_the_folders_that_went_missing() {
    let (card, state) = Card::new("parents");
    let id = deleted(&card, &state, LIMIT, &["/games/deep/b.txt"]).unwrap();
    std::fs::remove_dir_all(card.root.join("games")).unwrap();
    let restored = restore(&card, &state, id).unwrap();
    assert_eq!(restored.placed[0].at, "/games/deep/b.txt");
    assert_eq!(card.read("/games/deep/b.txt"), "beta");
}

#[test]
fn a_move_is_recorded_alone_and_moved_back() {
    let (card, state) = Card::new("moved");
    card.inner.rename("/games/deep", "/games/renamed").unwrap();
    let items = vec![Item::moved("/games/deep", "/games/renamed", true)];
    let mut keeping = Keeping::plan(&card, &state, LIMIT, items).unwrap().unwrap();
    keeping.moved(0);
    let id = keeping.close(None).unwrap().unwrap();
    let entry = &entries(&card, &state).unwrap()[0];
    assert_eq!((entry.bytes(), entry.items[0].to.as_deref()), (0, Some("/games/renamed")));
    assert!(!card.has(&format!("{}/{id}/0", dirs::UNDO)));
    restore(&card, &state, id).unwrap();
    assert!(card.has("/games/deep/b.txt") && !card.has("/games/renamed"));
}

#[test]
fn a_moved_file_is_known_by_the_time_the_card_keeps() {
    // FAT drops the odd second.
    for (kept, is_same) in [(2_000_000_000, true), (2_000_000_002, false)] {
        let (card, state) = Card::new("moved-time");
        card.inner.rename("/games/a.txt", "/games/b.txt").unwrap();
        let put = |seconds| {
            let file = std::fs::File::options().write(true).open(card.root.join("games/b.txt")).unwrap();
            file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds)).unwrap();
        };
        put(2_000_000_001);
        let items = vec![Item::moved("/games/a.txt", "/games/b.txt", false)];
        let mut keeping = Keeping::plan(&card, &state, LIMIT, items).unwrap().unwrap();
        keeping.moved(0);
        let id = keeping.close(None).unwrap().unwrap();
        put(kept);
        assert_eq!(restore(&card, &state, id).is_ok_and(|_| card.has("/games/a.txt")), is_same, "{kept}");
    }
}

#[test]
fn nothing_is_kept_while_off_too_large_or_outside_the_card() {
    let (card, state) = Card::new("refused");
    let file = |path: &str, bytes| vec![Item::stored(Kind::Deleted, path, false, bytes)];
    let plan = |items: Vec<Item>, limit| Keeping::plan(&card, &state, limit, items).unwrap().is_some();
    assert!(!plan(file("/games/a.txt", 5), 0));
    assert!(!plan(file("/games/a.txt", LIMIT + 1), LIMIT) && plan(file("/games/a.txt", LIMIT), LIMIT));
    for path in ["/:ctrnand/rw/a", "/3ds/kgb/settings.ini", "/3ds/kgb/undo/1/0", "/Nintendo 3DS/x", "/", "/3ds"] {
        assert!(!plan(file(path, 5), LIMIT), "{path}");
    }
    assert!(!plan(Vec::new(), LIMIT));
    assert!(covers("/3ds/kgb/queue/a.cia") && covers("/roms/nds/a.nds"));
}

#[test]
fn a_failed_move_into_the_space_leaves_the_original() {
    let (mut card, state) = Card::new("refusing");
    card.refused = Some(dirs::UNDO);
    let items = vec![Item::stored(Kind::Deleted, "/games/a.txt", false, 5)];
    let mut keeping = Keeping::plan(&card, &state, LIMIT, items).unwrap().unwrap();
    assert!(keeping.store(0).is_err());
    assert_eq!(keeping.close(None).unwrap(), None);
    assert_eq!(card.read("/games/a.txt"), "alpha");
    assert!(entries(&card, &state).unwrap().is_empty());
    assert_eq!(index::folder(&card).unwrap().ids, Vec::<u32>::new());
}

#[test]
fn a_file_the_space_fails_to_take_is_not_deleted() {
    let (mut card, state) = Card::new("refusing-delete");
    card.refused = Some(dirs::UNDO);
    let items = vec![Item::stored(Kind::Deleted, "/games/a.txt", false, 5)];
    let mut deleting = Deleting::plan(&card, &state, items);
    let refused = deleting.delete(0, "/games/a.txt").unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(card.read("/games/a.txt"), "alpha");
}

#[test]
fn a_replaced_file_is_put_back_when_its_successor_fails() {
    let (card, state) = Card::new("put-back");
    let items = vec![Item::stored(Kind::Replaced, "/games/a.txt", false, 5)];
    let mut keeping = Keeping::plan(&card, &state, LIMIT, items).unwrap().unwrap();
    keeping.store(0).unwrap();
    assert!(!card.has("/games/a.txt"));
    keeping.put_back(0).unwrap();
    assert_eq!(keeping.close(None).unwrap(), None);
    assert_eq!(card.read("/games/a.txt"), "alpha");
}

#[test]
fn a_job_keeps_the_entry_it_made_until_the_entry_leaves() {
    let (card, state) = Card::new("finished");
    let active = state.begin(crate::state::Job::from(crate::state::Kind::Delete), 0, crate::state::Reach::Anywhere);
    let items = vec![Item::stored(Kind::Deleted, "/games/a.txt", false, 5)];
    let mut keeping = Keeping::plan(&card, &state, LIMIT, items).unwrap().unwrap();
    keeping.store(0).unwrap();
    let id = keeping.close(Some(&active.transfer)).unwrap().unwrap();
    active.end(crate::state::JobEnd::Done);
    let undo = |state: &State| match state.finished().last() {
        Some(crate::state::Finished::Job(job)) => job.undo,
        _ => None,
    };
    assert_eq!(undo(&state), Some(id));
    forget(&card, &state, id, Warned::No).unwrap();
    assert_eq!(undo(&state), None);
    assert!(!card.has("/games/a.txt") && !card.has(&format!("{}/{id}", dirs::UNDO)));
    assert!(last(&state).ends_with("DELETE a.txt from the undo space"), "{}", last(&state));
}

#[test]
fn the_newest_change_in_a_folder_is_undone_there() {
    let (card, state) = Card::new("folder");
    deleted(&card, &state, LIMIT, &["/games/a.txt"]).unwrap();
    let newer = deleted(&card, &state, LIMIT, &["/games/deep/b.txt"]).unwrap();
    assert_eq!(restore_in_job(&card, &state, "/elsewhere").unwrap(), None);
    assert!(last(&state).ends_with("UNDO /elsewhere: nothing to undo"), "{}", last(&state));
    restore_in_job(&card, &state, "/games/deep").unwrap().unwrap();
    assert!(card.has("/games/deep/b.txt") && !card.has("/games/a.txt"));
    assert!(entries(&card, &state).unwrap().iter().all(|entry| entry.id != newer));
    let restored = restore_in_job(&card, &state, "/GAMES").unwrap().unwrap();
    assert_eq!(restored.placed[0].path, "/games/a.txt");
    assert!(card.has("/games/a.txt"));
    let titles: Vec<String> = state
        .finished()
        .iter()
        .filter_map(|done| match done {
            crate::state::Finished::Job(job) => Some(job.job.title(lang::Language::DEFAULT.locale())),
            crate::state::Finished::Install(_) => None,
        })
        .collect();
    assert_eq!(titles, ["Undo b.txt", "Undo a.txt"]);
}

#[test]
fn a_damaged_index_is_rebuilt_from_the_entries_records() {
    let (card, state) = Card::new("damaged");
    let first = deleted(&card, &state, LIMIT, &["/games/a.txt"]).unwrap();
    let second = deleted(&card, &state, LIMIT, &["/games/deep"]).unwrap();
    card.write(INDEX, "not an index\n");
    let listed = entries(&card, &state).unwrap();
    assert_eq!(listed.iter().map(|entry| entry.id).collect::<Vec<_>>(), [first, second]);
    assert!(last(&state).contains("READ undo index: rebuilt with 2 entries"), "{}", last(&state));
    assert!(card.read(INDEX).starts_with(&format!("{} undo 1\t", crate::ID)));
    std::fs::remove_file(card.root.join(INDEX.trim_start_matches('/'))).unwrap();
    assert_eq!(entries(&card, &state).unwrap().len(), 2);
    let third = deleted(&card, &state, LIMIT, &["/games"]).unwrap();
    assert!(third > second);
    restore(&card, &state, first).unwrap();
    assert_eq!(card.read("/games/a.txt"), "alpha");
}

#[test]
fn an_index_a_cut_save_set_aside_still_lists_the_moves() {
    let (card, state) = Card::new("index-aside");
    note_moves(&card, &state, vec![Item::moved("/games/a.txt", "/b.txt", false)], None).unwrap();
    let index = |path: &str| card.root.join(path.trim_start_matches('/'));
    std::fs::rename(index(INDEX), index(&crate::card::aside_path(INDEX))).unwrap();
    let deleted_since = deleted(&card, &State::new(Settings::default()), LIMIT, &["/games/deep"]).unwrap();
    let listed = entries(&card, &State::new(Settings::default())).unwrap();
    assert_eq!(listed.iter().map(|entry| entry.id).collect::<Vec<_>>(), [1, deleted_since]);
    assert_eq!(listed[0].items[0].to.as_deref(), Some("/b.txt"));
}

#[test]
fn lines_read_back_as_written_and_bad_ones_fail_the_whole() {
    use super::record::{Book, parse, text};
    let entry = Entry {
        id: 7,
        when: 1_764_000_000,
        items: vec![
            Item { at: 0, ..Item::stored(Kind::Replaced, "/a b/c.txt", false, 12) },
            Item { at: 2, ..Item::moved("/x", "/y z", true) },
        ],
    };
    let written = text(9, [&entry]);
    assert_eq!(parse(&written), Some(Book { next: 9, entries: vec![entry.clone()], held_from: None }));
    for id in crate::card::former::IDS {
        assert_eq!(parse(&written.replacen(crate::ID, id, 1)), parse(&written), "{id}");
    }
    let former_settings = paths::join(&crate::card::former::folder(crate::card::former::IDS[0]), "settings.ini");
    assert_eq!(parse(&written).unwrap().next_id(), 9);
    let bad = [
        written.replace(" undo 1", " undo 2"),
        written.replace("/a b/c.txt", "relative"),
        written.replace("/a b/c.txt", "/3ds/kgb/settings.ini"),
        written.replace("/a b/c.txt", &former_settings),
        written.replacen(crate::ID, "ftpd", 1),
        written.replace("replaced", "lost"),
        written.replace("\t2\t", "\t0\t"),
        written + "6\t0\t1\tdeleted\tf\t1\t/q\t\n",
    ];
    assert!(bad.iter().all(|text| parse(text).is_none()), "{bad:#?}");
}

/// Replaces `path`'s file with `text`, keeping the old; its entry.
fn replaced(card: &Card, state: &State, path: &str, text: &str) -> u32 {
    let size = card.stat(path).unwrap().size;
    let items = vec![Item::stored(Kind::Replaced, path, false, size)];
    let mut keeping = Keeping::plan(card, state, LIMIT, items).unwrap().unwrap();
    keeping.store(0).unwrap();
    card.write(path, text);
    keeping.close(None).unwrap().unwrap()
}

#[test]
fn undoing_a_replace_puts_the_old_file_back_under_its_name() {
    let (card, state) = Card::new("swap");
    let id = replaced(&card, &state, "/games/a.txt", "newer");
    let restored = restore(&card, &state, id).unwrap();
    assert_eq!(restored.placed[0].at, "/games/a.txt");
    assert_eq!(card.read("/games/a.txt"), "alpha");
    // The newer file waits, to undo the undo.
    let swapped = restored.kept.unwrap();
    restore(&card, &state, swapped).unwrap();
    assert_eq!(card.read("/games/a.txt"), "newer");
    assert!(!card.has("/games/a (1).txt"));
}

#[test]
fn a_replace_undone_without_room_for_the_newer_file_lands_beside() {
    let (card, state) = Card::new("swap-off");
    let id = replaced(&card, &state, "/games/a.txt", "newer");
    state.set_settings(Settings { undo_space: crate::config::UndoSpace::OFF, ..Settings::default() });
    let restored = restore(&card, &state, id).unwrap();
    assert_eq!((restored.placed[0].at.as_str(), restored.kept), ("/games/a (1).txt", None));
    assert_eq!((card.read("/games/a.txt"), card.read("/games/a (1).txt")), ("newer".into(), "alpha".into()));
}

#[test]
fn undo_job_records_moved_pairs_for_restored_moves_and_clashes() {
    let (card, state) = Card::new("undo-moved-job");
    card.inner.rename("/games/deep", "/games/moved_dir").unwrap();
    let items = vec![Item::moved("/games/deep", "/games/moved_dir", true)];
    let mut keeping = Keeping::plan(&card, &state, LIMIT, items).unwrap().unwrap();
    keeping.moved(0);
    keeping.close(None).unwrap().unwrap();

    // Create a clash at /games/deep so restore lands beside.
    card.write("/games/deep/fresh.txt", "fresh");
    let restored = restore_in_job(&card, &state, "/games").unwrap().unwrap();
    assert_eq!(restored.moved, [("/games/moved_dir".into(), "/games/deep (1)".into())]);
    let Some(crate::state::Finished::Job(ended)) = state.finished().pop() else {
        panic!("expected finished undo job");
    };
    assert_eq!(ended.job.kind, crate::state::Kind::Undo);
    assert_eq!(ended.moved, [("/games/moved_dir".into(), "/games/deep (1)".into())]);

    // Restoring a deleted file records no moved pairs.
    deleted(&card, &state, LIMIT, &["/games/a.txt"]).unwrap();
    let restored_del = restore_in_job(&card, &state, "/games").unwrap().unwrap();
    assert!(restored_del.moved.is_empty());
    let Some(crate::state::Finished::Job(del_ended)) = state.finished().pop() else {
        panic!("expected finished delete-undo job");
    };
    assert!(del_ended.moved.is_empty());
}
