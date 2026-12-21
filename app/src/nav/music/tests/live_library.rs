use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::lock::LockExt;
use server::music::cache::Cached;
use server::music::library::{self, LibrarySong, ScanPhase};
use server::music::player::Status;
use server::music::queue::Track;
use server::music::tags::Tags;
use server::music::{Codec, Format};
use server::paths;
use ui::Label;
use ui::model::{Acts, Bottom, Key, MusicView, Tab, Top, Touch};

use super::caching::SpyFs;
use super::ux::make_wav;
use super::{names, read_ahead, top};
use crate::language;
use crate::nav::tests::on;
use crate::tests::{Bench, answered, settled};
use crate::whole::FsExt;

pub(super) fn seeded_music(name: &str, files: &[(&str, Vec<u8>)]) -> Bench {
    let mut bench = on(name, Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    for (rel, bytes) in files {
        let path = format!("/music/{rel}");
        bench.app.sd.mkdirs(paths::parent(&path)).unwrap();
        bench.app.sd.write_all(&path, bytes).unwrap();
    }
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench
}

pub(super) fn make_song(path: &str, title: &str, artist: &str, album: &str) -> LibrarySong {
    LibrarySong {
        name: paths::name(path).to_string(),
        size: 100,
        track: Track {
            path: path.into(),
            title: title.into(),
            detail: format!("{artist} · {album}"),
            millis: Some(1000),
        },
        artist: artist.into(),
        album_artist: String::new(),
        album: album.into(),
        disc: Some(1),
        number: Some(1),
        format: Some(Format { codec: Codec::Wav, rate: 8_000, channels: 1, kbps: 128, frames: Some(8_000) }),
    }
}

#[test]
fn artists_and_albums_stay_nonblocking_preserve_cursor_and_keep_scan_across_views() {
    let mut bench = seeded_music(
        "music-live-nonblocking-cursor",
        &[
            ("Sub/a.wav", make_wav(2, "Alpha", "Ada", "Dawn", Some(1))),
            ("Sub/m.wav", make_wav(2, "Mid", "Mira", "Noon", Some(1))),
            ("Sub/z.wav", make_wav(2, "Omega", "Zed", "Dusk", Some(1))),
        ],
    );

    // Pause background lane before switching to Artists.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let guard = pause.locked();
    bench.tap(Touch::Filter(1));
    let (artists_top, artists_bottom) = bench.screens();
    let Top::Files(list) = artists_top.body else { panic!("Artists must never show blocking Notice") };
    assert!(list.is_busy);
    assert_eq!(list.crumbs, [language::string(Label::ChipArtists), "music".into()]);
    let Bottom::FilePanel(panel) = artists_bottom.body else { panic!("expected FilePanel") };
    assert_eq!(panel.empty, ui::model::PanelEmpty::Loading);
    assert_eq!(panel.acts, Acts::Songs(MusicView::Artists));

    let scan_id = bench.nav.music.library_scan.as_ref().expect("active scan").id;
    let progress = bench.nav.music.library_scan.as_ref().unwrap().progress.clone();

    // Publish first progressive snapshot with Mira and Zed; select Zed.
    let snap1 = Arc::new(library::build(
        vec![
            make_song("/music/Sub/m.wav", "Mid", "Mira", "Noon"),
            make_song("/music/Sub/z.wav", "Omega", "Zed", "Dusk"),
        ],
        false,
    ));
    progress.set_total(3);
    progress.set_indexed(2);
    progress.set_phase(ScanPhase::Reading);
    progress.publish_snapshot(snap1);
    assert!(bench.nav.music.is_moving(), "unseen snapshot flags moving for next frame");
    bench.screens();
    assert_eq!(names(&mut bench), ["Mira", "Zed"]);
    bench.press(Key::Down);
    assert_eq!(bench.nav.music.cursor.cursor(), 1);

    // Publish second snapshot inserting Ada above Zed; cursor follows Zed.
    let snap2 = Arc::new(library::build(
        vec![
            make_song("/music/Sub/a.wav", "Alpha", "Ada", "Dawn"),
            make_song("/music/Sub/m.wav", "Mid", "Mira", "Noon"),
            make_song("/music/Sub/z.wav", "Omega", "Zed", "Dusk"),
        ],
        false,
    ));
    progress.set_indexed(3);
    progress.publish_snapshot(snap2);
    let Top::Files(mid_list) = top(&mut bench) else { panic!("expected Files") };
    assert!(mid_list.is_busy);
    assert!(mid_list.summary.contains("3 artists") && mid_list.summary.contains("3/3"), "{}", mid_list.summary);
    assert_eq!(names(&mut bench), ["Ada", "Mira", "Zed"]);
    assert_eq!(bench.nav.music.cursor.cursor(), 2, "cursor stayed on Zed across live update");

    // Interactive browsing and playback work while scan is still active.
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["Omega"]);
    bench.press(Key::A);
    assert!(matches!(top(&mut bench), Top::Playing(_)), "A plays song while scan is active");
    settled(&bench.app);
    assert_eq!(bench.app.music.view().status, Status::Playing);
    bench.press(Key::B);
    bench.press(Key::B);

    // Switching Artists, Albums, Folders, and Artists keeps the scan.
    bench.tap(Touch::Filter(2));
    assert_eq!(bench.nav.music.library_scan.as_ref().map(|scan| scan.id), Some(scan_id));
    let Top::Files(albums) = top(&mut bench) else { panic!("expected Albums Files") };
    assert_eq!(albums.crumbs, [language::string(Label::ChipAlbums), "music".into()]);

    bench.tap(Touch::Filter(0));
    bench.screens();
    assert_eq!(bench.nav.music.library_scan.as_ref().map(|scan| scan.id), Some(scan_id));

    bench.tap(Touch::Filter(1));
    bench.screens();
    assert_eq!(bench.nav.music.library_scan.as_ref().map(|scan| scan.id), Some(scan_id));

    // Releasing lane completes scan cleanly.
    bench.app.music.quit();
    drop(guard);
    let deadline = Instant::now() + Duration::from_secs(2);
    while bench.nav.music.library_scan.is_some() && Instant::now() < deadline {
        bench.screens();
        std::thread::sleep(Duration::from_millis(2));
    }
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    let Top::Files(done) = top(&mut bench) else { panic!("expected settled Artists") };
    assert!(!done.is_busy);
    assert_eq!(names(&mut bench), ["Ada", "Mira", "Zed"]);
}

#[test]
fn warm_song_cache_seeds_artists_immediately_while_scan_is_paused() {
    let mut bench = seeded_music("music-warm-ram-seed", &[("Sub/a.wav", make_wav(1, "Alpha", "Ada", "Dawn", Some(1)))]);
    let fmt = Format { codec: Codec::Wav, rate: 8_000, channels: 1, kbps: 128, frames: Some(8_000) };
    let tags = Tags {
        title: "Cached Tune".into(),
        artist: "Cached Band".into(),
        album: "Cached LP".into(),
        ..Tags::default()
    };
    bench.nav.music.songs.put("/music/Sub/a.wav".into(), 100, 0, Cached::Song { tags, format: fmt });
    assert!(bench.nav.music.songs.is_loaded());

    // Pause background lane: Artists still populates instantaneously from RAM cache.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let guard = pause.locked();
    bench.tap(Touch::Filter(1));
    let Top::Files(seeded) = top(&mut bench) else { panic!("expected seeded Artists") };
    assert!(seeded.is_busy, "background verification scan still active");
    assert_eq!(names(&mut bench), ["Cached Band"]);
    assert!(seeded.summary.contains("1 artist"), "{}", seeded.summary);

    drop(guard);
    let deadline = Instant::now() + Duration::from_secs(2);
    while bench.nav.music.library_scan.is_some() && Instant::now() < deadline {
        bench.screens();
        std::thread::sleep(Duration::from_millis(2));
    }
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    assert_eq!(names(&mut bench), ["Ada"]);
}

#[test]
fn music_options_changes_music_folder_from_artists_and_folders() {
    let mut bench = seeded_music(
        "music-options-choose-folder",
        &[("Sub/a.wav", make_wav(1, "Old Song", "Old Band", "Old LP", Some(1)))],
    );
    bench.app.sd.mkdirs("/tunes").unwrap();
    bench.app.sd.write_all("/tunes/b.wav", &make_wav(1, "Fresh Song", "New Band", "New LP", Some(1))).unwrap();

    // Switch to Artists, open Group Options, pick Music folder.
    bench.tap(Touch::Filter(1));
    bench.screens();
    assert_eq!(names(&mut bench), ["Old Band"]);
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Group Options") };
    let folder_idx = grid
        .cells
        .iter()
        .position(|cell| cell.label == language::string(Label::SettingMusicFolder))
        .expect("Music folder option shown in Group Options");
    assert_eq!(grid.cells[folder_idx].value, "/music");
    bench.tap(Touch::Row(folder_idx));
    assert!(bench.nav.music.chooser.is_some(), "chooser opened from Artists Options");

    // Navigate chooser to SD root, open /tunes, confirm with Y.
    bench.screens();
    bench.press(Key::B);
    bench.screens();
    for _ in 0..8 {
        let Top::Files(list) = top(&mut bench) else { panic!("expected chooser list") };
        let selected = list.rows.cursor.and_then(|at| list.rows.rows.get(at)).map(|row| row.name.as_str());
        if selected == Some("tunes") {
            break;
        }
        bench.press(Key::Down);
    }
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::Y);
    assert!(bench.nav.music.chooser.is_none());
    assert_eq!(bench.app.state.settings().music_folder.as_str(), "/tunes");

    // Artists shows the new folder and indexes its songs.
    bench.screens();
    bench.screens();
    let Top::Files(updated) = top(&mut bench) else { panic!("expected Artists list") };
    assert_eq!(updated.crumbs, [language::string(Label::ChipArtists), "tunes".into()]);
    assert_eq!(names(&mut bench), ["New Band"]);

    // Folders Song Options also offers Music folder.
    bench.tap(Touch::Filter(0));
    bench.screens();
    bench.press(Key::X);
    let Bottom::Grid(song_grid) = bench.screens().1.body else { panic!("not Song Options") };
    let song_folder = song_grid
        .cells
        .iter()
        .position(|cell| cell.label == language::string(Label::SettingMusicFolder))
        .expect("Music folder option shown in Folders Song Options");
    assert_eq!(song_grid.cells[song_folder].value, "/tunes");
    bench.tap(Touch::Row(song_folder));
    assert!(bench.nav.music.chooser.is_some(), "chooser opened from Song Options");
    bench.press(Key::Select);
    assert!(bench.nav.music.chooser.is_none());
}

#[test]
fn artists_scan_additively_populates_dirs_and_songs_for_folders_view() {
    let spy = SpyFs::on("music-additive-index");
    spy.mkdirs("/3ds/kgb").unwrap();
    answered().save(spy.as_ref(), server::time::Formats::default()).unwrap();
    spy.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    spy.mkdirs("/music/Radios/StationA").unwrap();
    spy.write_all("/music/Radios/StationA/01.wav", &make_wav(2, "Wave", "Sea Band", "Coast", Some(1))).unwrap();

    let mut bench = Bench::on(spy.clone());
    // Finish title scan and Phase 0 read without enriching Folders.
    bench.nav.tick(&bench.app, true);
    bench.nav.tick(&bench.app, true);
    assert!(bench.app.dirs.find("/music/Radios").is_none(), "Folders did not walk Radios yet");
    bench.tap(Touch::Tab(Tab::Music));
    bench.tap(Touch::Filter(1));
    bench.screens();
    bench.screens();
    assert_eq!(names(&mut bench), ["Sea Band"]);
    assert_eq!(bench.app.dirs.find("/music/Radios").map(|stats| stats.recursive_songs), Some(1));

    // Switching to Folders reuses DirStats and SongCache without song opens.
    let lists_after_artists = spy.lists();
    let opens_after_artists = spy.opens();
    bench.tap(Touch::Filter(0));
    let Top::Files(root) = top(&mut bench) else { panic!("expected Folders root") };
    assert_eq!(root.rows.rows[0].name, "Radios");
    assert_eq!(root.rows.rows[0].meta, "1 song");
    assert!(!root.is_busy, "Folders needed zero extra tree walks");
    assert_eq!(spy.lists(), lists_after_artists, "Folders root needed zero extra SD lists");

    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    let Top::Files(station) = top(&mut bench) else { panic!("expected StationA") };
    assert_eq!(station.rows.rows[0].name, "Wave");
    assert_eq!(station.rows.rows[0].meta, "0:02");
    assert_eq!(spy.opens(), opens_after_artists, "Folders performed zero extra song opens");
}
