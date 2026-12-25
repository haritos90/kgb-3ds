//! Loaders find what a save stopped between renames set aside.

use std::path::PathBuf;
use std::sync::Arc;

use crate::browse::{DirStats, DirStatsCache};
use crate::card::{self, dirs};
use crate::config::Settings;
use crate::ds::twilight;
use crate::homebrew::games::Holds;
use crate::homebrew::known::TWILIGHT_SETTINGS;
use crate::host::HostFs;
use crate::music::cache::{Cache, Cached};
use crate::music::resume::{self, Resume, ResumeSource};
use crate::platform::{Fs, Media};
use crate::roms::places::Places;
use crate::state::{Job, JobEnd, Kind, Note, Reach, State, Subject};
use crate::storage::{AUTORUN_FILE, DIRS_FILE, DONE_FILE, MUSIC_FILE, MUSIC_RESUME_FILE, REMOVED_FILE, TITLES_FILE};
use crate::titles::kept::{Build, Kept, Reading};

/// An empty card with the folders written to.
fn fresh(name: &str) -> HostFs {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/card-kept").join(name);
    std::fs::remove_dir_all(&root).ok();
    let fs = HostFs::new(&root).unwrap();
    [dirs::APP, crate::paths::parent(TWILIGHT_SETTINGS)].iter().for_each(|dir| card::ensure_dirs(&fs, dir).unwrap());
    fs
}

/// Leaves `path` as a save stopped between its renames does.
fn stop_save(fs: &HostFs, path: &str) {
    fs.rename(path, &card::aside_path(path)).unwrap();
}

/// Writes `path`, and a leftover of an earlier save.
fn write_twice(fs: &HostFs, path: &str, text: &str) {
    [path, &card::aside_path(path)].iter().for_each(|path| card::write_whole(fs, path, text.as_bytes()).unwrap());
}

fn is_gone(fs: &HostFs, path: &str) -> bool {
    [path, &card::aside_path(path)].iter().all(|path| card::metadata(fs, path).unwrap().is_none())
}

#[test]
fn the_caches_of_songs_folders_and_titles_are_found() {
    let fs = fresh("caches");
    let songs = Cache::default();
    songs.load(&fs);
    songs.put("/music/a.mp3".into(), 1, 1, Cached::Unplayable { format: "MP3" });
    assert!(songs.save(&fs).unwrap());
    let folders = DirStatsCache::default();
    folders.load(&fs);
    let stats = DirStats { direct_songs: 1, is_complete: true, ..DirStats::default() };
    folders.put_walked("/music".into(), stats, folders.epoch());
    assert!(folders.save(&fs).unwrap());
    let (titles, build) = (Kept::default(), Build { id: 1, media: Media::Sd, version: 0, size: 1 });
    titles.begin(&fs, 1);
    titles.keep(&fs, 1, vec![(build, Arc::new(Reading::default()))]).unwrap();
    [MUSIC_FILE, DIRS_FILE, TITLES_FILE].iter().for_each(|path| stop_save(&fs, path));

    let (songs, folders, titles) = (Cache::default(), DirStatsCache::default(), Kept::default());
    songs.load(&fs);
    folders.load(&fs);
    titles.restore(&fs, 1);
    let found = (songs.peek("/music/a.mp3").is_some(), folders.find("/music").is_some(), titles.of(&build).is_some());
    assert_eq!(found, (true, true, true));
}

#[test]
fn the_done_list_is_found() {
    let fs = fresh("done");
    let state = State::new(Settings::default());
    state.begin(Job::new(Kind::Upload, Subject::Path("/a.bin".into())), 1, Reach::Anywhere).end(JobEnd::Done);
    assert!(state.save_finished(&fs, false).unwrap());
    stop_save(&fs, DONE_FILE);
    let next = State::new(Settings::default());
    next.restore_finished(&fs, false);
    assert_eq!(next.finished().len(), 1);
}

#[test]
fn the_last_song_is_found_and_stays_away_once_cleared() {
    let fs = fresh("resume");
    let last = Resume {
        track_path: "/music/a.mp3".into(),
        title: "A".into(),
        artist: String::new(),
        elapsed_ms: 1,
        length_ms: None,
        source: ResumeSource::Single,
    };
    resume::save(&fs, &last).unwrap();
    stop_save(&fs, MUSIC_RESUME_FILE);
    assert_eq!(resume::load(&fs), Some(last.clone()));

    resume::save(&fs, &last).unwrap();
    fs.rename(MUSIC_RESUME_FILE, &card::aside_path(MUSIC_RESUME_FILE)).unwrap();
    resume::clear(&fs).unwrap();
    assert!(resume::load(&fs).is_none() && is_gone(&fs, MUSIC_RESUME_FILE));
}

#[test]
fn the_ds_launchers_settings_and_what_a_launch_noted_are_found() {
    let fs = fresh("twilight");
    let marker = format!("{TWILIGHT_SETTINGS}\n0\n");
    card::write_whole(&fs, TWILIGHT_SETTINGS, b"[SRLOADER]\nROM_FOLDER = sd:/games\nAUTORUNGAME = 1\n").unwrap();
    stop_save(&fs, TWILIGHT_SETTINGS);
    assert_eq!(Places::read(&fs).find(Holds::DsGames).path, "/games");
    card::write_whole(&fs, AUTORUN_FILE, marker.as_bytes()).unwrap();
    [TWILIGHT_SETTINGS, AUTORUN_FILE].iter().for_each(|path| stop_save(&fs, path));
    assert_eq!(twilight::put_back(&fs), Some(Note::autorun_restored("0")));
    card::write_whole(&fs, REMOVED_FILE, b"/a.bin\n").unwrap();
    stop_save(&fs, REMOVED_FILE);
    assert_eq!(twilight::removed(&fs), [Note::ds_codes_removed("/a.bin")]);

    // Said once, whatever an earlier save left beside them.
    write_twice(&fs, AUTORUN_FILE, &marker);
    write_twice(&fs, REMOVED_FILE, "/a.bin\n");
    assert_eq!((twilight::put_back(&fs), twilight::removed(&fs).len()), (None, 1));
    assert!(is_gone(&fs, AUTORUN_FILE) && is_gone(&fs, REMOVED_FILE));
}
