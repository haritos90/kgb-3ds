mod browse;
mod caching;
mod count_pace;
mod cover;
mod cover_cache;
mod edge;
mod empty;
mod format;
mod from_card;
mod io_reconcile;
mod io_throttle;
mod kept;
mod library;
mod live_library;
mod live_library_edge;
mod marquee;
mod opening;
mod playlists;
mod playlists_closing;
mod playlists_early;
mod playlists_glance;
mod playlists_kept;
mod playlists_missing;
mod progressive;
mod reconcile;
mod reconcile_edge;
mod reconcile_live;
mod resume;
mod resume_extra;
mod resume_sources;
mod sort;
mod ux;

use std::sync::Arc;

use server::config::Folder;
use server::mirror::Withheld;
use server::music::player::Status;
use server::state::{Job, JobEnd, Kind, Reach, State, Subject};
use server::text::edit::{self, Draft, Over, Saved};
use server::{archive, paths};
use ui::Label;
use ui::model::{Bottom, FileKind, Key, Tab, Top, TopScreen, Touch};
use ui::screens::FILE_LIST_ROWS;

use super::reading;
use crate::buttons::Buttons;
use crate::language;
use crate::nav::Keys;
use crate::nav::tests::on;
use crate::remote::Source;
use crate::tests::{Bench, PATIENCE, is_silent, settled, wav};
use crate::whole::FsExt;

/// The Music tab on a card with firmware and `songs`.
fn music(name: &str, songs: &[&str]) -> Bench {
    let mut bench = on(name, Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    for song in songs {
        let path = format!("/music/{song}");
        bench.app.sd.mkdirs(paths::parent(&path)).unwrap();
        bench.app.sd.write_all(&path, &wav()).unwrap();
    }
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench
}

/// Ticks until the start scan and the folder are read.
pub(in crate::nav) fn read_ahead(bench: &mut Bench) {
    for _ in 0..3 {
        bench.nav.tick(&bench.app, true);
    }
}

/// A job of `kind` on `path`, begun and ended.
fn ended(state: &Arc<State>, kind: Kind, path: &str) {
    state.begin(Job::new(kind, Subject::Path(path.into())), 0, Reach::Anywhere).end(JobEnd::Done);
}

fn top(bench: &mut Bench) -> Top {
    let (TopScreen { body, .. }, _) = bench.screens();
    body
}

/// Kinds and names of the listed rows.
fn rows(bench: &mut Bench) -> Vec<(FileKind, String)> {
    let Top::Files(list) = top(bench) else { panic!("not the list") };
    list.rows.rows.into_iter().map(|row| (row.kind, row.name)).collect()
}

fn names(bench: &mut Bench) -> Vec<String> {
    rows(bench).into_iter().map(|(_, name)| name).collect()
}

#[test]
fn the_folder_is_read_before_a_visit_and_a_visit_reads_nothing() {
    let mut bench = music("music-read-ahead", &["a.wav", "b.wav"]);
    // No job wrote it, so nothing reads the folder again.
    bench.app.sd.write_all("/music/c.wav", &wav()).unwrap();
    assert_eq!(names(&mut bench), ["a", "b"]);
    assert_eq!(names(&mut bench), ["a", "b"]);
}

#[test]
fn the_folder_waits_for_the_start_scan_and_a_visit_meanwhile_says_reading() {
    let mut bench = on("music-read-order", Tab::Home);
    bench.app.sd.mkdirs("/music").unwrap();
    bench.app.sd.write_all("/music/a.wav", &wav()).unwrap();
    bench.nav.tick(&bench.app, true);
    assert!(bench.nav.music.listing.is_none() && bench.nav.music.reading.is_free(), "the scan goes first");
    bench.tap(Touch::Tab(Tab::Music));
    let Top::Notice(notice) = top(&mut bench) else { panic!("no notice") };
    assert_eq!(notice.lines[0].text, language::string(Label::FilesReading));
    bench.nav.tick(&bench.app, true);
    assert_eq!(names(&mut bench), ["a"]);
}

#[test]
fn a_reread_waits_while_a_job_writes_and_a_folder_opened_does_not() {
    let mut bench = music("music-read-held", &["a.wav", "Live/b.wav"]);
    assert_eq!(names(&mut bench), ["Live", "a"]);
    let state = bench.app.state.clone();
    let writing = state.begin(Job::new(Kind::Upload, Subject::Path("/cias/game.cia".into())), 1, Reach::Anywhere);
    bench.app.sd.write_all("/music/c.wav", &wav()).unwrap();
    ended(&state, Kind::Upload, "/music/c.wav");
    bench.screens();
    assert_eq!(names(&mut bench), ["Live", "a"], "held while a job writes");
    bench.press(Key::A);
    bench.screens();
    assert_eq!(names(&mut bench), ["b"], "opened while it writes");
    bench.press(Key::B);
    writing.end(JobEnd::Done);
    bench.screens();
    assert_eq!(names(&mut bench), ["Live", "a", "c"]);
}

#[test]
fn a_job_that_changed_the_folder_reads_it_again_and_others_do_not() {
    let mut bench = music("music-read-changed", &["a.wav"]);
    assert_eq!(names(&mut bench), ["a"]);
    let state = bench.app.state.clone();
    bench.app.sd.write_all("/music/b.wav", &wav()).unwrap();
    ended(&state, Kind::Upload, "/cias/game.cia");
    ended(&state, Kind::Download, "/music/a.wav");
    bench.screens();
    assert_eq!(names(&mut bench), ["a"], "nothing changed the folder");
    ended(&state, Kind::Rename, "/music/b.wav");
    bench.screens();
    assert_eq!(names(&mut bench), ["a", "b"]);
}

#[test]
fn a_job_changes_the_folder_it_names_or_one_it_may_have_written() {
    let job = |kind: Kind, path: &str| Job::new(kind, Subject::Path(path.into()));
    let cases = [
        (job(Kind::Upload, "/music/a.mp3"), "/music", true),
        (job(Kind::Upload, "/music/Live/a.mp3"), "/music", true),
        (job(Kind::Delete, "/music"), "/music/Live", true),
        (job(Kind::Rename, "/Music/A.mp3"), "/music", true),
        (job(Kind::NewFolder, "/a"), "/", true),
        (job(Kind::Upload, "/musical/a.mp3"), "/music", false),
        (job(Kind::Replace, "/cias/a.cia"), "/music", false),
        (job(Kind::Download, "/music/a.mp3"), "/music", false),
        (job(Kind::Copy, "/cias/a.mp3"), "/music", true),
        (Job::new(Kind::Delete, Subject::InFolder { folder: "/music".into(), count: 2 }), "/music", true),
        (Job::new(Kind::Delete, Subject::Items(3)), "/music", true),
    ];
    for (job, folder, is_changed) in cases {
        assert_eq!(reading::changes(&job, folder), is_changed, "{job:?} in {folder}");
    }
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_read_in_the_background_gives_way_until_the_writing_ends() {
    let bench = on("music-read-give-way", Tab::Home);
    let state = bench.app.state.clone();
    let writing = state.begin(Job::new(Kind::Upload, Subject::Path("/cias/game.cia".into())), 1, Reach::Anywhere);
    let (gave_way, ways) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let is_cancelled = server::browse::give_way_until_cancelled(&state, &cancel);
        gave_way.send(is_cancelled).unwrap();
    });
    assert!(is_silent(&ways), "read on while a file was written");
    writing.end(JobEnd::Done);
    assert_eq!(ways.recv_timeout(PATIENCE), Ok(false));
    reader.join().unwrap();
}

#[test]
fn a_reread_waits_while_a_cancelled_replace_drops_its_old() {
    let mut bench = music("music-read-drop", &["a.wav"]);
    assert_eq!(names(&mut bench), ["a"]);
    let state = bench.app.state.clone();
    // Cancelled, yet listed until its unlisted removal ends.
    let replacing = state.begin(Job::new(Kind::Copy, Subject::Path("/music/Live".into())), 1, Reach::Anywhere);
    replacing.transfer.cancel();
    let dropping = state.unlisted(Job::new(Kind::Delete, Subject::Path("/music/.Live.kgb-old".into())));
    bench.app.sd.write_all("/music/b.wav", &wav()).unwrap();
    ended(&state, Kind::Upload, "/music/b.wav");
    bench.screens();
    assert_eq!(names(&mut bench), ["a"], "held while the old is dropped");
    drop(dropping);
    replacing.end(JobEnd::Cancelled);
    bench.screens();
    assert_eq!(names(&mut bench), ["a", "b"]);
}

#[test]
fn an_editors_save_and_an_extract_make_the_folder_stale() {
    let mut bench = music("music-read-saved", &["a.wav"]);
    let (state, sd) = (bench.app.state.clone(), bench.app.sd.clone());
    sd.write_all("/music/order.txt", b"a\n").unwrap();
    assert_eq!(names(&mut bench), ["a"]);
    let opened = edit::open(sd.as_ref(), &state, "/music/order.txt").ok().unwrap();
    sd.write_all("/music/b.wav", &wav()).unwrap();
    let draft = Draft {
        path: "/music/order.txt",
        text: "b\na\n",
        has_bom: opened.has_bom,
        seen: opened.seen,
        reach: Reach::Anywhere,
    };
    assert!(matches!(edit::save(sd.as_ref(), &state, &draft, Over::Unchanged), Ok(Saved::Done { .. })));
    bench.screens();
    assert_eq!(names(&mut bench), ["a", "b"]);
    // An extract names its archive, not where it wrote.
    assert!(reading::changes(&archive::job("/downloads/songs.zip"), "/music"));
}

#[test]
fn a_new_music_folder_is_read_unseen() {
    let mut bench = on("music-read-setting", Tab::Home);
    for path in ["/music/a.wav", "/songs/b.wav"] {
        bench.app.sd.mkdirs(paths::parent(path)).unwrap();
        bench.app.sd.write_all(path, &wav()).unwrap();
    }
    read_ahead(&mut bench);
    bench.app.update_settings(|settings| settings.music_folder = Folder::parse("/songs").unwrap());
    read_ahead(&mut bench);
    let listing = bench.nav.music.listing.clone().unwrap();
    assert_eq!(listing.songs.iter().map(|song| song.name.as_str()).collect::<Vec<_>>(), ["b.wav"]);
}

#[test]
fn without_songs_the_tab_says_where_and_a_chooses_a_folder() {
    let mut bench = music("music-tab-empty", &[]);
    let Top::Notice(notice) = top(&mut bench) else { panic!("no notice") };
    assert!(notice.lines[0].text.contains("/music"));
    bench.press(Key::A);
    assert!(matches!(bench.screens().1.body, Bottom::FilePanel(_)), "the chooser");
    bench.press(Key::B);
    assert!(matches!(top(&mut bench), Top::Notice(_)));
}

#[test]
fn a_plays_the_folder_marks_the_song_and_opens_its_page() {
    let mut bench = music("music-tab-play", &["b.wav", "a.wav", "notes.m4a", "Live/c.wav"]);
    let listed = rows(&mut bench);
    let kinds: Vec<FileKind> = listed.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(kinds, [FileKind::Folder, FileKind::Audio, FileKind::Audio, FileKind::Other]);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert!(matches!(top(&mut bench), Top::Playing(_)), "first A press opens Playing");
    settled(&bench.app);
    assert_eq!(bench.app.music.view().status, Status::Playing);
    bench.press(Key::B);
    assert_eq!(rows(&mut bench)[1].0, FileKind::Playing);
    let (_, bottom) = bench.screens();
    assert!(bottom.flow.is_some_and(|flow| flow.has_song), "the tab's note dances");
    let Bottom::FilePanel(panel) = bottom.body else { panic!("no card") };
    let mini = panel.mini_player.expect("live mini-player");
    assert_eq!(mini.title, "a");
    assert!(mini.is_playing && !mini.is_resume);
    assert_eq!(panel.primary, Some(language::string(Label::ControlPlaying)));
    bench.press(Key::A);
    assert!(matches!(top(&mut bench), Top::Playing(_)), "the playing song opens");
    bench.app.music.quit();
}

#[test]
fn the_playing_page_sends_its_keys_and_its_switch_keeps_the_setting() {
    let mut bench = music("music-tab-page", &["a.wav", "b.wav", "c.wav"]);
    bench.press(Key::A);
    settled(&bench.app);
    bench.press(Key::Down);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().now, Some(1));
    bench.press(Key::A);
    settled(&bench.app);
    assert!(matches!(bench.app.music.view().status, Status::Paused(_)));
    assert!(bench.app.state.settings().music_lid_keys, "on as shipped");
    bench.tap(Touch::Switch(0));
    assert!(!bench.app.state.settings().music_lid_keys);
    let Bottom::Player(panel) = bench.screens().1.body else { panic!("not the player") };
    assert!(!panel.lid_keys);
    // Options flip it back, then show the song in Files.
    bench.press(Key::X);
    bench.press(Key::Down);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert!(bench.app.state.settings().music_lid_keys);
    bench.press(Key::Down);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(bench.screens().1.tab, Tab::Files);
    bench.app.music.quit();
}

#[test]
fn a_page_sees_and_presses_the_music_screens() {
    let mut bench = music("music-tab-watched", &["a.wav"]);
    let (top, bottom) = bench.screens();
    assert_eq!(bench.nav.withheld(&top, &bottom), Withheld::default());
    let bit = Buttons::from(Key::A);
    bench.keys(&Keys::new(bit, bit, bit, (Buttons::empty(), 0), None).by(Source::Page));
    settled(&bench.app);
    assert_eq!(bench.app.music.view().status, Status::Playing, "a page's A plays");
    let (top, bottom) = bench.screens();
    assert!(matches!(top.body, Top::Playing(_)) && matches!(bottom.body, Bottom::Player(_)));
    assert_eq!(bench.nav.withheld(&top, &bottom), Withheld::default());
    bench.app.music.quit();
}

#[test]
fn the_song_list_keeps_its_scroll_while_the_cursor_climbs_back() {
    let tracks: Vec<String> = (0..FILE_LIST_ROWS + 4).map(|i| format!("song-{i:02}.wav")).collect();
    let names: Vec<&str> = tracks.iter().map(String::as_str).collect();
    let mut bench = music("music-scroll", &names);
    for _ in 0..=FILE_LIST_ROWS {
        bench.press(Key::Down);
    }
    let Top::Files(list) = top(&mut bench) else { panic!("not the list") };
    let (first, at) = (list.rows.first, list.rows.cursor.expect("a cursor"));
    assert!(first > 0 && at + 1 == FILE_LIST_ROWS, "the cursor rides the bottom line");
    bench.press(Key::Up);
    let Top::Files(after) = top(&mut bench) else { panic!("not the list") };
    assert_eq!((after.rows.first, after.rows.cursor), (first, Some(at - 1)));
}

#[test]
fn dark_screens_stop_both_tab_animations_and_slow_music_pace() {
    let mut bench = music("music-dark-flow", &["a.wav"]);
    bench.press(Key::A);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().status, Status::Playing);
    let state = bench.app.state.clone();
    let upload = state.begin(Job::new(Kind::Upload, Subject::Path("/cias/a.cia".into())), 1, Reach::Anywhere);
    let lit = bench.screens().1.flow.expect("lit flow");
    assert!(lit.has_jobs && lit.has_song);
    state.show_screens(false);
    assert_eq!(bench.screens().1.flow, None, "dark screens stop both animations");
    upload.end(JobEnd::Done);
    assert_eq!(bench.screens().1.flow, None, "still none with only music playing");
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), ui::pace::Pace::Still { .. }));
    state.show_screens(true);
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), ui::pace::Pace::Moving));
    let relit = bench.screens().1.flow.expect("relit flow");
    assert!(!relit.has_jobs && relit.has_song);
    bench.press(Key::A);
    settled(&bench.app);
    assert_eq!(bench.screens().1.flow, None, "paused music shows still note");
    bench.app.music.quit();
}
