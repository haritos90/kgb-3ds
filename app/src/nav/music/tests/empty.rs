use server::music::player::Status;
use server::music::resume::{self, Resume, ResumeSource};
use server::paths;
use ui::Label;
use ui::model::controls::files::NEW_FOLDER;
use ui::model::{Acts, Bottom, Key, MusicView, Tab, Top, Touch};

use super::super::options::{ListPage, Order, Sort};
use super::ux::make_wav;
use super::{names, read_ahead, top};
use crate::language;
use crate::nav::tests::{finish_typing, on, typed_line};
use crate::tests::{Bench, settled, wav};
use crate::whole::FsExt;

/// Seeds a bench with firmware and optional files outside `/music`.
fn empty_root_bench(name: &str, create_empty_dir: bool, external: &[(&str, Vec<u8>)]) -> Bench {
    let mut bench = on(name, Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    if create_empty_dir {
        bench.app.sd.mkdirs("/music").unwrap();
    }
    for (path, bytes) in external {
        bench.app.sd.mkdirs(paths::parent(path)).unwrap();
        bench.app.sd.write_all(path, bytes).unwrap();
    }
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench
}

#[test]
fn empty_music_root_keeps_view_chips_and_playlists_reachable() {
    let external = [
        ("/downloads/outside.wav", make_wav(2, "Outside", "Indie", "EP", Some(1))),
        ("/downloads/extra.wav", make_wav(2, "Extra", "Indie", "EP", Some(2))),
    ];
    for (label, has_dir) in [("music-empty-missing", false), ("music-empty-dir", true)] {
        let mut bench = empty_root_bench(label, has_dir, &external);
        bench.nav.music.playlists.toggle_favorite("/downloads/outside.wav").unwrap();
        let road_id = bench.nav.music.playlists.create("Road", &[]).unwrap();
        bench.nav.music.playlists.add_track(&road_id, "/downloads/extra.wav").unwrap();
        bench.screens();

        // Empty root keeps notice on top and Music FilePanel below.
        let (top_screen, bottom_screen) = bench.screens();
        assert!(matches!(top_screen.body, Top::Notice(_)));
        assert!(
            top_screen
                .hints
                .iter()
                .any(|hint| { *hint.keys == [Key::A] && hint.label == language::string(Label::ButtonChooseFolder) })
        );
        let Bottom::FilePanel(panel) = bottom_screen.body else { panic!("expected FilePanel on empty root") };
        assert_eq!(panel.acts, Acts::SongsEmpty);
        assert_eq!(panel.acts.music_view(), Some(MusicView::Folders));
        assert!(!panel.acts.searches() && !panel.acts.has_options() && !panel.acts.sorts());
        assert_eq!(panel.primary, Some(language::string(Label::ButtonChooseFolder)));
        assert!(panel.is_primary_on);

        // Disabled keys stay ignored on the empty root.
        for key in [Key::Up, Key::Down, Key::X, Key::Select] {
            bench.press(key);
        }
        bench.tap(Touch::Search);
        assert!(matches!(top(&mut bench), Top::Notice(_)));
        assert_eq!(bench.nav.music.list_page, ListPage::Browse);

        // Tapping Playlists chip reaches Favorites and custom playlists.
        bench.tap(Touch::Filter(3));
        assert_eq!(
            names(&mut bench),
            [language::string(Label::MusicFavorites), "Road".into(), language::string(Label::ActionNewPlaylist)]
        );
        bench.press(Key::A);
        assert_eq!(names(&mut bench), ["outside"]);
        bench.press(Key::A);
        assert!(matches!(top(&mut bench), Top::Playing(_)));
        settled(&bench.app);
        assert_eq!(bench.app.music.view().status, Status::Playing);
        bench.app.music.quit();
        bench.screens();

        // Switching across Playlists, Folders, Artists, and Albums stays seamless.
        bench.tap(Touch::Filter(0));
        assert!(matches!(top(&mut bench), Top::Notice(_)));
        bench.tap(Touch::Filter(1));
        bench.screens();
        let (artists_top, artists_bottom) = bench.screens();
        assert!(matches!(artists_top.body, Top::Files(list) if list.rows.rows.is_empty()));
        let Bottom::FilePanel(artists_panel) = artists_bottom.body else { panic!("not FilePanel") };
        assert_eq!(artists_panel.acts, Acts::Songs(MusicView::Artists));

        bench.tap(Touch::Filter(2));
        bench.screens();
        let (albums_top, albums_bottom) = bench.screens();
        assert!(matches!(albums_top.body, Top::Files(list) if list.rows.rows.is_empty()));
        let Bottom::FilePanel(albums_panel) = albums_bottom.body else { panic!("not FilePanel") };
        assert_eq!(albums_panel.acts, Acts::Songs(MusicView::Albums));

        bench.tap(Touch::Filter(3));
        assert_eq!(names(&mut bench)[0], language::string(Label::MusicFavorites));
        bench.press(Key::Right);
        assert!(matches!(top(&mut bench), Top::Notice(_)));
    }
}

#[test]
fn empty_music_root_shows_live_mini_player_and_reopens_playing_via_y_and_touch() {
    let external = [("/downloads/jam.wav", make_wav(40, "Jam Track", "Band", "Live", Some(1)))];
    let mut bench = empty_root_bench("music-empty-live", true, &external);

    // Launch playback from Files while /music stays empty.
    bench.tap(Touch::Tab(Tab::Files));
    bench.nav.files.show("/downloads/jam.wav");
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);
    assert!(matches!(top(&mut bench), Top::Playing(_)));

    // Returning to List shows notice, Y: Playing hint, and mini-player.
    bench.press(Key::B);
    let (top_screen, bottom_screen) = bench.screens();
    assert!(matches!(top_screen.body, Top::Notice(_)));
    assert!(
        top_screen
            .hints
            .iter()
            .any(|hint| { *hint.keys == [Key::A] && hint.label == language::string(Label::ButtonChooseFolder) })
    );
    assert!(
        top_screen
            .hints
            .iter()
            .any(|hint| { *hint.keys == [Key::Y] && hint.label == language::string(Label::ControlPlaying) })
    );
    let Bottom::FilePanel(panel) = bottom_screen.body else { panic!("expected FilePanel") };
    assert_eq!(panel.acts, Acts::SongsEmpty);
    let mini = panel.mini_player.expect("live mini-player");
    assert!(mini.title.contains("jam"), "title={}", mini.title);
    assert!(mini.is_playing && !mini.is_resume);

    // Pressing Key::Y reopens Now Playing.
    bench.press(Key::Y);
    assert!(matches!(top(&mut bench), Top::Playing(_)));

    // Returning and tapping Touch::Playing also reopens Now Playing.
    bench.press(Key::B);
    assert!(matches!(top(&mut bench), Top::Notice(_)));
    bench.tap(Touch::Playing);
    assert!(matches!(top(&mut bench), Top::Playing(_)));

    // Re-tapping Tab::Music still toggles Playing and empty List.
    bench.tap(Touch::Tab(Tab::Music));
    assert!(matches!(top(&mut bench), Top::Notice(_)));
    bench.tap(Touch::Tab(Tab::Music));
    assert!(matches!(top(&mut bench), Top::Playing(_)));
    bench.app.music.quit();
}

#[test]
fn empty_music_root_shows_resume_strip_and_resumes_via_y_and_touch() {
    let external = [("/downloads/saved.wav", make_wav(40, "Saved Song", "Band", "Disk", Some(1)))];
    let saved = Resume {
        track_path: "/downloads/saved.wav".into(),
        title: "Saved Song".into(),
        artist: "Band".into(),
        elapsed_ms: 15_000,
        length_ms: Some(40_000),
        source: ResumeSource::Single,
    };

    for (name, use_key) in [("music-empty-resume-y", true), ("music-empty-resume-touch", false)] {
        let mut bench = on(name, Tab::Home);
        bench.app.sd.mkdirs("/3ds").unwrap();
        bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
        for (path, bytes) in &external {
            bench.app.sd.mkdirs(paths::parent(path)).unwrap();
            bench.app.sd.write_all(path, bytes).unwrap();
        }
        resume::save(bench.app.sd.as_ref(), &saved).unwrap();
        read_ahead(&mut bench);
        bench.tap(Touch::Tab(Tab::Music));

        let (top_screen, bottom_screen) = bench.screens();
        assert!(matches!(top_screen.body, Top::Notice(_)));
        assert!(
            top_screen
                .hints
                .iter()
                .any(|hint| { *hint.keys == [Key::A] && hint.label == language::string(Label::ButtonChooseFolder) })
        );
        assert!(
            top_screen
                .hints
                .iter()
                .any(|hint| { *hint.keys == [Key::Y] && hint.label == language::string(Label::ActionResume) })
        );
        let Bottom::FilePanel(panel) = bottom_screen.body else { panic!("expected FilePanel") };
        assert_eq!(panel.acts, Acts::SongsEmpty);
        let mini = panel.mini_player.expect("resume mini-player");
        assert_eq!(mini.title, "Saved Song");
        assert!(mini.detail.contains("Band") && mini.detail.contains("0:15"), "detail={}", mini.detail);
        assert!(!mini.is_playing && mini.is_resume);

        if use_key {
            bench.press(Key::Y);
        } else {
            bench.tap(Touch::Playing);
        }
        assert!(matches!(top(&mut bench), Top::Playing(_)));
        settled(&bench.app);
        let view = bench.app.music.view();
        assert_eq!(view.status, Status::Playing);
        assert!((14_000..=16_000).contains(&view.elapsed), "elapsed={}", view.elapsed);
        bench.app.music.quit();
    }
}

#[test]
fn empty_music_root_still_opens_folder_chooser_on_a_and_primary_tap() {
    let mut bench = empty_root_bench("music-empty-chooser", true, &[("/songs/tune.wav", wav())]);
    let Bottom::FilePanel(empty) = bench.screens().1.body else { panic!("not FilePanel") };
    assert_eq!(empty.acts, Acts::SongsEmpty);

    // Hardware A opens the folder chooser; Cancel closes it.
    bench.press(Key::A);
    let Bottom::FilePanel(chooser) = bench.screens().1.body else { panic!("not chooser") };
    assert_eq!(chooser.acts, Acts::Choose);
    bench.press(Key::Select);
    let Bottom::FilePanel(back) = bench.screens().1.body else { panic!("not empty panel") };
    assert_eq!(back.acts, Acts::SongsEmpty);

    // Primary Choose folder touch button also opens the chooser.
    bench.tap(Touch::Key(Key::A));
    let Bottom::FilePanel(chooser) = bench.screens().1.body else { panic!("not chooser") };
    assert_eq!(chooser.acts, Acts::Choose);
}

#[test]
fn the_chooser_names_a_new_folder_on_the_keys() {
    let mut bench = empty_root_bench("music-chooser-new", true, &[]);
    bench.press(Key::A);
    bench.screens();
    bench.press(NEW_FOLDER.key);
    assert_eq!(typed_line(&bench), Some(("Folder name", String::new())));
    finish_typing(&mut bench, "tunes");
    assert!(bench.app.sd.stat("/music/tunes").is_ok());
    let Bottom::FilePanel(chooser) = bench.screens().1.body else { panic!("not chooser") };
    assert_eq!(chooser.acts, Acts::Choose, "back at the chooser");
}

#[test]
fn top_level_playlists_disables_sort_while_opened_playlist_keeps_controls() {
    let mut bench = on("music-playlists-no-sort", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/music").unwrap();
    bench.app.sd.write_all("/music/01.wav", &make_wav(2, "Zebra", "Ada", "Disk", Some(1))).unwrap();
    bench.app.sd.write_all("/music/02.wav", &make_wav(2, "Alpha", "Bea", "Disk", Some(2))).unwrap();
    read_ahead(&mut bench);

    let mix_id = bench.nav.music.playlists.create("Mix", &[]).unwrap();
    bench.nav.music.playlists.add_track(&mix_id, "/music/01.wav").unwrap();
    bench.nav.music.playlists.add_track(&mix_id, "/music/02.wav").unwrap();
    bench.tap(Touch::Tab(Tab::Music));
    bench.screens();

    // Top-level Playlists disables Sort control and ignores SELECT.
    bench.tap(Touch::Filter(3));
    let Bottom::FilePanel(panel) = bench.screens().1.body else { panic!("not FilePanel") };
    assert_eq!(panel.acts, Acts::SongsUnsorted(MusicView::Playlists));
    assert!(!panel.acts.sorts());
    let before = bench.nav.music.order;
    bench.press(Key::Select);
    assert_eq!(bench.nav.music.list_page, ListPage::Browse);
    assert_eq!(bench.nav.music.order, before);
    assert!(matches!(bench.screens().1.body, Bottom::FilePanel(_)));

    // Entering a specific playlist restores normal controls and Sort.
    bench.press(Key::Down);
    bench.press(Key::A);
    let (pl_top, pl_bottom) = bench.screens();
    let Bottom::FilePanel(pl_panel) = pl_bottom.body else { panic!("not playlist FilePanel") };
    assert_eq!(pl_panel.acts, Acts::Songs(MusicView::Playlists));
    assert!(pl_panel.acts.sorts());
    assert!(
        pl_top.hints.iter().any(|hint| *hint.keys == [Key::A] && hint.label == language::string(Label::ControlPlay))
    );
    assert!(
        pl_top.hints.iter().any(|hint| *hint.keys == [Key::B] && hint.label == language::string(Label::ControlBack))
    );
    assert_eq!(names(&mut bench), ["Zebra", "Alpha"]);

    // Move down stays enabled because order stayed default.
    bench.press(Key::X);
    let Bottom::Grid(song_opts) = bench.screens().1.body else { panic!("not Song Options") };
    let move_down = song_opts
        .cells
        .iter()
        .find(|cell| cell.label == language::string(Label::ActionMoveDown))
        .expect("Move down option");
    assert!(move_down.is_enabled, "order stayed default so Move down remains enabled");
    bench.press(Key::B);

    // Inside the playlist, SELECT opens Sort and sorts the songs.
    bench.press(Key::Select);
    let Bottom::Grid(sort_grid) = bench.screens().1.body else { panic!("not Sort modal") };
    assert_eq!(sort_grid.title, language::string(Label::HeadSort));
    bench.tap(Touch::Row(1));
    assert_eq!(bench.nav.music.order, Order { sort: Sort::Title, is_descending: false });
    assert_eq!(names(&mut bench), ["Alpha", "Zebra"]);
    bench.press(Key::B);

    // Playlists root disables Sort without mutating order.
    bench.press(Key::B);
    let Bottom::FilePanel(root_panel) = bench.screens().1.body else { panic!("not FilePanel") };
    assert_eq!(root_panel.acts, Acts::SongsUnsorted(MusicView::Playlists));
    assert!(!root_panel.acts.sorts());
    let kept = bench.nav.music.order;
    bench.press(Key::Select);
    assert_eq!(bench.nav.music.list_page, ListPage::Browse);
    assert_eq!(bench.nav.music.order, kept);
}
