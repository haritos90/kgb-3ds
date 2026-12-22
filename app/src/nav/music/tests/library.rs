use std::time::Instant;

use server::music::playlists::Playlists;
use server::paths;
use ui::Label;
use ui::model::{Acts, Bottom, FileKind, Key, MusicView, Opens, Tab, Top, Touch};

use super::ux::make_wav;
use super::{names, read_ahead, rows, top};
use crate::buttons::Buttons;
use crate::language;
use crate::nav::tests::on;
use crate::nav::{Flow, Keys};
use crate::period::CONFIRM_GUARD;
use crate::tests::{Bench, settled, wav};
use crate::whole::FsExt;

/// Seeds a music library with artists, albums, and untagged tracks.
fn library_bench(name: &str) -> Bench {
    let mut bench = on(name, Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    let files = [
        ("/music/Ada/Dawn/02.wav", make_wav(2, "Second", "Ada", "Dawn", Some(2))),
        ("/music/Ada/Dawn/01.wav", make_wav(1, "First", "Ada", "Dawn", Some(1))),
        ("/music/Ada/Dusk/01.wav", make_wav(3, "Sunset", "Ada", "Dusk", Some(1))),
        ("/music/Bea/Solo/01.wav", make_wav(2, "Alone", "Bea", "Solo", Some(1))),
        ("/music/loose.wav", wav()),
    ];
    for (path, bytes) in files {
        bench.app.sd.mkdirs(paths::parent(path)).unwrap();
        bench.app.sd.write_all(path, &bytes).unwrap();
    }
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench
}

fn search_for(bench: &mut Bench, query: &str) {
    let chord =
        Keys::new(Buttons::empty(), Buttons::empty(), Buttons::empty(), (Buttons::empty(), 0), None).with_chord(true);
    assert!(matches!(bench.keys(&chord), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some(query.into()));
}

#[test]
fn view_switcher_browses_folders_artists_albums_and_playlists() {
    let mut bench = library_bench("music-library-views");
    let Bottom::FilePanel(panel) = bench.screens().1.body else { panic!("not FilePanel") };
    assert_eq!(panel.acts, Acts::Songs(MusicView::Folders));

    // Switch to Artists via view chip tap.
    bench.tap(Touch::Filter(1));
    bench.screens();
    let Bottom::FilePanel(panel) = bench.screens().1.body else { panic!("not FilePanel") };
    assert_eq!(panel.acts, Acts::Songs(MusicView::Artists));
    assert_eq!(
        rows(&mut bench),
        [
            (FileKind::Artist, "Ada".into()),
            (FileKind::Artist, "Bea".into()),
            (FileKind::Artist, language::string(Label::MusicUnknownArtist)),
        ]
    );

    // Search filters Artists; B clears search keeping Bea selected.
    search_for(&mut bench, "bea");
    assert_eq!(names(&mut bench), ["Bea"]);
    bench.press(Key::B);
    assert_eq!(names(&mut bench).len(), 3);

    // Move back up to Ada; opens All songs plus albums.
    bench.press(Key::Up);
    bench.press(Key::A);
    assert_eq!(
        rows(&mut bench),
        [
            (FileKind::Audio, language::string(Label::MusicAllSongs)),
            (FileKind::Album, "Dawn".into()),
            (FileKind::Album, "Dusk".into()),
        ]
    );

    // Opening Dawn shows songs in track order.
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["First", "Second"]);
    bench.press(Key::A);
    assert!(matches!(top(&mut bench), Top::Playing(_)), "first A in Artists opens Playing");
    settled(&bench.app);
    assert_eq!(bench.app.music.view().tracks.as_ref().unwrap().len(), 2);

    // Back shows Playing label in Dawn, then returns to Artists.
    bench.press(Key::B);
    let Bottom::FilePanel(dawn_panel) = bench.screens().1.body else { panic!("not FilePanel") };
    assert_eq!(dawn_panel.primary, Some(language::string(Label::ControlPlaying)));
    bench.press(Key::B);
    let Top::Files(list) = top(&mut bench) else { panic!("not Files") };
    assert_eq!(list.rows.cursor, Some(1));
    bench.press(Key::B);
    assert_eq!(names(&mut bench).len(), 3);

    // Single-album artist opens straight to its songs.
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["Alone"]);

    // Right cycles view to Albums with Group Options.
    bench.press(Key::Right);
    assert_eq!(
        rows(&mut bench),
        [
            (FileKind::Album, "Dawn".into()),
            (FileKind::Album, "Dusk".into()),
            (FileKind::Album, "Solo".into()),
            (FileKind::Album, language::string(Label::MusicUnknownAlbum)),
        ]
    );
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Group Options") };
    assert_eq!(grid.cells.len(), 4);
    assert_eq!(grid.cells[0].label, language::string(Label::ActionPlayAll));
    assert_eq!(grid.cells[3].label, language::string(Label::SettingMusicFolder));
    bench.press(Key::A);
    settled(&bench.app);
    let tracks = bench.app.music.view().tracks.unwrap();
    assert_eq!(tracks.iter().map(|track| track.title.as_str()).collect::<Vec<_>>(), ["First", "Second"]);
    bench.press(Key::B);

    // Switch to Playlists via chip; Favorites always stays first.
    bench.tap(Touch::Filter(3));
    assert_eq!(
        rows(&mut bench),
        [
            (FileKind::Favorite, language::string(Label::MusicFavorites)),
            (FileKind::NewPlaylist, language::string(Label::ActionNewPlaylist)),
        ]
    );

    // Active view persists across tab switches in session.
    bench.tap(Touch::Tab(Tab::Home));
    bench.tap(Touch::Tab(Tab::Music));
    let Bottom::FilePanel(panel) = bench.screens().1.body else { panic!("not FilePanel") };
    assert_eq!(panel.acts, Acts::SongsUnsorted(MusicView::Playlists));
    bench.app.music.quit();
}

#[test]
fn song_options_favorites_and_playlist_picker_work() {
    let mut bench = library_bench("music-song-options-ux");
    // Open Ada/Dawn so songs are directly listed in Folders.
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    bench.screens();
    assert_eq!(names(&mut bench), ["First", "Second"]);

    // Song Options offers quick Favorite toggle and Add to playlist.
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Song Options") };
    assert_eq!(grid.cells[0].label, language::string(Label::ActionAddFavorite));
    assert_eq!(grid.cells[1].label, language::string(Label::ActionAddToPlaylist));
    bench.press(Key::A);
    let Top::Files(list) = top(&mut bench) else { panic!("not Files") };
    assert!(list.rows.rows[0].is_marked && !list.rows.rows[1].is_marked);

    // Reopening X now offers Remove from Favorites.
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Song Options") };
    assert_eq!(grid.cells[0].label, language::string(Label::ActionRemoveFavorite));
    bench.press(Key::A);
    let Top::Files(list) = top(&mut bench) else { panic!("not Files") };
    assert!(!list.rows.rows[0].is_marked);

    // Favorite First again, then open Playlist Picker via Options.
    bench.press(Key::X);
    bench.press(Key::A);
    bench.press(Key::X);
    bench.press(Key::Down);
    bench.press(Key::A);
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("not Playlist Picker") };
    assert_eq!(menu.rows.rows[0].name, language::string(Label::ActionNewPlaylist));

    // Create playlist inline from picker; adds song immediately.
    assert!(matches!(bench.press(Key::A), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("Road Trip".into()));
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("picker stayed open") };
    assert_eq!(menu.rows.rows.len(), 2);
    assert_eq!(menu.rows.rows[1].name, "Road Trip");
    assert!(matches!(menu.rows.rows[1].opens, Opens::Switch(sw) if sw.is_on));

    // Close picker and add Second to Road Trip via switch.
    bench.press(Key::B);
    bench.press(Key::Down);
    bench.press(Key::X);
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.press(Key::B);

    // Reload from SD confirms Favorites and Road Trip persisted.
    bench.nav.tick(&bench.app, true);
    let reloaded = Playlists::default();
    reloaded.load(bench.app.sd.as_ref(), &bench.app.state);
    assert!(reloaded.is_favorite("/music/Ada/Dawn/01.wav"));
    assert_eq!(reloaded.snapshot()[1].tracks, ["/music/Ada/Dawn/01.wav", "/music/Ada/Dawn/02.wav"]);
    bench.app.music.quit();
}

#[test]
fn playlists_view_protects_favorites_reorders_renames_and_deletes() {
    let mut bench = library_bench("music-playlists-crud");
    bench.nav.music.playlists.toggle_favorite("/music/Ada/Dawn/01.wav").unwrap();
    let id = bench.nav.music.playlists.create("Road Trip", &[]).unwrap();
    bench.nav.music.playlists.add_track(&id, "/music/Ada/Dawn/01.wav").unwrap();
    bench.nav.music.playlists.add_track(&id, "/music/Ada/Dawn/02.wav").unwrap();
    bench.nav.tick(&bench.app, true);

    // Switch to Playlists; Favorites cannot be renamed or deleted.
    bench.tap(Touch::Filter(3));
    assert_eq!(
        names(&mut bench),
        [language::string(Label::MusicFavorites), "Road Trip".into(), language::string(Label::ActionNewPlaylist)]
    );
    bench.press(Key::X);
    let Bottom::Grid(fav_grid) = bench.screens().1.body else { panic!("not Favorites Options") };
    assert_eq!(fav_grid.cells.len(), 3);
    assert!(!fav_grid.cells.iter().any(|cell| cell.label == language::string(Label::ActionDelete)));
    bench.press(Key::B);

    // Open Road Trip (uncached stems fall back cleanly), reorder, remove.
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["01", "02"]);
    bench.press(Key::X);
    // Choices in user playlist: Favorite, Add, Remove, MoveUp, MoveDown.
    for _ in 0..4 {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
    bench.press(Key::B);
    assert_eq!(names(&mut bench), ["02", "01"]);

    // Remove 01 (currently selected at index 1) from Road Trip.
    bench.press(Key::X);
    bench.press(Key::Down);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["02"]);

    // Go back to Playlists; rename Road Trip; duplicate/Favorites name refused.
    bench.press(Key::B);
    bench.press(Key::X);
    bench.press(Key::Down);
    bench.press(Key::Down);
    assert!(matches!(bench.press(Key::A), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("Favorites".into()));
    assert_eq!(names(&mut bench)[1], "Road Trip");

    bench.press(Key::X);
    bench.press(Key::Down);
    bench.press(Key::Down);
    assert!(matches!(bench.press(Key::A), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("Night Drive".into()));
    assert_eq!(names(&mut bench)[1], "Night Drive");

    // Deleting prompts; B cancels, Y confirms and keeps files.
    bench.press(Key::X);
    for _ in 0..3 {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
    assert!(bench.screens().1.prompt.is_some());
    bench.press(Key::B);
    assert_eq!(names(&mut bench)[1], "Night Drive");

    bench.press(Key::X);
    for _ in 0..3 {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
    bench.nav.ask_since = Instant::now().checked_sub(CONFIRM_GUARD).unwrap();
    bench.press(Key::Y);
    assert_eq!(
        names(&mut bench),
        [language::string(Label::MusicFavorites), language::string(Label::ActionNewPlaylist)]
    );
    assert!(bench.app.sd.stat("/music/Ada/Dawn/01.wav").is_ok());

    // Reload from SD confirms Favorites survived on disk.
    bench.nav.tick(&bench.app, true);
    let reloaded = Playlists::default();
    reloaded.load(bench.app.sd.as_ref(), &bench.app.state);
    assert!(reloaded.is_favorite("/music/Ada/Dawn/01.wav"));
    assert_eq!(reloaded.snapshot().len(), 1);
    bench.app.music.quit();
}

#[test]
fn now_playing_options_favorite_and_playlist_picker_work_and_favorites_plays() {
    let mut bench = library_bench("music-playing-favorites");
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);
    let Top::Playing(playing) = top(&mut bench) else { panic!("not Playing") };
    assert!(!playing.is_favorite);

    // Quick Favorite toggle inside Now Playing Options updates star badge.
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Playing Options") };
    assert_eq!(grid.cells[0].label, language::string(Label::ActionAddFavorite));
    assert_eq!(grid.cells[1].label, language::string(Label::ActionAddToPlaylist));
    bench.press(Key::A);
    let Top::Playing(playing) = top(&mut bench) else { panic!("not Playing") };
    assert!(playing.is_favorite);

    // Open Add to playlist picker right from Now Playing Options.
    bench.press(Key::Down);
    bench.press(Key::A);
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("not Playing Picker") };
    assert_eq!(menu.rows.rows[0].name, language::string(Label::ActionNewPlaylist));
    assert!(matches!(bench.press(Key::A), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("Gym".into()));
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("picker closed") };
    assert_eq!(menu.rows.rows[1].name, "Gym");
    assert!(matches!(menu.rows.rows[1].opens, Opens::Switch(sw) if sw.is_on));

    // Close picker, Options, and Playing; play Favorites playlist directly.
    bench.press(Key::B);
    bench.press(Key::B);
    bench.press(Key::B);
    bench.tap(Touch::Filter(3));
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["First"]);
    bench.press(Key::A);
    assert!(matches!(top(&mut bench), Top::Playing(_)), "first A in Playlists opens Playing");
    settled(&bench.app);
    assert!(bench.app.music.view().is_live());
    bench.app.music.quit();
}

#[test]
fn playlist_picker_scrolls_with_scrollbar_and_toggles_scrolled_rows() {
    let mut bench = library_bench("music-picker-scroll");
    for i in 1..=8 {
        bench.nav.music.playlists.create(&format!("List {i:02}"), &[]).unwrap();
    }
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::X);
    bench.press(Key::Down);
    bench.press(Key::A);

    let Bottom::Menu(top_menu) = bench.screens().1.body else { panic!("not Playlist Picker") };
    assert_eq!(top_menu.rows.total, 9);
    assert_eq!(top_menu.rows.first, 0);

    // Dragging the scrollbar shifts the picker down cleanly.
    bench.tap(Touch::Scroll(120));
    let Bottom::Menu(scrolled) = bench.screens().1.body else { panic!("not Playlist Picker") };
    assert!(scrolled.rows.first > 0, "scrollbar moved visible window");
    let expected_name = scrolled.rows.rows[1].name.clone();

    // Tapping a switch on a scrolled row toggles that playlist.
    bench.tap(Touch::Switch(1));
    let Bottom::Menu(after) = bench.screens().1.body else { panic!("not Playlist Picker") };
    assert_eq!(after.rows.rows[1].name, expected_name);
    assert!(matches!(after.rows.rows[1].opens, Opens::Switch(sw) if sw.is_on));

    // Unread listing ignores X and Right before the read ends.
    let mut unread = on("music-unread-guard", Tab::Home);
    unread.app.sd.mkdirs("/music").unwrap();
    unread.app.sd.write_all("/music/a.wav", &wav()).unwrap();
    unread.nav.tick(&unread.app, true);
    unread.tap(Touch::Tab(Tab::Music));
    assert!(unread.nav.music.listing.is_none());
    unread.press(Key::X);
    unread.press(Key::Right);
    assert!(matches!(top(&mut unread), Top::Notice(_)));
    read_ahead(&mut unread);
    let Bottom::FilePanel(panel) = unread.screens().1.body else { panic!("not FilePanel") };
    assert_eq!(panel.acts, Acts::Songs(MusicView::Folders));
}

#[test]
fn albums_view_opens_distinct_homonym_albums_by_album_artist() {
    use server::music::cache::Cached;
    use server::music::tags::Tags;
    use server::music::{Codec, Format};

    let mut bench = on("music-homonym-albums", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/music/A").unwrap();
    bench.app.sd.mkdirs("/music/B").unwrap();
    let wav_a = make_wav(2, "Alpha Hit", "Band A", "Greatest Hits", Some(1));
    let wav_b = make_wav(2, "Beta Hit", "Band B", "Greatest Hits", Some(1));
    bench.app.sd.write_all("/music/A/01.wav", &wav_a).unwrap();
    bench.app.sd.write_all("/music/B/01.wav", &wav_b).unwrap();
    let fmt = Format { codec: Codec::Wav, rate: 8_000, channels: 1, kbps: 128, frames: Some(16_000) };
    let seed = |path: &str, bytes: &[u8], title: &str, artist: &str, album_artist: &str, album: &str, track: u32| {
        let tags = Tags {
            title: title.into(),
            artist: artist.into(),
            album_artist: album_artist.into(),
            album: album.into(),
            track: Some(track),
            disc: Some(1),
        };
        bench.nav.music.songs.put(path.into(), bytes.len() as u64, 0, Cached::Song { tags, format: fmt });
    };
    seed("/music/A/01.wav", &wav_a, "Alpha Hit", "Band A", "Band A", "Greatest Hits", 1);
    seed("/music/B/01.wav", &wav_b, "Beta Hit", "Band B", "Band B", "Greatest Hits", 1);

    // Partially tagged compilation merges; solo homonym stays separate.
    let wav_c = make_wav(2, "Cut", "Voice", "Mixed", Some(1));
    bench.app.sd.mkdirs("/music/M").unwrap();
    for (name, title, artist, album_artist, album, track) in [
        ("m1.wav", "Mix One", "Singer One", "Various Artists", "Mixed", 1),
        ("m2.wav", "Mix Two", "Singer Two", "", "Mixed", 2),
        ("m3.wav", "Mix Three", "Singer Three", "", "Mixed", 3),
        ("c1.wav", "Solo Classic", "Solo Band", "", "Classic", 1),
        ("c2.wav", "Comp Classic", "Guest One", "Various Artists", "Classic", 1),
    ] {
        let path = format!("/music/M/{name}");
        bench.app.sd.write_all(&path, &wav_c).unwrap();
        seed(&path, &wav_c, title, artist, album_artist, album, track);
    }
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));

    // Switch to Albums; Classic and Greatest Hits each split cleanly.
    bench.tap(Touch::Filter(2));
    bench.screens();
    assert_eq!(names(&mut bench), ["Classic", "Classic", "Greatest Hits", "Greatest Hits", "Mixed"]);

    // Both Classic rows open their own album cleanly.
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["Solo Classic"]);
    bench.press(Key::B);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["Comp Classic"]);
    bench.press(Key::B);

    // Selecting the second Greatest Hits opens Band B's track.
    bench.press(Key::Down);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["Beta Hit"]);
    bench.press(Key::B);
    let Top::Files(list) = top(&mut bench) else { panic!("not Files") };
    assert_eq!(list.rows.cursor, Some(3), "back returns cursor to second Greatest Hits");

    // Partially tagged Mixed compilation opens all three tracks together.
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["Mix One", "Mix Two", "Mix Three"]);
    bench.app.music.quit();
}
