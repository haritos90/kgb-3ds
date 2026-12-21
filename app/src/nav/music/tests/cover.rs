use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::lock::LockExt;
use server::music::player::Status;
use server::state::Kind;
use ui::Label;
use ui::model::{Bottom, FileKind, Key, Tab, Top, Touch};
use ui::screens::COVER_SIZE;

use super::ux::make_wav;
use super::{ended, music, rows, top};
use crate::language;
use crate::nav::tests::on;
use crate::tests::{Bench, settled, wav};
use crate::whole::FsExt;

/// Minimal valid 8x8 baseline JPEG with uniform gray level.
fn tiny_jpeg(level: u8) -> Vec<u8> {
    let segment = |marker: u8, body: &[u8]| -> Vec<u8> {
        let len = (body.len() as u16 + 2).to_be_bytes();
        [&[0xFF, marker], len.as_slice(), body].concat()
    };
    let table = |class: u8, symbols: &[u8], counts: &[u8]| {
        let counts = counts.iter().copied().chain(std::iter::repeat(0)).take(16);
        segment(0xC4, &[class].into_iter().chain(counts).chain(symbols.iter().copied()).collect::<Vec<u8>>())
    };
    let diff = u32::from(level.wrapping_sub(128)) & 0x7F;
    let parts = [(0b10u32, 2u32), (diff, 7), (0, 1), (0, 2), (0, 2)];
    let mut bits: Vec<bool> =
        parts.iter().flat_map(|&(value, count)| (0..count).rev().map(move |i| value >> i & 1 == 1)).collect();
    bits.resize(bits.len().next_multiple_of(8), true);
    let scan: Vec<u8> =
        bits.chunks(8).map(|chunk| chunk.iter().fold(0, |acc, bit| (acc << 1) | u8::from(*bit))).collect();
    let steps = [vec![0u8; 1], vec![8u8; 64]].concat();
    let frame = [8, 0, 8, 0, 8, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0];
    [
        vec![0xFF, 0xD8],
        segment(0xDB, &steps),
        segment(0xC0, &frame),
        table(0x00, &[0, 7], &[1, 1]),
        table(0x10, &[0], &[1]),
        segment(0xDA, &[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]),
        scan,
        vec![0xFF, 0xD9],
    ]
    .concat()
}

fn wait_cover(bench: &Bench) {
    let limit = Instant::now() + Duration::from_secs(2);
    while !bench.nav.music.covers.has_result() && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(bench.nav.music.covers.has_result(), "background cover decode did not finish");
}

#[test]
fn first_press_a_opens_playing_and_returning_labels_a_as_playing_without_restarting() {
    let mut bench = on("music-first-press", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/music").unwrap();
    bench.app.sd.write_all("/music/a.wav", &make_wav(30, "Alpha", "Band", "Disk", Some(1))).unwrap();
    bench.app.sd.write_all("/music/b.wav", &make_wav(30, "Beta", "Band", "Disk", Some(2))).unwrap();
    for _ in 0..3 {
        bench.nav.tick(&bench.app, true);
    }
    bench.tap(Touch::Tab(Tab::Music));

    // Idle list offers Play on A.
    let (top_before, bottom_before) = bench.screens();
    let Bottom::FilePanel(panel) = bottom_before.body else { panic!("not FilePanel") };
    assert_eq!(panel.primary, Some(language::string(Label::ControlPlay)));
    assert!(top_before.hints.iter().any(|h| *h.keys == [Key::A] && h.label == language::string(Label::ControlPlay)));

    // First A press starts playback and opens Now Playing.
    bench.press(Key::A);
    assert!(matches!(top(&mut bench), Top::Playing(_)), "first A press opens Playing immediately");
    settled(&bench.app);
    assert_eq!(bench.app.music.view().status, Status::Playing);

    // Seek +10s and pause, then return with B.
    bench.press(Key::Right);
    settled(&bench.app);
    bench.press(Key::A);
    settled(&bench.app);
    let paused_view = bench.app.music.view();
    assert!(matches!(paused_view.status, Status::Paused(_)));
    assert!(paused_view.elapsed >= 9_000, "elapsed={}", paused_view.elapsed);
    bench.press(Key::B);

    // Playing row shows Playing icon and label on A.
    assert_eq!(rows(&mut bench)[0].0, FileKind::Playing);
    let (list_top, list_bottom) = bench.screens();
    let Bottom::FilePanel(playing_panel) = list_bottom.body else { panic!("not FilePanel") };
    assert_eq!(playing_panel.primary, Some(language::string(Label::ControlPlaying)));
    assert!(list_top.hints.iter().any(|h| *h.keys == [Key::A] && h.label == language::string(Label::ControlPlaying)));

    // Pressing A re-opens Playing without restarting the paused song.
    bench.press(Key::A);
    assert!(matches!(top(&mut bench), Top::Playing(_)));
    settled(&bench.app);
    let reopened = bench.app.music.view();
    assert_eq!(reopened.status, paused_view.status, "opening player must not restart track");
    assert!(reopened.elapsed >= 9_000, "elapsed must not reset to zero");

    // Moving cursor to another song restores the Play label.
    bench.press(Key::B);
    bench.press(Key::Down);
    let Bottom::FilePanel(other_panel) = bench.screens().1.body else { panic!("not FilePanel") };
    assert_eq!(other_panel.primary, Some(language::string(Label::ControlPlay)));

    // Pressing A on another song starts it immediately.
    bench.press(Key::A);
    settled(&bench.app);
    let Top::Playing(switched) = top(&mut bench) else { panic!("not Playing") };
    assert_eq!(switched.title, "Beta");
    assert_eq!(bench.app.music.view().status, Status::Playing);
    bench.app.music.quit();
}

#[test]
fn playing_row_comparison_is_fat32_case_insensitive() {
    let mut bench = on("music-case-match", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/music").unwrap();
    bench.app.sd.write_all("/music/Track.wav", &wav()).unwrap();
    for _ in 0..3 {
        bench.nav.tick(&bench.app, true);
    }
    bench.tap(Touch::Tab(Tab::Music));

    // Launch track using differently-cased FAT32 path.
    let track = server::music::queue::Track {
        path: "/MUSIC/track.WAV".into(),
        title: "Track".into(),
        detail: String::new(),
        millis: None,
    };
    bench.app.music.send(
        &bench.app,
        server::music::player::Command::Play { tracks: vec![track].into(), first: 0, seed: 1, start_ms: 0 },
    );
    settled(&bench.app);

    assert_eq!(rows(&mut bench)[0].0, FileKind::Playing);
    let Bottom::FilePanel(panel) = bench.screens().1.body else { panic!("not FilePanel") };
    assert_eq!(panel.primary, Some(language::string(Label::ControlPlaying)));
    bench.app.music.quit();
}

#[test]
fn folder_cover_loads_off_thread_reuses_cache_and_discards_stale_results() {
    let mut bench = music("music-cover-cache", &["Album/01.wav", "Album/02.wav", "Other/03.wav"]);
    bench.app.sd.write_all("/music/Album/folder.jpg", &tiny_jpeg(220)).unwrap();
    bench.app.sd.write_all("/music/Other/cover.jpg", &tiny_jpeg(40)).unwrap();

    // Open Album and play 01.wav on the sync lane.
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);
    let Top::Playing(first) = top(&mut bench) else { panic!("not Playing") };
    let art_first = first.cover.expect("folder cover loaded");
    assert_eq!((art_first.width, art_first.height), (COVER_SIZE as usize, COVER_SIZE as usize));

    // Skip to 02.wav: reuses cached folder Arc.
    bench.press(Key::Down);
    settled(&bench.app);
    let Top::Playing(second) = top(&mut bench) else { panic!("not Playing") };
    let art_second = second.cover.expect("shared folder cover reused");
    assert!(Arc::ptr_eq(&art_first, &art_second), "shared folder art reuses exact Arc");

    // Invalidation clears cache when folder changes.
    ended(&bench.app.state, Kind::Upload, "/music/Album/folder.jpg");
    bench.screens();
    let Top::Playing(reloaded) = top(&mut bench) else { panic!("not Playing") };
    let art_reloaded = reloaded.cover.expect("cover reloads after invalidation");
    assert!(!Arc::ptr_eq(&art_first, &art_reloaded));

    // Test stale discard with async worker thread.
    bench.press(Key::B);
    bench.press(Key::B);
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let guard = pause.locked();

    // Play Other/03.wav while paused, then switch to Album/01.wav.
    bench.press(Key::A);
    settled(&bench.app);
    let Top::Playing(loading) = top(&mut bench) else { panic!("not Playing") };
    assert!(loading.cover.is_none(), "cover absent while off-thread decode runs");

    // Switch playback back to Album/01.wav before Other/03.wav's decode finishes.
    bench.press(Key::B);
    bench.press(Key::B);
    bench.screens();
    bench.press(Key::Up);
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);
    drop(guard);
    wait_cover(&bench);

    // Stale Other/03.wav cover discarded; Album/01.wav loads fresh.
    let Top::Playing(after_discard) = top(&mut bench) else { panic!("not Playing") };
    assert!(after_discard.cover.is_none(), "stale dark cover must not appear");
    assert!(bench.nav.music.covers.current(Some("/music/Other/03.wav")).is_none(), "stale track must not be cached");
    wait_cover(&bench);
    let Top::Playing(final_playing) = top(&mut bench) else { panic!("not Playing") };
    let final_art = final_playing.cover.expect("current track cover loaded");
    assert_eq!(final_art.pixels()[0], art_reloaded.pixels()[0], "stale cover was discarded");
    bench.app.music.quit();
}

#[test]
fn parent_folder_and_mid_flight_invalidation_reload_cover_and_wakeup_redraw() {
    let mut bench = on("music-cover-hardening", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/music/GTA/Disc2").unwrap();
    bench.app.sd.write_all("/music/GTA/folder.jpg", &tiny_jpeg(220)).unwrap();
    bench.app.sd.write_all("/music/GTA/Disc2/01.wav", &make_wav(30, "Track", "Band", "GTA", Some(1))).unwrap();
    for _ in 0..3 {
        bench.nav.tick(&bench.app, true);
    }
    bench.tap(Touch::Tab(Tab::Music));

    // Open GTA -> Disc2 and play nested track.
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);
    let Top::Playing(first) = top(&mut bench) else { panic!("not Playing") };
    let first_art = first.cover.expect("parent folder cover loaded");

    // Unrelated upload outside /music keeps cached nested cover.
    ended(&bench.app.state, Kind::Upload, "/other/unrelated.txt");
    let Top::Playing(still_cached) = top(&mut bench) else { panic!("not Playing") };
    assert!(Arc::ptr_eq(&first_art, &still_cached.cover.expect("still cached")));

    // Parent folder upload invalidates nested track cover.
    bench.app.sd.write_all("/music/GTA/folder.jpg", &tiny_jpeg(40)).unwrap();
    ended(&bench.app.state, Kind::Upload, "/music/GTA/folder.jpg");
    let Top::Playing(updated) = top(&mut bench) else { panic!("not Playing") };
    let updated_art = updated.cover.expect("parent cover reloaded");
    assert_ne!(first_art.pixels()[0], updated_art.pixels()[0], "reloaded darker parent cover");

    // Pause track and enable async worker lane.
    bench.press(Key::A);
    settled(&bench.app);
    assert!(matches!(bench.app.music.view().status, Status::Paused(_)));
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let guard = pause.locked();

    // Evict cover while paused so async decode runs in background.
    ended(&bench.app.state, Kind::Upload, "/music/GTA/folder.jpg");
    let Top::Playing(waiting) = top(&mut bench) else { panic!("not Playing") };
    assert!(waiting.cover.is_none());
    assert!(!bench.nav.music.is_moving());
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), ui::pace::Pace::Still { .. }));

    // Paused player with finished cover decode wakes redraw.
    drop(guard);
    wait_cover(&bench);
    assert!(bench.nav.music.is_moving(), "finished cover decode wakes redraw");
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), ui::pace::Pace::Moving));
    let Top::Playing(arrived) = top(&mut bench) else { panic!("not Playing") };
    assert!(arrived.cover.is_some());
    assert!(!bench.nav.music.is_moving());

    // Mid-flight invalidation discards old cover and reloads updated art.
    let guard = pause.locked();
    ended(&bench.app.state, Kind::Upload, "/music/GTA/folder.jpg");
    let Top::Playing(reloading) = top(&mut bench) else { panic!("not Playing") };
    assert!(reloading.cover.is_none());
    bench.app.sd.write_all("/music/GTA/folder.jpg", &tiny_jpeg(220)).unwrap();
    ended(&bench.app.state, Kind::Upload, "/music/GTA/folder.jpg");
    bench.screens();
    drop(guard);
    wait_cover(&bench);
    let Top::Playing(after_mid_flight) = top(&mut bench) else { panic!("not Playing") };
    assert!(after_mid_flight.cover.is_none(), "invalidated mid-flight cover discarded");
    assert!(bench.nav.music.covers.current(Some("/music/GTA/Disc2/01.wav")).is_none());
    wait_cover(&bench);
    let Top::Playing(fresh) = top(&mut bench) else { panic!("not Playing") };
    let fresh_art = fresh.cover.expect("fresh cover loaded after mid-flight discard");
    assert_eq!(fresh_art.pixels()[0], first_art.pixels()[0], "loaded new bright cover");

    // Switching music root clears cached cover entries.
    bench.app.music.send(&bench.app, server::music::player::Command::Stop);
    settled(&bench.app);
    bench
        .app
        .update_settings(|settings| settings.music_folder = server::config::Folder::parse("/other-music").unwrap());
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    bench.screens();
    assert_eq!(bench.nav.music.covers.track_cache_len(), 0);
    bench.app.music.quit();
}

#[test]
fn cover_lru_cache_stays_bounded_and_corrupt_cover_stays_none() {
    let names: Vec<String> = (0..10).map(|i| format!("t{i:02}.wav")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut bench = music("music-cover-lru", &refs);
    bench.app.sd.write_all("/music/cover.jpg", b"not a valid jpeg").unwrap();

    bench.press(Key::A);
    settled(&bench.app);
    for _ in 0..10 {
        let Top::Playing(playing) = top(&mut bench) else { panic!("not Playing") };
        assert!(playing.cover.is_none(), "corrupt cover yields None");
        bench.press(Key::Down);
        settled(&bench.app);
    }
    assert!(bench.nav.music.covers.track_cache_len() <= super::super::cover::COVER_CACHE_MAX);
    bench.app.music.quit();
}

#[test]
fn playlists_favorites_play_shows_cover_art_favorite_star_and_reopens_without_restart() {
    let mut bench = on("music-cover-fav-playlist", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/music/Coastal").unwrap();
    bench.app.sd.write_all("/music/Coastal/cover.jpg", &tiny_jpeg(210)).unwrap();
    bench.app.sd.write_all("/music/Coastal/01.wav", &make_wav(30, "Harbour", "Tide", "Coastal", Some(1))).unwrap();
    for _ in 0..3 {
        bench.nav.tick(&bench.app, true);
    }
    bench.tap(Touch::Tab(Tab::Music));
    bench.nav.music.playlists.toggle_favorite("/music/Coastal/01.wav").unwrap();

    // Open Playlists -> Favorites and press A once.
    bench.tap(Touch::Filter(3));
    bench.press(Key::A);
    assert_eq!(rows(&mut bench)[0].0, FileKind::Audio);
    bench.press(Key::A);
    settled(&bench.app);

    // Now Playing shows both decoded cover art and favorite star.
    let Top::Playing(playing) = top(&mut bench) else { panic!("first A in Favorites opens Playing") };
    assert!(playing.cover.is_some(), "cover loaded when played from Favorites");
    assert!(playing.is_favorite, "favorite star active on Now Playing");

    // Seek, pause, and press B back to Favorites.
    bench.press(Key::Right);
    settled(&bench.app);
    bench.press(Key::A);
    settled(&bench.app);
    let paused = bench.app.music.view();
    assert!(matches!(paused.status, Status::Paused(_)) && paused.elapsed >= 9_000);
    bench.press(Key::B);

    // Favorites row marks active track and labels A as Playing.
    assert_eq!(rows(&mut bench)[0].0, FileKind::Playing);
    let (fav_top, fav_bottom) = bench.screens();
    let Bottom::FilePanel(panel) = fav_bottom.body else { panic!("not FilePanel") };
    assert_eq!(panel.primary, Some(language::string(Label::ControlPlaying)));
    assert!(fav_top.hints.iter().any(|h| *h.keys == [Key::A] && h.label == language::string(Label::ControlPlaying)));

    // Pressing A re-opens Playing without restarting the paused song.
    bench.press(Key::A);
    assert!(matches!(top(&mut bench), Top::Playing(_)));
    settled(&bench.app);
    assert_eq!(bench.app.music.view().status, paused.status);
    assert!(bench.app.music.view().elapsed >= 9_000);

    // Toggling favorite off in Options keeps album cover art intact.
    bench.press(Key::X);
    bench.press(Key::A);
    let Top::Playing(unfav) = top(&mut bench) else { panic!("not Playing") };
    assert!(!unfav.is_favorite && unfav.cover.is_some());

    // Albums view also labels active track Playing and opens Playing.
    bench.press(Key::B);
    bench.press(Key::B);
    bench.tap(Touch::Filter(2));
    bench.screens();
    bench.press(Key::A);
    assert_eq!(rows(&mut bench)[0].0, FileKind::Playing);
    let Bottom::FilePanel(album_panel) = bench.screens().1.body else { panic!("not FilePanel") };
    assert_eq!(album_panel.primary, Some(language::string(Label::ControlPlaying)));
    bench.press(Key::A);
    assert!(matches!(top(&mut bench), Top::Playing(_)));
    bench.app.music.quit();
}
