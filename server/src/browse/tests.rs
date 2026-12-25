mod checked;

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use super::*;
use crate::card;
use crate::config::Settings;
use crate::host::HostFs;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};
use crate::state::{Job, JobEnd, Kind, Reach, State, Subject};
use crate::storage::DIRS_FILE;
use crate::tests::waiting::{PATIENCE, is_silent};

fn card_dir(name: &str) -> HostFs {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/browse-unit").join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    HostFs::new(&root).unwrap()
}

fn put(fs: &HostFs, path: &str, bytes: &[u8]) {
    let parent = paths::parent(path);
    if parent != "/" {
        card::ensure_dirs(fs, parent).unwrap();
    }
    let mut file = fs.create(path, Some(bytes.len() as u64)).unwrap();
    file.write(bytes).unwrap();
    file.finish().unwrap();
}

fn is_wav(name: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wav") || ext.eq_ignore_ascii_case("mp3"))
}

struct FailingDirsFs {
    card: HostFs,
    fail: AtomicBool,
    kind: io::ErrorKind,
}

impl Fs for FailingDirsFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.card.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.card.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        if path == DIRS_FILE && self.fail.load(Ordering::Relaxed) {
            return Err(io::Error::from(self.kind));
        }
        self.card.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.card.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.card.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.card.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.card.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.card.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.card.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.card.space()
    }
}

#[test]
fn visible_first_planner_orders_cursor_visible_below_then_above() {
    let viewport = Viewport { cursor: 7, first: 4, visible: 8 };
    let all = plan_batch(16, viewport, 16, |_| true);
    let expected = [7, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 0, 1, 2, 3];
    assert_eq!(all, expected);

    // Compact micro-batches pick cursor and visible rows first.
    let first_batch = plan_batch(16, viewport, 6, |_| true);
    assert_eq!(first_batch, [7, 4, 5, 6, 8, 9]);

    // Skipping already-measured rows advances cleanly without duplicates.
    let second_batch = plan_batch(16, viewport, 6, |idx| !first_batch.contains(&idx));
    assert_eq!(second_batch, [10, 11, 12, 13, 14, 15]);
    let third_batch = plan_batch(16, viewport, 6, |idx| !first_batch.contains(&idx) && !second_batch.contains(&idx));
    assert_eq!(third_batch, [0, 1, 2, 3]);

    // Cursor outside visible window still comes first without duplicating.
    let out_of_view = Viewport { cursor: 14, first: 2, visible: 4 };
    let picked = plan_batch(16, out_of_view, 8, |_| true);
    assert_eq!(picked, [14, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn run_batch_honours_cancel_and_time_budget() {
    let cancel = AtomicBool::new(false);
    let items: Vec<usize> = (0..10).collect();
    let results = run_batch(items, Duration::MAX, &cancel, |n| {
        if n == 2 {
            cancel.store(true, Ordering::Relaxed);
        }
        Some(n * 10)
    });
    assert_eq!(results, [0, 10, 20]);

    // Tight zero budget still processes one item and stops early.
    let never = AtomicBool::new(false);
    let one = run_batch(vec![1, 2, 3], Duration::ZERO, &never, Some);
    assert_eq!(one, [1]);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn give_way_until_cancelled_exits_immediately_during_active_write() {
    let state = State::new(Settings::default());
    let writing = state.begin(Job::new(Kind::Upload, Subject::Path("/cias/big.cia".into())), 1, Reach::Anywhere);
    let cancel = Arc::new(AtomicBool::new(false));
    let (stop, (gave_way, ways)) = (cancel.clone(), mpsc::channel());
    let reader = thread::spawn(move || gave_way.send(give_way_until_cancelled(&state, &stop)).unwrap());
    assert!(is_silent(&ways), "it gives way while a file is written");
    cancel.store(true, Ordering::Relaxed);
    assert_eq!(ways.recv_timeout(PATIENCE), Ok(true), "stalled behind active write");
    reader.join().unwrap();
    writing.end(JobEnd::Done);
}

#[test]
fn folder_cache_bounds_by_count_and_weight_with_case_insensitive_lru() {
    let mut cache = FolderCache::new(2, 100);
    cache.keep("/music/Alpha".into(), 1u32, 40);
    cache.keep("/music/Beta".into(), 2u32, 40);
    assert_eq!(cache.find("/MUSIC/alpha"), Some(1));
    cache.keep("/music/Gamma".into(), 3u32, 40);
    assert_eq!(cache.len(), 2);
    assert!(cache.has("/music/Alpha") && !cache.has("/music/Beta") && cache.has("/music/Gamma"));

    // Weight overflow evicts oldest entry.
    cache.keep("/music/Delta".into(), 4u32, 80);
    assert_eq!(cache.len(), 1);
    assert!(cache.has("/music/Delta"));
}

#[test]
fn dir_stats_cache_round_trips_crc32_and_protects_disk_on_transient_error() {
    let base = card_dir("dirs-crc-transient");
    let cache = DirStatsCache::default();
    cache.load(&base);
    let epoch = cache.epoch();
    let gta = DirStats {
        direct_songs: 1,
        recursive_songs: 821,
        direct_items: 5,
        is_capped: false,
        is_complete: true,
        is_dirty: false,
    };
    cache.put_walked("/music/GTA".into(), gta, epoch);
    // Dirty entries stay in memory, omitted from clean save.
    cache.put_walked("/music/Stale".into(), DirStats { is_dirty: true, ..gta }, epoch);
    // Non-SD storages stay in RAM only.
    cache.put_walked("/:ctrnand/rw".into(), DirStats { direct_items: 4, ..DirStats::default() }, epoch);
    assert!(cache.save(&base).unwrap());

    let reloaded = DirStatsCache::default();
    reloaded.load(&base);
    assert_eq!(reloaded.find("/MUSIC/gta"), Some(gta));
    assert_eq!(reloaded.find("/music/Stale"), None);
    assert_eq!(reloaded.find("/:ctrnand/rw"), None);

    // Corrupt CRC triggers clean rebuild.
    let mut raw = card::read_capped(&base, DIRS_FILE, 1 << 20).unwrap();
    let idx = raw.len() - 2;
    raw[idx] = if raw[idx] == b'0' { b'1' } else { b'0' };
    put(&base, DIRS_FILE, &raw);
    let corrupt = DirStatsCache::default();
    corrupt.load(&base);
    assert!(corrupt.is_empty() && corrupt.is_dirty());

    // Restore valid file and test transient I/O error protection.
    assert!(reloaded.find("/music/GTA").is_some());
    reloaded.apply_upload("/music/GTA/extra.mp3", true);
    assert!(reloaded.save(&base).unwrap());
    let before = card::read_capped(&base, DIRS_FILE, 1 << 20).unwrap();

    let faulty = FailingDirsFs { card: base, fail: AtomicBool::new(true), kind: io::ErrorKind::ResourceBusy };
    let guarded = DirStatsCache::default();
    guarded.load(&faulty);
    assert!(!guarded.is_loaded());
    guarded.put_walked(
        "/music/Rock".into(),
        DirStats { recursive_songs: 3, is_complete: true, ..DirStats::default() },
        0,
    );
    assert!(!guarded.save(&faulty).unwrap(), "unloaded cache never wipes disk");
    assert_eq!(card::read_capped(&faulty.card, DIRS_FILE, 1 << 20).unwrap(), before);

    faulty.fail.store(false, Ordering::Relaxed);
    assert!(guarded.flush(&faulty).unwrap());
    let final_check = DirStatsCache::default();
    final_check.load(&faulty.card);
    assert_eq!(final_check.find("/music/GTA").unwrap().recursive_songs, 822);
    assert_eq!(final_check.find("/music/Rock").unwrap().recursive_songs, 3);
}

#[test]
fn surgical_deltas_and_reconcile_bubble_without_dirtying_ancestors() {
    let cache = DirStatsCache::default();
    let epoch = cache.epoch();
    cache.put_walked(
        "/music".into(),
        DirStats { direct_songs: 2, recursive_songs: 10, direct_items: 3, is_complete: true, ..DirStats::default() },
        epoch,
    );
    cache.put_walked(
        "/music/GTA".into(),
        DirStats { direct_songs: 0, recursive_songs: 8, direct_items: 2, is_complete: true, ..DirStats::default() },
        epoch,
    );
    cache.put_walked(
        "/music/GTA/Radio".into(),
        DirStats { direct_songs: 8, recursive_songs: 8, direct_items: 8, is_complete: true, ..DirStats::default() },
        epoch,
    );

    // Single-file song upload updates all ancestors in O(depth).
    let before_up = cache.epoch();
    cache.apply_upload("/music/GTA/Radio/new.mp3", true);
    assert!(cache.epoch() > before_up);
    assert_eq!(
        cache.find("/music/GTA/Radio").unwrap(),
        DirStats {
            direct_songs: 9,
            recursive_songs: 9,
            direct_items: 9,
            is_capped: false,
            is_complete: true,
            is_dirty: false,
        }
    );
    assert_eq!(cache.find("/music/GTA").unwrap().recursive_songs, 9);
    assert_eq!(cache.find("/music/GTA").unwrap().direct_items, 2);
    assert_eq!(cache.find("/music").unwrap().recursive_songs, 11);
    assert!(!cache.find("/music").unwrap().is_dirty);

    // Non-song upload touches only immediate parent direct_items.
    let before_non_song = cache.epoch();
    cache.apply_upload("/music/GTA/Radio/cover.jpg", false);
    assert!(cache.epoch() > before_non_song);
    assert_eq!(cache.find("/music/GTA/Radio").unwrap().direct_items, 10);
    assert_eq!(cache.find("/music/GTA/Radio").unwrap().recursive_songs, 9);
    assert_eq!(cache.find("/music").unwrap().recursive_songs, 11);

    // Single-file song delete decrements cleanly.
    cache.apply_delete("/music/GTA/Radio/new.mp3", true, false);
    assert_eq!(cache.find("/music/GTA/Radio").unwrap().recursive_songs, 8);
    assert_eq!(cache.find("/music/GTA/Radio").unwrap().direct_items, 9);
    assert_eq!(cache.find("/music/GTA").unwrap().recursive_songs, 8);
    assert_eq!(cache.find("/music").unwrap().recursive_songs, 10);

    // External PC SD edit self-heals via direct reconciliation.
    cache.reconcile_direct("/music/GTA/Radio", 11, 12, false, cache.epoch());
    assert_eq!(cache.find("/music/GTA/Radio").unwrap().recursive_songs, 11);
    assert_eq!(cache.find("/music/GTA").unwrap().recursive_songs, 11);
    assert_eq!(cache.find("/music").unwrap().recursive_songs, 13);

    // Bulk dirty marks target subtree and ancestors while preserving counts.
    cache.put_walked(
        "/music/Rock".into(),
        DirStats { direct_songs: 4, recursive_songs: 4, direct_items: 4, is_complete: true, ..DirStats::default() },
        cache.epoch(),
    );
    cache.mark_dirty_tree("/music/GTA");
    assert!(cache.find("/music").unwrap().is_dirty);
    assert_eq!(cache.find("/music").unwrap().recursive_songs, 13, "last count stays visible");
    assert!(cache.find("/music/GTA").unwrap().is_dirty);
    assert!(cache.find("/music/GTA/Radio").unwrap().is_dirty);
    assert!(!cache.find("/music/Rock").unwrap().is_dirty, "unrelated sibling stays clean");
}

#[test]
fn iterative_tree_walk_ticks_incrementally_caches_subtrees_and_cancels() {
    let fs = card_dir("tree-walk-tick");
    for station in 0..12 {
        put(&fs, &format!("/music/GTA/Station{station:02}/a.wav"), b"x");
        put(&fs, &format!("/music/GTA/Station{station:02}/b.wav"), b"x");
    }
    let cache = DirStatsCache::default();
    let cancel = AtomicBool::new(false);
    let mut walk = TreeWalk::new("/music/GTA".into(), cache.epoch(), is_wav);

    // First step ticks partially after TREE_STEP_DIRS directories.
    let first = walk.step(&fs, &cache, &cancel, None, &|| false, Duration::MAX);
    let WalkProgress::Tick { songs, is_capped } = first else { panic!("expected partial tick, got {first:?}") };
    assert!(songs > 0 && songs < 24 && !is_capped, "partial count {songs}");

    // Stepping to completion settles to 24 and populates child caches.
    let final_stats = loop {
        match walk.step(&fs, &cache, &cancel, None, &|| false, Duration::MAX) {
            WalkProgress::Tick { .. } => {}
            WalkProgress::Done(stats) => break stats,
            other => panic!("unexpected {other:?}"),
        }
    };
    assert_eq!((final_stats.recursive_songs, final_stats.direct_items, final_stats.is_complete), (24, 12, true));
    assert_eq!(cache.find("/music/GTA/Station00").unwrap().recursive_songs, 2);

    // Cancellation stops mid-walk without caching partial stats.
    let cache2 = DirStatsCache::default();
    let stop = AtomicBool::new(false);
    let calls = AtomicUsize::new(0);
    let cancelled = count_recursive(&fs, "/music/GTA", &cache2, is_wav, &stop, &|| {
        if calls.fetch_add(1, Ordering::Relaxed) >= 2 {
            stop.store(true, Ordering::Relaxed);
            return true;
        }
        false
    });
    assert_eq!(cancelled, WalkProgress::Cancelled);
    assert_eq!(cache2.find("/music/GTA"), None, "cancelled root never cached");
}

#[test]
fn folder_delete_new_folder_prefix_guard_epoch_and_reconcile_edge_cases() {
    let cache = DirStatsCache::default();
    let epoch = cache.epoch();
    let full = |direct_songs, recursive_songs, direct_items| DirStats {
        direct_songs,
        recursive_songs,
        direct_items,
        is_capped: false,
        is_complete: true,
        is_dirty: false,
    };
    cache.put_walked("/music".into(), full(0, 9, 3), epoch);
    cache.put_walked("/music/Rock".into(), full(4, 4, 4), epoch);
    cache.put_walked("/music/Rock2".into(), full(5, 5, 5), epoch);

    // Deleting /music/Rock keeps /music/Rock2 intact and decrements /music.
    let stale_epoch = cache.epoch();
    cache.apply_delete("/music/Rock", false, true);
    assert!(cache.epoch() > stale_epoch);
    assert_eq!(cache.find("/music/Rock"), None);
    assert_eq!(cache.find("/music/Rock2"), Some(full(5, 5, 5)));
    assert_eq!(cache.find("/music").unwrap().recursive_songs, 5);
    assert_eq!(cache.find("/music").unwrap().direct_items, 2);
    assert!(!cache.find("/music").unwrap().is_dirty);

    // Stale pre-mutation epoch cannot overwrite post-mutation delta.
    cache.put_walked("/music".into(), full(0, 99, 99), stale_epoch);
    assert_eq!(cache.find("/music").unwrap().recursive_songs, 5);

    // Deleting a capped folder removes it and marks ancestors dirty.
    let capped = DirStats { is_capped: true, ..full(10, 2000, 10) };
    cache.put_walked("/music/Huge".into(), capped, cache.epoch());
    cache.apply_delete("/music/Huge", false, true);
    assert_eq!(cache.find("/music/Huge"), None);
    assert!(cache.find("/music").unwrap().is_dirty);

    // New folder inserts empty complete stats and bumps parent items.
    let before_new = cache.epoch();
    cache.apply_new_folder("/music/Fresh");
    assert!(cache.epoch() > before_new);
    assert_eq!(cache.find("/music/Fresh"), Some(full(0, 0, 0)));
    assert_eq!(cache.find("/music").unwrap().direct_items, 2);

    // Incomplete leaf reconcile marks parent dirty instead of trusting zero.
    let cache2 = DirStatsCache::default();
    let ep = cache2.epoch();
    cache2.put_walked("/music".into(), full(0, 2, 1), ep);
    cache2.put_walked(
        "/music/Sub".into(),
        DirStats { direct_songs: 1, recursive_songs: 1, direct_items: 1, is_complete: false, ..DirStats::default() },
        ep,
    );
    cache2.reconcile_direct("/music/Sub", 3, 3, false, ep);
    assert!(cache2.find("/music").unwrap().is_dirty);

    // Subfolder direct item change needs a walk until settle bubbles.
    let cache3 = DirStatsCache::default();
    let ep = cache3.epoch();
    cache3.put_walked("/music".into(), full(0, 2, 1), ep);
    cache3.put_walked("/music/Radios".into(), full(0, 2, 1), ep);
    cache3.reconcile_direct("/music/Radios", 0, 2, true, ep);
    assert!(cache3.kept("/music/Radios").unwrap().needs_walk);
    assert_eq!(cache3.direct_items("/music/Radios"), Some(2));
    cache3.settle_folder("/music/Radios", full(0, 3, 2), cache3.epoch());
    assert!(!cache3.kept("/music/Radios").unwrap().needs_walk);
    assert_eq!(cache3.find("/music").unwrap().recursive_songs, 3);
}

#[test]
fn tree_walk_list_failure_on_root_or_child_never_caches_zero() {
    struct FailListFs {
        card: HostFs,
        blocked: &'static str,
    }
    impl Fs for FailListFs {
        fn stat(&self, path: &str) -> io::Result<Entry> {
            self.card.stat(path)
        }
        fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
            if path == self.blocked {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            self.card.list(path, each)
        }
        fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
            self.card.open(path)
        }
        fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
            self.card.create(path, size)
        }
        fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
            self.card.append(path, size)
        }
        fn mkdir(&self, path: &str) -> io::Result<()> {
            self.card.mkdir(path)
        }
        fn remove_file(&self, path: &str) -> io::Result<()> {
            self.card.remove_file(path)
        }
        fn remove_dir(&self, path: &str) -> io::Result<()> {
            self.card.remove_dir(path)
        }
        fn rename(&self, from: &str, to: &str) -> io::Result<()> {
            self.card.rename(from, to)
        }
        fn space(&self) -> io::Result<Space> {
            self.card.space()
        }
    }

    let cancel = AtomicBool::new(false);
    let root_card = card_dir("tree-walk-fail-root");
    put(&root_card, "/music/Radios/Good/a.wav", b"x");
    let fail_root = FailListFs { card: root_card, blocked: "/music/Radios" };
    let cache_root = DirStatsCache::default();
    assert_eq!(
        count_recursive(&fail_root, "/music/Radios", &cache_root, is_wav, &cancel, &|| false),
        WalkProgress::Failed
    );
    assert_eq!(cache_root.find("/music/Radios"), None);

    let child_card = card_dir("tree-walk-fail-child");
    put(&child_card, "/music/Radios/Good/a.wav", b"x");
    put(&child_card, "/music/Radios/Bad/b.wav", b"x");
    let fail_child = FailListFs { card: child_card, blocked: "/music/Radios/Bad" };
    let cache_child = DirStatsCache::default();
    // An earlier run could still read them.
    for path in ["/music/Radios/Bad", "/music/Radios", "/music"] {
        let kept = DirStats { recursive_songs: 1, is_complete: true, ..DirStats::default() };
        cache_child.settle_folder(path, kept, cache_child.epoch());
    }
    cache_child.mark_dirty_ancestors("/music/Radios/Bad");
    assert_eq!(
        count_recursive(&fail_child, "/music/Radios", &cache_child, is_wav, &cancel, &|| false),
        WalkProgress::Failed
    );
    assert_eq!(cache_child.find("/music/Radios"), None, "parent not poisoned with partial count");
    assert_eq!(cache_child.find("/music/Radios/Bad"), None, "failed child not cached as zero");
}
