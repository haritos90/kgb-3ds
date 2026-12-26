use super::*;
use crate::host::HostFs;

const BOTH: Wanted = Wanted { has_times: true, has_items: true };

fn entry(name: &str, size: u64) -> Entry {
    Entry { name: name.into(), is_folder: false, size, mtime: None, is_hidden: false }
}

fn folder(name: &str) -> Entry {
    Entry { is_folder: true, ..entry(name, 0) }
}

fn found(name: &str, mtime: Option<u64>, items: Option<usize>) -> Detail {
    Detail { name: name.into(), mtime, is_timed: true, items }
}

fn names(asks: &[Ask]) -> Vec<&str> {
    asks.iter().map(|ask| ask.name.as_str()).collect()
}

/// Details of `entries`, each read as `mtime`.
fn read_as(entries: &[Entry], mtime: u64) -> Details {
    let mut details = Details::default();
    let asks = details.missing(entries, BOTH, Instant::now()).unwrap();
    details.merge(asks.iter().map(|ask| found(&ask.name, Some(mtime), None)).collect(), BOTH, entries);
    details
}

#[test]
fn details_arrive_in_batches_and_fill_the_list() {
    let mut entries: Vec<Entry> = (0..30).map(|i| entry(&format!("{i}.log"), 9)).collect();
    let mut details = Details::default();
    let now = Instant::now();
    let first = details.missing(&entries, BOTH, now).unwrap();
    assert_eq!(first.len(), DETAILS_BATCH);
    details.merge(first.iter().map(|ask| found(&ask.name, Some(100), None)).collect(), BOTH, &entries);
    details.apply(&mut entries);
    assert!(entries[..DETAILS_BATCH].iter().all(|entry| entry.mtime == Some(100)));
    let rest = details.missing(&entries, BOTH, now).unwrap();
    assert_eq!(names(&rest), ["24.log", "25.log", "26.log", "27.log", "28.log", "29.log"]);
    details.merge(rest.iter().map(|ask| found(&ask.name, None, None)).collect(), BOTH, &entries);
    details.apply(&mut entries);
    assert_eq!(details.missing(&entries, BOTH, now), None);
    assert!(details.is_unknown(&entries[29]) && !details.is_unknown(&entries[0]));
}

#[test]
fn folders_are_counted_only_while_sizes_show() {
    let entries = vec![folder("roms"), entry("a.txt", 1)];
    let mut details = Details::default();
    let sizes = Wanted { has_times: false, has_items: true };
    let asks = details.missing(&entries, sizes, Instant::now()).unwrap();
    assert_eq!(asks, [Ask { name: "roms".into(), is_folder: true, needs_time: false }]);
    details.merge(vec![found("roms", None, Some(3))], sizes, &entries);
    assert_eq!((details.items(&entries[0]), details.is_unknown(&entries[0])), (Some(3), false));
    // A batch read for other columns is left out.
    details.merge(vec![found("a.txt", Some(5), None)], BOTH, &entries);
    assert_eq!(details.missing(&entries, sizes, Instant::now()), None);
    // Showing dates too reads everything again.
    assert_eq!(names(&details.missing(&entries, BOTH, Instant::now()).unwrap()), ["roms", "a.txt"]);
    assert_eq!(details.items(&entries[0]), None);
    assert_eq!(details.missing(&entries, Wanted::default(), Instant::now()), None);
}

#[test]
fn a_job_that_could_not_start_is_asked_again() {
    let entries = vec![entry("a.txt", 1)];
    let mut details = Details::default();
    let now = Instant::now();
    details.fail(now);
    assert_eq!(details.missing(&entries, BOTH, now), None);
    assert_eq!(names(&details.missing(&entries, BOTH, now + RETRY_PAUSE).unwrap()), ["a.txt"]);
}

#[test]
fn a_changed_size_asks_again() {
    let mut entries = vec![entry("a.txt", 1)];
    let mut details = read_as(&entries, 5);
    entries[0].size = 2;
    details.apply(&mut entries);
    assert_eq!((entries[0].mtime, details.is_unknown(&entries[0])), (None, false));
    assert_eq!(names(&details.missing(&entries, BOTH, Instant::now()).unwrap()), ["a.txt"]);
}

#[test]
fn folders_left_lately_keep_their_details() {
    let small: Vec<Entry> = (0..10).map(|i| entry(&format!("{i}.cia"), i)).collect();
    let mut recent = Recent::default();
    recent.keep("/a".into(), read_as(&small, 7));
    let mut back = small.clone();
    let mut details = recent.take("/a").unwrap();
    details.apply(&mut back);
    assert!(back.iter().all(|entry| entry.mtime == Some(7)) && !recent.has("/a"));
    assert_eq!(details.missing(&back, BOTH, Instant::now()), None);
    // A changed entry alone is read again.
    back[3].size = 99;
    back[3].mtime = None;
    details.apply(&mut back);
    assert_eq!(names(&details.missing(&back, BOTH, Instant::now()).unwrap()), ["3.cia"]);
    recent.keep("/empty".into(), Details::default());
    assert!(!recent.has("/empty"));
    // A file written below a kept folder makes it forgotten.
    ["/a", "/a/b", "/c"].into_iter().for_each(|folder| recent.keep(folder.into(), read_as(&small, 7)));
    recent.forget("/a/b/new.cia");
    assert!(!recent.has("/a") && !recent.has("/a/b") && recent.has("/c"));
}

#[test]
fn the_kept_folders_stay_within_their_bounds() {
    let small: Vec<Entry> = (0..10).map(|i| entry(&format!("{i}.cia"), i)).collect();
    let mut recent = Recent::default();
    for i in 0..=RECENT_FOLDERS {
        recent.keep(format!("/f{i}"), read_as(&small, 1));
    }
    assert!(!recent.has("/f0") && recent.has("/f1") && recent.has(&format!("/f{RECENT_FOLDERS}")));
    let many: Vec<Entry> = (0..RECENT_ENTRIES - 50).map(|i| entry(&format!("{i}"), 1)).collect();
    let mut big = Details::default();
    while let Some(asks) = big.missing(&many, BOTH, Instant::now()) {
        big.merge(asks.iter().map(|ask| found(&ask.name, Some(1), None)).collect(), BOTH, &many);
    }
    recent.keep("/big".into(), big);
    assert!(recent.has("/big") && recent.total_entries() <= RECENT_ENTRIES);
    assert_eq!(recent.len(), 6);
    let larger: Vec<Entry> = (0..=RECENT_ENTRIES).map(|i| entry(&format!("{i}"), 1)).collect();
    let mut huge = Details::default();
    while let Some(asks) = huge.missing(&larger, BOTH, Instant::now()) {
        huge.merge(asks.iter().map(|ask| found(&ask.name, Some(1), None)).collect(), BOTH, &larger);
    }
    recent.keep("/big".into(), huge);
    assert!(!recent.has("/big"));
    recent.clear();
    assert!(!recent.has("/f1"));
}

#[test]
fn reads_times_and_counts_from_the_card() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/files-unit/details");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("a/deep")).unwrap();
    std::fs::write(root.join("a/one.bin"), b"one").unwrap();
    std::fs::write(root.join("a/deep/two.txt"), b"two").unwrap();
    let fs = HostFs::new(&root).unwrap();
    let ask = |name: &str| Ask { name: name.into(), is_folder: name == "deep", needs_time: true };
    let asks = ["one.bin", "deep", "missing"].map(ask);
    let both = read(&fs, "/a", asks.to_vec(), BOTH);
    let times: Vec<bool> = both.iter().map(|detail| detail.mtime.is_some()).collect();
    assert_eq!(times, [true, true, false]);
    assert_eq!(both.iter().map(|detail| detail.items).collect::<Vec<_>>(), [None, Some(1), None]);
    let times_only = read(&fs, "/a", asks.to_vec(), Wanted { has_times: true, has_items: false });
    assert_eq!(times_only[1].items, None);
}

#[test]
fn visible_first_details_prioritize_viewport_reuse_dirs_and_respect_cancel() {
    let entries: Vec<Entry> = (0..12).map(|i| entry(&format!("{i:02}.log"), 9)).collect();
    let mut details = Details::default();
    let dirs = DirStatsCache::default();
    let viewport = Viewport { cursor: 7, first: 5, visible: 4 };
    let first = details.missing_visible("/logs", &entries, BOTH, viewport, &dirs, Instant::now()).unwrap();
    assert_eq!(names(&first), ["07.log", "05.log", "06.log", "08.log", "09.log", "10.log"]);

    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/files-unit/details-cancel");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("a/sub")).unwrap();
    std::fs::write(root.join("a/sub/x.wav"), b"x").unwrap();
    let fs = HostFs::new(&root).unwrap();
    let cancel = AtomicBool::new(false);
    let asks = vec![Ask { name: "sub".into(), is_folder: true, needs_time: true }];
    let is_wav = |name: &str| std::path::Path::new(name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("wav"));
    let pause = || false;
    let read_ctx =
        DetailRead { folder: "/a", wanted: BOTH, dirs: &dirs, is_song: is_wav, cancel: &cancel, give_way: &pause };
    let batch = read_cancellable(&fs, asks.clone(), &read_ctx);
    assert_eq!(batch.len(), 1);
    assert_eq!((batch[0].items, batch[0].mtime.is_some()), (Some(1), true));
    let counted_only = vec![Ask { needs_time: false, ..asks[0].clone() }];
    let counted = Detail { is_timed: false, ..found("sub", None, Some(1)) };
    assert_eq!(read_cancellable(&fs, counted_only, &read_ctx), [counted], "its time is known");
    assert_eq!(dirs.direct_items("/a/sub"), Some(1));

    // Cancelled batch stops immediately with no results.
    cancel.store(true, Ordering::Relaxed);
    assert!(read_cancellable(&fs, asks, &read_ctx).is_empty());

    // Surgical forget_file keeps sibling entries and unrelated folders intact.
    let mut recent = Recent::default();
    let files_list = vec![entry("a.txt", 1), entry("b.txt", 1)];
    recent.keep("/music/GTA".into(), read_as(&files_list, 10));
    recent.keep("/music/Other".into(), read_as(&files_list, 10));
    recent.forget_file("/music/GTA/a.txt");
    assert!(recent.has("/music/GTA") && recent.has("/music/Other"));
    let mut gta = recent.take("/music/GTA").unwrap();
    let missing = gta.missing(&files_list, BOTH, Instant::now()).unwrap();
    assert_eq!(names(&missing), ["a.txt"]);

    // Forgetting folder items re-fetches instead of leaving count blank.
    let sub = vec![folder("sub")];
    let sizes = Wanted { has_times: false, has_items: true };
    let mut dir_details = Details::default();
    let asks = dir_details.missing(&sub, sizes, Instant::now()).unwrap();
    dir_details.merge(vec![found(&asks[0].name, None, Some(3))], sizes, &sub);
    assert_eq!(dir_details.items(&sub[0]), Some(3));
    dir_details.forget_folder_items("sub");
    assert_eq!(dir_details.items(&sub[0]), None);
    assert!(!dir_details.is_items_unknown(&sub[0]));
    let refetched = dir_details.missing(&sub, sizes, Instant::now()).unwrap();
    assert_eq!(names(&refetched), ["sub"]);
}

#[test]
fn a_folder_counted_again_keeps_the_time_known() {
    let mut entries = vec![folder("sub")];
    let (mut details, dirs) = (Details::default(), DirStatsCache::default());
    let viewport = Viewport { cursor: 0, first: 0, visible: 8 };
    let ask = |details: &mut Details, entries: &[Entry]| {
        details.missing_visible("/a", entries, BOTH, viewport, &dirs, Instant::now()).expect("a row is due").remove(0)
    };
    assert!(ask(&mut details, &entries).needs_time);
    details.merge(vec![found("sub", Some(5), Some(1))], BOTH, &entries);
    details.look_again();
    assert!(!ask(&mut details, &entries).needs_time, "known, though not filled in");
    details.fill(&mut entries);
    assert!(!ask(&mut details, &entries).needs_time);
    details.merge(vec![found("sub", None, Some(2))], BOTH, &entries);

    // Listed anew, the entry has no time of its own.
    let mut anew = vec![folder("sub")];
    details.apply(&mut anew);
    assert_eq!((anew[0].mtime, details.items(&anew[0])), (Some(5), Some(2)));

    // Other columns forget what is known, not the entry's time.
    let sizes = Wanted { has_times: false, has_items: true };
    details.missing_visible("/a", &anew, sizes, viewport, &dirs, Instant::now());
    assert!(!ask(&mut details, &anew).needs_time);
    details.merge(vec![found("sub", None, Some(2))], BOTH, &anew);
    let mut last = vec![folder("sub")];
    details.apply(&mut last);
    assert_eq!(last[0].mtime, Some(5));
}

#[test]
fn a_time_not_asked_for_is_asked_once_the_entry_has_none() {
    let (mut details, dirs) = (Details::default(), DirStatsCache::default());
    let viewport = Viewport { cursor: 0, first: 0, visible: 8 };
    let needs_time = |details: &mut Details, entry: Entry| {
        details.missing_visible("/a", &[entry], BOTH, viewport, &dirs, Instant::now()).map(|asks| asks[0].needs_time)
    };
    assert_eq!(needs_time(&mut details, Entry { mtime: Some(5), ..folder("sub") }), Some(false));
    // The folder is listed anew before the answer comes.
    let answer = Detail { is_timed: false, ..found("sub", None, Some(2)) };
    details.merge(vec![answer], BOTH, &[folder("sub")]);
    assert!(!details.is_unknown(&folder("sub")));
    assert_eq!(needs_time(&mut details, folder("sub")), Some(true));
    details.merge(vec![found("sub", None, Some(2))], BOTH, &[folder("sub")]);
    assert!(details.is_unknown(&folder("sub")), "the card gave none");
    assert_eq!(needs_time(&mut details, folder("sub")), None);
}

#[test]
fn an_entry_the_card_gives_no_time_for_is_asked_once_a_visit() {
    let entries = [folder("sub"), folder("unread"), entry("a.txt", 1)];
    let (mut details, dirs) = (Details::default(), DirStatsCache::default());
    let viewport = Viewport { cursor: 0, first: 0, visible: 8 };
    let mut visit = |items| {
        details.look_again();
        let asks = details.missing_visible("/a", &entries, BOTH, viewport, &dirs, Instant::now()).unwrap();
        let answer = |ask: &Ask| {
            let items = (ask.name == "sub").then_some(items);
            Detail { is_timed: ask.needs_time, ..found(&ask.name, None, items) }
        };
        details.merge(asks.iter().map(answer).collect(), BOTH, &entries);
        assert!(!details.has_pending("/a", &entries, BOTH, viewport, &dirs));
        assert_eq!(details.missing_visible("/a", &entries, BOTH, viewport, &dirs, Instant::now()), None);
        assert!(entries.iter().all(|entry| details.is_unknown(entry)));
        assert_eq!((details.items(&entries[0]), details.items(&entries[1])), (Some(items), None));
        asks.len()
    };
    assert_eq!([visit(2), visit(3), visit(3)], [3, 2, 2]);
}

#[test]
fn a_kept_count_is_checked_on_screen_only_and_once() {
    const SIZES: Wanted = Wanted { has_times: false, has_items: true };
    let entries: Vec<Entry> = (0..12).map(|i| folder(&format!("{i:02}"))).collect();
    let dirs = DirStatsCache::default();
    for entry in &entries {
        dirs.reconcile_direct(&paths::join("/a", &entry.name), 0, 7, false, dirs.epoch());
    }
    let at = |first| Viewport { cursor: first, first, visible: 4 };
    let mut details = Details::default();
    let ask = |details: &mut Details, first| {
        let asks = details.missing_visible("/a", &entries, SIZES, at(first), &dirs, Instant::now());
        let is_pending = details.has_pending("/a", &entries, SIZES, at(first), &dirs);
        assert_eq!(asks.is_some(), is_pending);
        let asks = asks.unwrap_or_default();
        details.merge(asks.iter().map(|ask| found(&ask.name, None, Some(8))).collect(), SIZES, &entries);
        asks.into_iter().map(|ask| ask.name).collect::<Vec<_>>()
    };
    assert_eq!(ask(&mut details, 0), ["00", "01", "02", "03"]);
    assert_eq!(ask(&mut details, 0), [""; 0]);
    assert_eq!(ask(&mut details, 2), ["04", "05"], "scrolled in");
    assert_eq!(ask(&mut details, 0), [""; 0], "scrolled back");

    // Opened again, numbers stay and rows on screen are due.
    details.look_again();
    assert_eq!((details.items(&entries[0]), details.new_items(&entries[0])), (Some(8), None));
    assert_eq!(ask(&mut details, 0), ["00", "01", "02", "03"]);
    assert_eq!(details.new_items(&entries[0]), Some(8));

    // Without a kept count every row is due.
    let unkept = DirStatsCache::default();
    let mut details = Details::default();
    let asks = details.missing_visible("/a", &entries, SIZES, at(0), &unkept, Instant::now()).unwrap();
    assert_eq!(names(&asks), ["00", "01", "02", "03", "04", "05"]);
}
