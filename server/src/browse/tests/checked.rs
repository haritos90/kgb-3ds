//! Kept counts show at once, then the card is counted.

use std::cell::Cell;
use std::sync::atomic::AtomicBool;

use super::*;

/// A walk's progress, and how many folders it listed.
fn walked(fs: &HostFs, root: &str, dirs: &DirStatsCache) -> (WalkProgress, usize) {
    let lists = Cell::new(0);
    let note = || {
        lists.set(lists.get() + 1);
        false
    };
    let progress = count_recursive(fs, root, dirs, is_wav, &AtomicBool::new(false), &note);
    (progress, lists.get())
}

/// A walk's songs, and how many folders it listed.
fn counted(fs: &HostFs, root: &str, dirs: &DirStatsCache) -> (usize, usize) {
    let (WalkProgress::Done(stats), lists) = walked(fs, root, dirs) else { panic!("the walk failed") };
    (stats.recursive_songs, lists)
}

fn needs_walk(dirs: &DirStatsCache, path: &str) -> bool {
    dirs.kept(path).expect("a kept count").needs_walk
}

/// The last run's counts, as the next one loads them.
fn restarted(fs: &HostFs, dirs: &DirStatsCache) -> DirStatsCache {
    dirs.flush(fs).unwrap();
    let next = DirStatsCache::default();
    next.load(fs);
    next
}

#[test]
fn a_count_of_the_last_run_is_shown_and_counted_again_once() {
    let fs = card_dir("checked-restart");
    for path in ["/music/Rock/A/1.wav", "/music/Rock/A/2.wav", "/music/Rock/B/1.wav"] {
        put(&fs, path, b"x");
    }
    let first = DirStatsCache::default();
    first.load(&fs);
    assert_eq!(counted(&fs, "/music/Rock", &first), (3, 3));
    assert_eq!(counted(&fs, "/music/Rock", &first), (3, 0), "counted a moment ago");

    // Between the runs a computer changes two folders.
    let next = restarted(&fs, &first);
    fs.remove_file("/music/Rock/A/1.wav").unwrap();
    put(&fs, "/music/Rock/B/2.wav", b"x");
    put(&fs, "/music/Rock/C/1.wav", b"x");
    assert_eq!(next.find("/music/Rock").unwrap().recursive_songs, 3, "shown before the card is read");
    assert!(["/music/Rock", "/music/Rock/A", "/music/Rock/B"].iter().all(|path| needs_walk(&next, path)));
    assert_eq!(counted(&fs, "/music/Rock", &next), (4, 4));
    assert_eq!(next.find("/music/Rock/A").unwrap().recursive_songs, 1);
    assert!(!needs_walk(&next, "/music/Rock") && !needs_walk(&next, "/music/Rock/C"));
    assert_eq!(counted(&fs, "/music/Rock", &next), (4, 0));
    assert_eq!(restarted(&fs, &next).find("/music/Rock").unwrap().recursive_songs, 4, "the file is corrected");
}

#[test]
fn an_unchanged_count_is_checked_without_a_write() {
    let fs = card_dir("checked-unchanged");
    put(&fs, "/music/Rock/1.wav", b"x");
    let first = DirStatsCache::default();
    first.load(&fs);
    assert_eq!(counted(&fs, "/music/Rock", &first), (1, 1));
    let next = restarted(&fs, &first);
    assert_eq!(counted(&fs, "/music/Rock", &next), (1, 1));
    assert!(!needs_walk(&next, "/music/Rock"));
    assert!(!next.needs_flush(), "nothing new to save");
}

#[test]
fn the_apps_own_changes_shift_the_count_and_have_the_card_settle_it() {
    let fs = card_dir("checked-own-changes");
    for path in ["/music/Rock/A/1.wav", "/music/Rock/B/1.wav", "/music/Jazz/1.wav"] {
        put(&fs, path, b"x");
    }
    let dirs = DirStatsCache::default();
    assert_eq!(counted(&fs, "/music", &dirs), (3, 5));

    // Two songs arrived, and the app was told of one.
    put(&fs, "/music/Rock/A/2.wav", b"x");
    put(&fs, "/music/Rock/A/3.wav", b"x");
    dirs.apply_upload("/music/Rock/A/2.wav", true);
    assert_eq!(dirs.find("/music").unwrap().recursive_songs, 4, "shifted at once");
    assert!(needs_walk(&dirs, "/music") && needs_walk(&dirs, "/music/Rock") && needs_walk(&dirs, "/music/Rock/A"));
    assert!(!needs_walk(&dirs, "/music/Rock/B") && !needs_walk(&dirs, "/music/Jazz"));
    assert_eq!(counted(&fs, "/music", &dirs), (5, 3), "only the changed path is listed");

    // A song and a folder go the same way.
    fs.remove_file("/music/Rock/A/2.wav").unwrap();
    dirs.apply_delete("/music/Rock/A/2.wav", true, false);
    assert_eq!(counted(&fs, "/music", &dirs), (4, 3));
    fs.remove_file("/music/Jazz/1.wav").unwrap();
    fs.remove_dir("/music/Jazz").unwrap();
    dirs.apply_delete("/music/Jazz", false, true);
    assert_eq!(dirs.find("/music").unwrap().recursive_songs, 3);
    assert_eq!(counted(&fs, "/music", &dirs), (3, 1));

    // A new folder is empty once the card says so.
    put(&fs, "/music/New/1.wav", b"x");
    dirs.apply_new_folder("/music/New");
    assert!(needs_walk(&dirs, "/music/New"));
    assert_eq!(counted(&fs, "/music/New", &dirs), (1, 1));

    // A picture is no song.
    dirs.apply_upload("/music/Rock/A/cover.jpg", false);
    assert!(!needs_walk(&dirs, "/music/Rock/A"));
}

#[test]
fn a_difference_found_inside_has_the_folders_above_counted_again() {
    let dirs = DirStatsCache::default();
    let songs = |count| DirStats { recursive_songs: count, is_complete: true, ..DirStats::default() };
    let settle = || {
        for path in ["/music/Rock/A", "/music/Rock", "/music"] {
            dirs.settle_folder(path, songs(1), dirs.epoch());
        }
        assert!(!needs_walk(&dirs, "/music") && !needs_walk(&dirs, "/music/Rock"));
    };
    let is_due_above = || needs_walk(&dirs, "/music") && needs_walk(&dirs, "/music/Rock");
    settle();
    dirs.settle_folder("/music/Rock/A", songs(3), dirs.epoch());
    assert_eq!(dirs.find("/music").unwrap().recursive_songs, 3, "shifted at once");
    assert!(is_due_above() && !needs_walk(&dirs, "/music/Rock/A"));
    settle();
    dirs.reconcile_direct("/music/Rock/A", 2, 2, false, dirs.epoch());
    assert!(is_due_above() && !needs_walk(&dirs, "/music/Rock/A"));
}

#[test]
fn a_folder_that_cannot_be_read_loses_its_count_and_those_above_are_counted_again() {
    let dirs = DirStatsCache::default();
    let song = DirStats { recursive_songs: 1, is_complete: true, ..DirStats::default() };
    for path in ["/music/Rock/A", "/music/Rock", "/music"] {
        dirs.settle_folder(path, song, dirs.epoch());
    }
    dirs.forget_unread("/music/Rock/A", dirs.epoch() + 1);
    assert_eq!(dirs.find("/music/Rock/A"), Some(song), "a late answer drops nothing");
    dirs.forget_unread("/music/Rock/A", dirs.epoch());
    assert_eq!(dirs.find("/music/Rock/A"), None);
    assert!(needs_walk(&dirs, "/music/Rock") && needs_walk(&dirs, "/music"));
}

#[test]
fn hidden_folders_and_those_past_the_deepest_level_are_not_counted() {
    let fs = card_dir("checked-depth");
    let deepest = (1..=COUNT_DEPTH_MAX).map(|n| format!("d{n}")).collect::<Vec<_>>().join("/");
    for path in ["top.wav", "Radios/a.wav", "Radios/Inland/b.wav", "Radios/.hidden/no.wav", "Empty/A/notes.txt"] {
        put(&fs, &format!("/music/d1/{path}"), b"x");
    }
    put(&fs, &format!("/music/{deepest}/inside.wav"), b"x");
    put(&fs, &format!("/music/{deepest}/below/no.wav"), b"x");
    let dirs = DirStatsCache::default();
    assert_eq!(counted(&fs, "/music/d1", &dirs).0, 4);
    assert_eq!(dirs.find("/music/d1/Radios").map(|stats| stats.recursive_songs), Some(2));
    assert_eq!(dirs.find("/music/d1/Empty").map(|stats| stats.recursive_songs), Some(0));
}

#[test]
fn a_listed_folder_is_checked_only_without_folders_inside() {
    let dirs = DirStatsCache::default();
    dirs.reconcile_direct("/music/Rock", 2, 3, false, dirs.epoch());
    assert!(!needs_walk(&dirs, "/music/Rock"));
    dirs.reconcile_direct("/music", 0, 1, true, dirs.epoch());
    assert!(needs_walk(&dirs, "/music"), "its folders were not counted");
    dirs.settle_folder("/music", dirs.find("/music").map(|stats| DirStats { is_complete: true, ..stats }).unwrap(), 0);
    assert!(!needs_walk(&dirs, "/music"));
    dirs.reconcile_direct("/music", 0, 1, true, dirs.epoch());
    assert!(!needs_walk(&dirs, "/music"), "listing it again says nothing new");
}
