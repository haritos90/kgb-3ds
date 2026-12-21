use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use server::lock::LockExt;
use server::music::player::Status;
use server::paths;
use server::period::SLOW_LISTING;
use ui::Label;
use ui::model::{Bottom, FileKind, Key, Tab, Top, Touch};

use super::super::Page;
use super::{music, names, read_ahead, top};
use crate::buttons::Buttons;
use crate::language;
use crate::nav::tests::on;
use crate::nav::{Flow, Keys};
use crate::tests::{Bench, settled, wav};
use crate::whole::FsExt;

/// A WAV file of `seconds` duration with INFO tags.
pub(super) fn make_wav(seconds: usize, title: &str, artist: &str, album: &str, track: Option<u32>) -> Vec<u8> {
    let rate: u32 = 8000;
    let data = vec![0u8; rate as usize * 2 * seconds];
    let mut fmt = Vec::new();
    fmt.extend(1u16.to_le_bytes());
    fmt.extend(1u16.to_le_bytes());
    fmt.extend(rate.to_le_bytes());
    fmt.extend((rate * 2).to_le_bytes());
    fmt.extend(2u16.to_le_bytes());
    fmt.extend(16u16.to_le_bytes());

    let mut list = b"INFO".to_vec();
    let track_str = track.map_or_default(|n| n.to_string());
    let fields: [(&[u8; 4], &str); 4] = [(b"INAM", title), (b"IART", artist), (b"IPRD", album), (b"ITRK", &track_str)];
    for (id, text) in fields {
        if text.is_empty() {
            continue;
        }
        let mut value = text.as_bytes().to_vec();
        value.push(0);
        list.extend(id);
        list.extend((value.len() as u32).to_le_bytes());
        list.extend(&value);
        if value.len() % 2 == 1 {
            list.push(0);
        }
    }

    let mut body = b"WAVE".to_vec();
    for (id, chunk) in [(*b"fmt ", fmt.as_slice()), (*b"LIST", list.as_slice()), (*b"data", data.as_slice())] {
        body.extend(id);
        body.extend((chunk.len() as u32).to_le_bytes());
        body.extend(chunk);
    }
    let mut file = b"RIFF".to_vec();
    file.extend((body.len() as u32).to_le_bytes());
    file.extend(body);
    file
}

pub(super) fn wait_collect(bench: &Bench) {
    let limit = Instant::now() + Duration::from_secs(2);
    while !bench.nav.music.collecting.has_result() && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(bench.nav.music.collecting.has_result(), "background collection did not finish");
}

#[test]
fn mini_player_tap_y_key_and_tab_retap_jump_to_now_playing() {
    let mut bench = music("music-quick-return", &["a.wav", "Sub/b.wav"]);
    // Idle shortcuts stay on List before prepare runs.
    bench.nav.take_turn();
    bench.tap(Touch::Playing);
    assert_eq!(bench.nav.music.page, Page::List);
    assert!(matches!(top(&mut bench), Top::Files(_)));
    bench.press(Key::Y);
    assert_eq!(bench.nav.music.page, Page::List);
    assert!(matches!(top(&mut bench), Top::Files(_)));
    bench.nav.take_turn();
    bench.tap(Touch::Tab(Tab::Music));
    assert!(bench.nav.take_turn().is_none(), "idle re-tap must not turn");
    assert_eq!(bench.nav.music.page, Page::List, "idle re-tap stays on List before prepare");
    assert!(matches!(top(&mut bench), Top::Files(_)));

    // Start playing a.wav, return to list, then browse into Sub.
    bench.press(Key::Down);
    bench.press(Key::A);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().status, Status::Playing);
    bench.press(Key::B);
    bench.press(Key::Up);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["b"]);

    // Tapping the mini-player strip opens Now Playing.
    bench.tap(Touch::Playing);
    assert!(matches!(top(&mut bench), Top::Playing(_)), "mini-player tap opens Playing");

    // Re-tapping Tab::Music on Playing returns to List.
    bench.tap(Touch::Tab(Tab::Music));
    assert_eq!(names(&mut bench), ["b"], "tab re-tap returns to List");

    // Pressing Y on List returns to Now Playing.
    bench.press(Key::Y);
    assert!(matches!(top(&mut bench), Top::Playing(_)), "Y opens Playing");

    // Leaving with B and re-tapping Tab::Music opens Playing.
    bench.press(Key::B);
    assert!(matches!(top(&mut bench), Top::Files(_)));
    bench.tap(Touch::Tab(Tab::Music));
    assert!(matches!(top(&mut bench), Top::Playing(_)), "tab re-tap from List opens Playing");

    bench.app.music.quit();
}

#[test]
fn files_tab_plays_audio_queueing_siblings_and_opens_now_playing() {
    let mut bench = on("files-play-audio", Tab::Files);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/downloads/ost").unwrap();
    for file in ["01.wav", "02.wav", "03.wav", "._02.wav"] {
        bench.app.sd.write_all(&format!("/downloads/ost/{file}"), &wav()).unwrap();
    }
    bench.app.sd.write_all("/downloads/ost/readme.txt", b"notes").unwrap();
    bench.app.update_settings(|settings| settings.files.has_hidden = true);
    bench.nav.files.show("/downloads/ost/02.wav");
    bench.screens();

    // Verify Audio icon and Play primary action in Files tab.
    let (top_screen, bottom_screen) = bench.screens();
    let Top::Files(list) = top_screen.body else { panic!("not Files list") };
    let cursor = list.rows.cursor.expect("cursor on 02.wav");
    assert_eq!(list.rows.rows[cursor].name, "02.wav");
    assert_eq!(list.rows.rows[cursor].kind, FileKind::Audio);
    let Bottom::FilePanel(panel) = bottom_screen.body else { panic!("not FilePanel") };
    assert_eq!(panel.primary, Some(language::string(Label::ControlPlay)));

    // Verify X Options offers Play for the selected audio file.
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Options grid") };
    assert!(grid.cells.iter().any(|cell| cell.label == language::string(Label::ActionPlay) && cell.is_enabled));
    bench.press(Key::B);

    // Pressing A queues visible non-concealed siblings and opens Playing.
    bench.press(Key::A);
    let (now_top, now_bottom) = bench.screens();
    assert_eq!(now_bottom.tab, Tab::Music);
    assert!(matches!(now_top.body, Top::Playing(_)), "switches immediately to Playing");
    if let Bottom::Player(player) = &now_bottom.body {
        assert_ne!(player.position, "1 of 0", "never flashes 1 of 0");
    }
    settled(&bench.app);
    let view = bench.app.music.view();
    assert_eq!(view.status, Status::Playing);
    assert_eq!(view.now, Some(1), "starts at selected 02.wav");
    let queued: Vec<&str> = view.tracks.as_ref().expect("tracks").iter().map(|track| track.path.as_str()).collect();
    assert_eq!(queued, ["/downloads/ost/01.wav", "/downloads/ost/02.wav", "/downloads/ost/03.wav"]);
    bench.app.music.quit();
}

#[test]
fn playing_page_supports_circle_pad_edge_track_skip_and_hold_repeat_seek() {
    let mut bench = on("music-cpad-controls", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/music").unwrap();
    for name in ["a.wav", "b.wav", "c.wav"] {
        bench.app.sd.write_all(&format!("/music/{name}"), &make_wav(40, name, "", "", None)).unwrap();
    }
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    settled(&bench.app);
    assert!(matches!(top(&mut bench), Top::Playing(_)));
    assert_eq!(bench.app.music.view().now, Some(0));

    // Circle Pad Down initial tilt advances one song.
    bench.keys(&Keys::new(Buttons::CPAD_DOWN, Buttons::CPAD_DOWN, Buttons::empty(), (Buttons::CPAD_DOWN, 0), None));
    settled(&bench.app);
    assert_eq!(bench.app.music.view().now, Some(1));

    // Circle Pad Down hold-repeat does NOT skip additional songs.
    for _ in 0..3 {
        bench.keys(&Keys::new(Buttons::empty(), Buttons::CPAD_DOWN, Buttons::empty(), (Buttons::CPAD_DOWN, 0), None));
        settled(&bench.app);
    }
    assert_eq!(bench.app.music.view().now, Some(1), "holding Circle Pad must not skip multiple songs");

    // D-pad Down repeat without edge does not skip songs.
    bench.keys(&Keys::new(Buttons::DPAD_DOWN, Buttons::DPAD_DOWN, Buttons::empty(), (Buttons::DPAD_DOWN, 0), None));
    settled(&bench.app);
    assert_eq!(bench.app.music.view().now, Some(1), "holding D-pad must not skip multiple songs");

    // Circle Pad Right tilts +10s, and hold-repeat keeps seeking.
    bench.keys(&Keys::new(Buttons::CPAD_RIGHT, Buttons::CPAD_RIGHT, Buttons::empty(), (Buttons::CPAD_RIGHT, 0), None));
    settled(&bench.app);
    let after_first = bench.app.music.view().elapsed;
    assert!((9_000..=11_000).contains(&after_first), "first seek: {after_first} ms");

    bench.keys(&Keys::new(Buttons::empty(), Buttons::CPAD_RIGHT, Buttons::empty(), (Buttons::CPAD_RIGHT, 0), None));
    settled(&bench.app);
    let after_repeat = bench.app.music.view().elapsed;
    assert!((19_000..=21_000).contains(&after_repeat), "repeat seek: {after_repeat} ms");

    // Circle Pad Left hold-repeat seeks back -10s.
    bench.keys(&Keys::new(Buttons::empty(), Buttons::CPAD_LEFT, Buttons::empty(), (Buttons::CPAD_LEFT, 0), None));
    settled(&bench.app);
    let after_back = bench.app.music.view().elapsed;
    assert!((9_000..=11_000).contains(&after_back), "back seek: {after_back} ms");

    // On-screen touch buttons still work.
    bench.tap(Touch::Key(Key::Down));
    settled(&bench.app);
    assert_eq!(bench.app.music.view().now, Some(2));
    bench.keys(&Keys::new(Buttons::CPAD_UP, Buttons::CPAD_UP, Buttons::empty(), (Buttons::CPAD_UP, 0), None));
    settled(&bench.app);
    assert_eq!(bench.app.music.view().now, Some(1));

    bench.app.music.quit();
}

#[test]
fn seek_preview_updates_top_and_bottom_timestamps_before_commit() {
    let mut bench = on("music-seek-preview", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/music").unwrap();
    bench.app.sd.write_all("/music/long.wav", &make_wav(60, "Long Song", "", "", None)).unwrap();
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    settled(&bench.app);

    assert!(bench.nav.set_seek_preview(Some(500)));
    assert!(!bench.nav.set_seek_preview(Some(500)), "unchanged preview returns false");
    let (top_screen, bottom_screen) = bench.screens();
    let Top::Playing(playing) = top_screen.body else { panic!("not Playing") };
    assert_eq!((playing.permille, playing.elapsed.as_str(), playing.length.as_str()), (500, "0:30", "1:00"));
    let Bottom::Player(panel) = bottom_screen.body else { panic!("not PlayerPanel") };
    assert_eq!((panel.seeking, panel.elapsed.as_str(), panel.length.as_str()), (Some(500), "0:30", "1:00"));

    bench.tap(Touch::Seek(500));
    settled(&bench.app);
    let elapsed = bench.app.music.view().elapsed;
    assert!((29_000..=31_000).contains(&elapsed), "committed seek: {elapsed} ms");
    bench.app.music.quit();
}

#[test]
fn music_search_filters_by_title_artist_album_and_filename_and_b_clears() {
    let mut bench = on("music-search", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/music/JazzClub").unwrap();
    bench.app.sd.write_all("/music/JazzClub/club.wav", &wav()).unwrap();
    bench
        .app
        .sd
        .write_all(
            "/music/track_alpha.wav",
            &make_wav(1, "Harbour Lights", "Northbound Tide", "Coastal Drive", Some(1)),
        )
        .unwrap();
    bench
        .app
        .sd
        .write_all("/music/track_beta.wav", &make_wav(1, "Blue Train", "John Coltrane", "Blue Note", Some(2)))
        .unwrap();
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    assert_eq!(names(&mut bench), ["JazzClub", "Blue Train", "Harbour Lights"]);

    // L+R opens search keyboard.
    let chord =
        Keys::new(Buttons::empty(), Buttons::empty(), Buttons::empty(), (Buttons::empty(), 0), None).with_chord(true);
    assert!(matches!(bench.keys(&chord), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("coltrane".into()));
    assert_eq!(names(&mut bench), ["Blue Train"], "matches by artist");
    let Top::Files(list) = top(&mut bench) else { panic!("not list") };
    assert_eq!(list.search, "coltrane");

    // Match by album.
    assert!(matches!(bench.keys(&chord), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("coastal".into()));
    assert_eq!(names(&mut bench), ["Harbour Lights"], "matches by album");

    // Match by filename.
    assert!(matches!(bench.keys(&chord), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("track_beta".into()));
    assert_eq!(names(&mut bench), ["Blue Train"], "matches by filename");

    // Match by folder name.
    assert!(matches!(bench.keys(&chord), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("jazz".into()));
    assert_eq!(names(&mut bench), ["JazzClub"], "matches folder");

    // Unmatched query stays on Files list with empty rows.
    assert!(matches!(bench.keys(&chord), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("zzzzzz".into()));
    assert_eq!(names(&mut bench), Vec::<String>::new());
    let Bottom::FilePanel(panel) = bench.screens().1.body else { panic!("not FilePanel") };
    assert!(panel.is_searched && panel.item.is_none());

    // B clears search instead of leaving folder.
    bench.press(Key::B);
    assert_eq!(names(&mut bench), ["JazzClub", "Blue Train", "Harbour Lights"]);

    // Tapping Search icon opens search, tapping it again clears search.
    assert!(matches!(bench.tap(Touch::Search), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("blue".into()));
    assert_eq!(names(&mut bench), ["Blue Train"]);
    bench.tap(Touch::Search);
    assert_eq!(names(&mut bench), ["JazzClub", "Blue Train", "Harbour Lights"]);
}

#[test]
fn music_sort_orders_songs_by_track_title_artist_length_and_direction() {
    let mut bench = on("music-sort", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/music").unwrap();
    bench.app.sd.write_all("/music/01.wav", &make_wav(5, "Zebra", "Beta Band", "Album", Some(1))).unwrap();
    bench.app.sd.write_all("/music/02.wav", &make_wav(1, "Alpha", "Alpha Band", "Album", Some(2))).unwrap();
    bench.app.sd.write_all("/music/03.wav", &make_wav(3, "Middle", "", "", Some(3))).unwrap();
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    assert_eq!(names(&mut bench), ["Zebra", "Alpha", "Middle"], "default track order");

    // Open Sort with SELECT, pick Title (row 1).
    bench.press(Key::Select);
    bench.tap(Touch::Row(1));
    assert_eq!(names(&mut bench), ["Alpha", "Middle", "Zebra"], "Title A-Z");
    let Top::Files(list) = top(&mut bench) else { panic!("not list") };
    assert!(list.summary.contains("Title"), "summary shows active sort: {}", list.summary);

    // Flip Order to Descending (row 4).
    bench.tap(Touch::Row(4));
    assert_eq!(names(&mut bench), ["Zebra", "Middle", "Alpha"], "Title Z-A");

    // Pick Artist (row 2): tagged artists A-Z, untagged last.
    bench.tap(Touch::Row(2));
    assert_eq!(names(&mut bench), ["Alpha", "Zebra", "Middle"], "Artist A-Z, untagged last");

    // Pick Length (row 3): shortest first, then longest first.
    bench.tap(Touch::Row(3));
    assert_eq!(names(&mut bench), ["Alpha", "Middle", "Zebra"], "Length ascending");
    bench.tap(Touch::Row(4));
    assert_eq!(names(&mut bench), ["Zebra", "Middle", "Alpha"], "Length descending");

    // Cursor stays on Zebra; move up to Middle.
    bench.tap(Touch::Row(1));
    assert_eq!(names(&mut bench), ["Alpha", "Middle", "Zebra"], "Title ascending");
    bench.press(Key::B);
    bench.press(Key::Up);
    bench.press(Key::A);
    settled(&bench.app);
    let view = bench.app.music.view();
    let tracks = view.tracks.expect("tracks");
    let titles: Vec<&str> = tracks.iter().map(|track| track.title.as_str()).collect();
    assert_eq!(titles, ["Alpha", "Middle", "Zebra"]);
    assert_eq!(view.now, Some(1), "starts at sorted index, not source index");
    assert_eq!(tracks[1].title, "Middle");
    bench.app.music.quit();
}

#[test]
fn folder_options_play_all_and_shuffle_all_collect_recursively_off_thread() {
    let mut bench = music("music-play-all", &["AlbumA/a1.wav", "AlbumA/Disc2/a2.wav", "AlbumB/b1.wav"]);
    bench.app.sd.mkdirs("/music/Empty").unwrap();
    bench.app.sd.write_all("/music/Empty/notes.txt", b"none").unwrap();
    bench.nav.music.folders.retain(|_| false);
    bench.nav.music.is_stale = true;
    bench.screens();
    assert_eq!(names(&mut bench), ["AlbumA", "AlbumB", "Empty"]);

    // Run on a worker thread to test cancellation.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();

    // Open Options on AlbumA (cursor 0).
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Options grid") };
    assert_eq!(grid.note, "AlbumA");
    assert!(grid.cells[0].is_enabled && grid.cells[1].is_enabled);

    // Hold worker past SLOW_LISTING, then cancel with B.
    let guard = pause.locked();
    bench.press(Key::A);
    let started = Instant::now();
    bench.screens_at(started);
    let (slow_top, _) = bench.screens_at(started + SLOW_LISTING + Duration::from_millis(10));
    let Top::Notice(notice) = slow_top.body else { panic!("expected collecting notice") };
    assert_eq!(notice.lines[0].text, language::string(Label::MusicCollecting));
    bench.press(Key::B);
    drop(guard);
    wait_collect(&bench);
    bench.screens();
    assert!(matches!(top(&mut bench), Top::Files(_)), "cancelled Play all stayed on List");
    assert_eq!(bench.app.music.view().status, Status::Stopped);

    // Trigger Play all again and let it complete.
    bench.press(Key::X);
    bench.press(Key::A);
    wait_collect(&bench);
    let (playing_top, _) = bench.screens();
    assert!(matches!(playing_top.body, Top::Playing(_)), "Play all opens Playing");
    settled(&bench.app);
    let view = bench.app.music.view();
    assert_eq!(view.status, Status::Playing);
    assert!(!view.shuffle, "Play all starts unshuffled");
    let collected: Vec<&str> = view.tracks.as_ref().expect("tracks").iter().map(|track| track.path.as_str()).collect();
    assert_eq!(collected, ["/music/AlbumA/a1.wav", "/music/AlbumA/Disc2/a2.wav"]);

    // Verify Empty subfolder disables Play all and Shuffle all.
    bench.press(Key::B);
    bench.press(Key::Down);
    bench.press(Key::Down);
    bench.press(Key::X);
    let Bottom::Grid(empty_grid) = bench.screens().1.body else { panic!("not Options grid") };
    assert_eq!(empty_grid.note, "Empty");
    assert!(!empty_grid.cells[0].is_enabled && !empty_grid.cells[1].is_enabled);
    bench.press(Key::B);

    // Run Shuffle all on current folder with four songs.
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    bench.app.sd.write_all("/music/root.wav", &wav()).unwrap();
    bench.nav.music.folders.retain(|_| false);
    bench.nav.music.is_stale = true;
    bench.screens();
    // Move to root.wav so Song Options offers Shuffle all.
    bench.press(Key::Down);
    bench.press(Key::X);
    bench.tap(Touch::Row(3));
    bench.screens();
    settled(&bench.app);
    let view = bench.app.music.view();
    assert!(view.is_live() && view.shuffle, "Shuffle all enables shuffle");
    let mut paths_all: Vec<&str> =
        view.tracks.as_ref().expect("tracks").iter().map(|track| track.path.as_str()).collect();
    paths_all.sort_unstable();
    assert_eq!(
        paths_all,
        ["/music/AlbumA/Disc2/a2.wav", "/music/AlbumA/a1.wav", "/music/AlbumB/b1.wav", "/music/root.wav"]
    );
    bench.app.music.quit();
}

#[test]
fn recursive_collector_respects_depth_limit() {
    let bench = on("music-collect-depth", Tab::Home);
    let mut dir = String::from("/music");
    for level in 1..=10 {
        dir = paths::join(&dir, &format!("d{level}"));
        bench.app.sd.mkdirs(&dir).unwrap();
        bench.app.sd.write_all(&paths::join(&dir, &format!("t{level}.wav")), &wav()).unwrap();
    }
    let cache = server::music::cache::Cache::default();
    let cancel = AtomicBool::new(false);
    let tracks = super::super::collect::collect_tracks(bench.app.sd.as_ref(), "/music", &cache, &cancel, None, || {});
    assert_eq!(tracks.len(), super::super::collect::DEPTH_MAX - 1);
}
