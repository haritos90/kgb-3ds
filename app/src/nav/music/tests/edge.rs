use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use server::host::HostFs;
use server::lock::LockExt;
use server::music::cache::Cache as SongCache;
use server::music::folder::Listing;
use server::music::player::{Command, Status, View};
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
use server::storage::Storage;
use server::storage::joined::Storages;
use ui::Label;
use ui::model::{Bottom, Key, Tab, Top, Touch};

use super::super::collect::collect_tracks;
use super::super::playing::{self, shown_time};
use super::ux::{make_wav, wait_collect};
use super::{music, names, read_ahead};
use crate::buttons::Buttons;
use crate::language;
use crate::nav::tests::on;
use crate::nav::{Flow, Frame, Keys, LoneKeys};
use crate::tests::{settled, wav};
use crate::whole::FsExt;

/// Wraps an `Fs` and fails `list` on one path.
struct FaultyList {
    inner: Arc<dyn Fs>,
    fail_path: &'static str,
}

impl Fs for FaultyList {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        if path == self.fail_path {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.inner.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(path)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.create(path, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

#[test]
fn shuffle_all_starts_at_random_track_and_shuffle_off_preserves_order() {
    let files = ["01.wav", "02.wav", "03.wav", "04.wav", "05.wav"];
    let expected_order: Vec<String> = files.iter().map(|name| format!("/music/{name}")).collect();
    let mut bench = music("music-shuffle-start", &files);
    // Fake::random gives 0x0706050403020100; mod 5 is 3 (non-zero).
    bench.press(Key::X);
    bench.tap(Touch::Row(3));
    bench.screens();
    settled(&bench.app);

    let view = bench.app.music.view();
    assert!(view.shuffle, "Shuffle all enables shuffle");
    assert_eq!(view.place, (0, 5), "starts at place 0 of 5");
    assert_eq!(view.now, Some(3), "random pick keeps its original track index");
    let tracks = view.tracks.as_ref().expect("tracks");
    let paths: Vec<&str> = tracks.iter().map(|track| track.path.as_str()).collect();
    assert_eq!(paths, expected_order, "track sequence stays unmutated");
    assert_eq!(tracks[3].path, "/music/04.wav");

    // Stepping Next visits all remaining tracks with none dropped.
    let mut visited = BTreeSet::new();
    visited.insert(tracks[3].path.clone());
    for step in 1..files.len() {
        bench.press(Key::Down);
        settled(&bench.app);
        let current = bench.app.music.view();
        assert_eq!(current.place, (step, 5));
        let now = current.now.expect("current track");
        let list = current.tracks.as_ref().expect("tracks");
        visited.insert(list[now].path.clone());
    }
    let expected: BTreeSet<String> = expected_order.iter().cloned().collect();
    assert_eq!(visited, expected, "every track played without dropping [0..pick]");

    // Turning shuffle off restores exact original album sequence.
    bench.app.music.send(&bench.app, Command::SetShuffle(false));
    settled(&bench.app);
    let unshuffled = bench.app.music.view();
    assert!(!unshuffled.shuffle);
    let now = unshuffled.now.expect("current track after unshuffle");
    assert_eq!(unshuffled.place, (now, 5));
    let after: Vec<&str> =
        unshuffled.tracks.as_ref().expect("tracks").iter().map(|track| track.path.as_str()).collect();
    assert_eq!(after, expected_order, "SetShuffle(false) preserves original sequence");
    bench.app.music.quit();
}

#[test]
fn stale_collect_cancels_on_files_play_folder_page_and_root_switch() {
    let mut bench = music("music-collect-stale", &["AlbumA/a1.wav", "AlbumB/b1.wav"]);
    bench.app.sd.mkdirs("/downloads").unwrap();
    bench.app.sd.write_all("/downloads/solo.wav", &wav()).unwrap();

    // Start slow Play all on AlbumA while worker is paused.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let guard = pause.locked();
    bench.press(Key::X);
    bench.press(Key::A);
    let cancel = bench.nav.music.collecting_info.as_ref().expect("collecting").cancel.clone();
    assert!(!cancel.load(Ordering::Relaxed));

    // Let Files list while collect waits on guard.
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    bench.tap(Touch::Tab(Tab::Files));
    bench.nav.files.show("/downloads/solo.wav");
    bench.screens();
    bench.press(Key::A);
    assert!(cancel.load(Ordering::Relaxed), "open_playing signals cancel token");
    assert!(bench.nav.music.collecting_info.is_none());

    // Release stale worker; finished result must not hijack playback.
    drop(guard);
    wait_collect(&bench);
    bench.screens();
    settled(&bench.app);
    let view = bench.app.music.view();
    let now = view.tracks.as_ref().and_then(|list| list.get(view.now?)).map(|track| track.path.as_str());
    assert_eq!(now, Some("/downloads/solo.wav"), "stale Play all must not hijack playback");

    // Verify open, apply_opened, toggle_page and reset_root cancel collection.
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    bench.press(Key::B);
    let start_stub = |state: &mut super::super::State| -> Arc<AtomicBool> {
        let token = Arc::new(AtomicBool::new(false));
        state.collecting_info = Some(super::super::collect::Collecting {
            id: 99,
            folder: "/music/AlbumA".into(),
            started: Instant::now(),
            is_slow: false,
            cancel: token.clone(),
        });
        token
    };

    let token = start_stub(&mut bench.nav.music);
    bench.nav.music.toggle_page(&bench.app);
    assert!(token.load(Ordering::Relaxed) && bench.nav.music.collecting_info.is_none());

    let token = start_stub(&mut bench.nav.music);
    bench.nav.music.open("/music/AlbumA".into(), None, Instant::now());
    assert!(token.load(Ordering::Relaxed) && bench.nav.music.collecting_info.is_none());

    let token = start_stub(&mut bench.nav.music);
    bench.nav.music.apply_opened("/music".into(), Arc::new(Listing::default()), false, None);
    assert!(token.load(Ordering::Relaxed) && bench.nav.music.collecting_info.is_none());

    let token = start_stub(&mut bench.nav.music);
    bench.nav.music.reset_root("/other".into());
    assert!(token.load(Ordering::Relaxed) && bench.nav.music.collecting_info.is_none());

    bench.app.music.quit();
}

#[test]
fn filtered_search_result_plays_exact_song_in_filtered_queue() {
    let mut bench = on("music-search-play", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/music").unwrap();
    let songs = [
        ("01.wav", "Other Song", 1),
        ("02.wav", "Star Alpha", 2),
        ("03.wav", "Star Beta", 3),
        ("04.wav", "Star Gamma", 4),
    ];
    for (file, title, track) in songs {
        bench.app.sd.write_all(&format!("/music/{file}"), &make_wav(2, title, "Band", "Disk", Some(track))).unwrap();
    }
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));

    // Filter to three Star songs; cursor index differs from source.
    let chord =
        Keys::new(Buttons::empty(), Buttons::empty(), Buttons::empty(), (Buttons::empty(), 0), None).with_chord(true);
    assert!(matches!(bench.keys(&chord), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("star".into()));
    assert_eq!(names(&mut bench), ["Star Alpha", "Star Beta", "Star Gamma"]);

    // Play Star Beta at visible index 1 (source index 2).
    bench.press(Key::Down);
    bench.press(Key::A);
    settled(&bench.app);
    let view = bench.app.music.view();
    let tracks = view.tracks.as_ref().expect("tracks");
    let titles: Vec<&str> = tracks.iter().map(|track| track.title.as_str()).collect();
    assert_eq!(titles, ["Star Alpha", "Star Beta", "Star Gamma"]);
    assert_eq!(view.now, Some(1), "starts at filtered index 1, not 0 or source 2");
    assert_eq!(tracks[1].title, "Star Beta");
    bench.app.music.quit();
}

#[test]
fn nand_audio_files_never_offer_play_or_start_playback() {
    let mut bench = on("files-nand-audio", Tab::Files);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/app-unit/files-nand-audio-nand");
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let nand: Arc<dyn Fs> = Arc::new(HostFs::new(&root).unwrap().on(Storage::CtrNand));
    nand.mkdirs("/:ctrnand/sound").unwrap();
    nand.write_all("/:ctrnand/sound/beep.wav", &wav()).unwrap();
    bench.app.storages = Arc::new(Storages::new(bench.app.sd.clone()).with_nand(Some(nand), None));
    bench.app.update_settings(|settings| {
        settings.is_debug = true;
        settings.is_nand_on = true;
    });
    bench.nav.files.show("/:ctrnand/sound/beep.wav");
    bench.screens();

    let (top_screen, bottom_screen) = bench.screens();
    let Top::Files(list) = top_screen.body else { panic!("not Files list") };
    assert_eq!(list.rows.rows[0].name, "beep.wav");
    let Bottom::FilePanel(panel) = bottom_screen.body else { panic!("not FilePanel") };
    assert_eq!(panel.primary, None, "NAND audio has no Play primary");

    // X Options does not offer Play on NAND.
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Options grid") };
    assert!(!grid.cells.iter().any(|cell| cell.label == language::string(Label::ActionPlay)));
    bench.press(Key::B);

    // Pressing A neither switches tabs nor starts playback.
    bench.press(Key::A);
    let (_, after) = bench.screens();
    assert_eq!(after.tab, Tab::Files);
    assert_eq!(bench.app.music.view().status, Status::Stopped);
}

#[test]
fn collector_skips_concealed_entries_unreadable_dirs_and_honours_cancel() {
    let bench = on("music-collect-faults", Tab::Home);
    for dir in ["/music/AlbumA", "/music/.hidden", "/music/Broken", "/music/Zebra"] {
        bench.app.sd.mkdirs(dir).unwrap();
    }
    for file in [
        "/music/AlbumA/a.wav",
        "/music/AlbumA/._a.wav",
        "/music/.hidden/secret.wav",
        "/music/Broken/unseen.wav",
        "/music/Zebra/z.wav",
    ] {
        bench.app.sd.write_all(file, &wav()).unwrap();
    }

    let faulty = FaultyList { inner: bench.app.sd.clone(), fail_path: "/music/Broken" };
    let cache = SongCache::default();
    let cancel = AtomicBool::new(false);
    let tracks = collect_tracks(&faulty, "/music", &cache, &cancel, None, || {});
    let paths: Vec<&str> = tracks.iter().map(|track| track.path.as_str()).collect();
    assert_eq!(paths, ["/music/AlbumA/a.wav", "/music/Zebra/z.wav"]);

    // Flipping cancel after two give_way calls stops before Zebra.
    let calls = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let early = collect_tracks(&faulty, "/music", &cache, &stop, None, || {
        if calls.fetch_add(1, Ordering::Relaxed) >= 1 {
            stop.store(true, Ordering::Relaxed);
        }
    });
    assert!(early.iter().all(|track| track.path != "/music/Zebra/z.wav"), "cancel exited early: {early:?}");
}

#[test]
fn unknown_length_seek_preview_and_zero_count_position() {
    let unknown = View { elapsed: 12_000, length: None, ..View::default() };
    assert_eq!(shown_time(&unknown, None), (0, "0:12".into()));
    assert_eq!(shown_time(&unknown, Some(500)), (500, "0:12".into()));
    assert_eq!(shown_time(&unknown, Some(1500)), (1000, "0:12".into()));

    // Count 0 leaves position empty before playback loads.
    let mut bench = music("music-unknown-length", &["a.wav"]);
    bench.nav.music.open_playing(Instant::now());
    assert!(bench.nav.set_seek_preview(Some(450)));
    let frame = Frame::new(&bench.app, &bench.view);
    let Top::Playing(playing) = playing::top(&frame, Some(450), None, false) else { panic!("not Playing") };
    assert_eq!((playing.permille, playing.elapsed.as_str(), playing.length.as_str()), (450, "0:00", ""));
    let Bottom::Player(panel) = bench.nav.music.playing_bottom(&frame) else { panic!("not PlayerPanel") };
    assert_eq!(panel.position, "", "count 0 never shows 1 of 0");
    assert_eq!((panel.seeking, panel.elapsed.as_str(), panel.length.as_str()), (Some(450), "0:00", ""));

    // Committing seek on unknown-length view clears preview cleanly.
    let none = Buttons::empty();
    let seek = Keys::new(none, none, none, (none, 0), Some(Touch::Seek(450)));
    bench.nav.music.playing_input(&frame, &seek);
    let Bottom::Player(after_panel) = bench.nav.music.playing_bottom(&frame) else { panic!("not PlayerPanel") };
    assert_eq!(after_panel.seeking, None);
    bench.app.music.quit();
}

#[test]
fn playing_page_dpad_long_hold_and_rollover_skip_once_through_lone_keys() {
    let mut bench = music("music-dpad-lone", &["a.wav", "b.wav", "c.wav", "d.wav"]);
    bench.press(Key::A);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().now, Some(0));

    let mut lone = LoneKeys::default();
    let start = Instant::now();
    let none = Buttons::empty();
    let down = Buttons::DPAD_DOWN;

    // Hold D-pad Down past 500 ms: skips once, never again.
    let mut step = |raw_down: Buttons, raw_repeat: Buttons, held: Buttons, up: Buttons, ms: u64| -> Option<usize> {
        let (mut pressed, mut repeat) = (raw_down, raw_repeat);
        let filtered = lone.filter(&mut pressed, &mut repeat, (held, held), up, start + Duration::from_millis(ms));
        if !pressed.is_empty() || !repeat.is_empty() || filtered.is_chord {
            let keys = Keys::new(pressed, repeat, filtered.pad_edge, (held, 0), None).with_chord(filtered.is_chord);
            bench.keys(&keys);
            settled(&bench.app);
        }
        bench.app.music.view().now
    };
    assert_eq!(step(down, down, down, none, 0), Some(0));
    assert_eq!(step(none, down, down, none, 500), Some(1), "first repeat skips one track");
    assert_eq!(step(none, down, down, none, 600), Some(1));
    assert_eq!(step(none, down, down, none, 700), Some(1));
    assert_eq!(step(none, none, none, down, 750), Some(1), "subsequent repeats never skip again");

    // Rollover D-pad Down into A flushes one track skip.
    assert_eq!(step(down, down, down, none, 900), Some(1));
    assert_eq!(step(Buttons::A, none, down | Buttons::A, none, 950), Some(2), "rollover flush skips one track");
    assert_eq!(step(none, none, Buttons::A, down, 980), Some(2));
    assert_eq!(step(none, none, none, Buttons::A, 1020), Some(2));
    bench.app.music.quit();
}

#[test]
fn playing_volume_bar_and_options_adjust_clamp_mute_and_persist() {
    let mut bench = music("music-volume-ui", &["a.wav", "b.wav"]);
    bench.press(Key::A);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 100);

    // Volume bar sets volume, clamps above 100, and persists.
    bench.tap(Touch::Volume(60));
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 60);
    assert_eq!(bench.app.state.settings().music_volume, 60);
    let (top_screen, bottom_screen) = bench.screens();
    let Top::Playing(playing) = top_screen.body else { panic!("not Playing") };
    let Bottom::Player(panel) = bottom_screen.body else { panic!("not PlayerPanel") };
    assert_eq!((playing.volume, panel.volume), (60, 60));

    bench.tap(Touch::Volume(250));
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 100);

    // Options Volume steps by 5% and toggles mute on A.
    bench.press(Key::X);
    for _ in 0..5 {
        bench.press(Key::Down);
    }
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Options grid") };
    assert_eq!(grid.cursor, 5);
    assert_eq!(grid.cells[5].value, "100%");

    // Right clamps at 100%; Left steps down by 5%.
    bench.press(Key::Right);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 100);
    bench.press(Key::Left);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 95);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Options grid") };
    assert_eq!(grid.cells[5].value, "95%");

    // Right steps up by 5% and clamps near 100%.
    bench.press(Key::Right);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 100);
    bench.press(Key::B);
    bench.tap(Touch::Volume(97));
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 97);
    bench.press(Key::X);
    for _ in 0..5 {
        bench.press(Key::Down);
    }
    bench.press(Key::Right);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 100, "97 steps and clamps at 100");
    bench.press(Key::Left);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 95);

    // A toggles mute; Right rises from 0 to 5.
    bench.press(Key::A);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 0);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Options grid") };
    assert_eq!(grid.cells[5].value, "Muted");
    bench.press(Key::Left);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 0, "clamps at 0");
    bench.press(Key::A);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 95, "unmute restores previous volume");
    bench.press(Key::A);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 0);
    bench.press(Key::Right);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 5, "Right from muted rises to 5");
    assert_eq!(bench.app.state.settings().music_volume, 5);

    // Paused pace stamp changes when software volume changes.
    bench.press(Key::B);
    bench.press(Key::A);
    settled(&bench.app);
    let pace_before = bench.nav.pace(&bench.app, &bench.view);
    bench.tap(Touch::Volume(40));
    settled(&bench.app);
    assert_ne!(bench.nav.pace(&bench.app, &bench.view), pace_before);

    // Smooth bar drag to 0 keeps audible unmute target.
    for level in [50, 2, 1, 0] {
        bench.tap(Touch::Volume(level));
        settled(&bench.app);
    }
    assert_eq!(bench.app.music.view().volume, 0);
    bench.press(Key::X);
    for _ in 0..5 {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 50, "unmute skips sub-step drag tail");
    bench.app.music.quit();
}

#[test]
fn persisted_volume_direct_mute_tap_restores_on_options_unmute() {
    let mut bench = music("music-volume-persisted-mute", &["a.wav"]);
    bench.app.update_settings(|settings| settings.music_volume = 60);
    bench.press(Key::A);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 60);
    bench.tap(Touch::Volume(0));
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 0);
    bench.press(Key::X);
    for _ in 0..5 {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().volume, 60, "unmute restores persisted 60%");
    bench.app.music.quit();
}
